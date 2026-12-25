//! What a repair did, for the words one reads after it: how many glyphs it repaired, why the others stay, and what is new.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::Value;

use super::found::Kind;
use super::plain::PlainWords;
use super::{ChecksWords, blending};
use crate::app::tongue::Tongue;
use crate::shell::font_audit::run::Severity;

/// Most checks one names that find more than before.
const NAMED: usize = 3;

/// Why a glyph stays as it is, in the order one reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Why {
    /// The repair was taken back: it left more faults, another shape, or weights that don't match.
    Faults,
    Shape,
    Blending,
    Locked,
    /// Its outline stands beside components, which Fix All leaves together.
    Components,
    /// No repair fits its drawing.
    Drawing,
}

/// The checks that find more than before: by id, what the engine calls each and how many more there are.
type Rises = BTreeMap<String, (String, usize)>;

/// What the calls of `audit.fix` behind one press did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Digest {
    /// How many faults of the whole font there were, for the button of one that is about the font.
    whole: Option<usize>,
    /// Whether a call repaired anything.
    changed: bool,
    fixed: BTreeSet<String>,
    /// The glyphs with something that stays, each with the fix that was tried, which is empty where none was.
    stays: BTreeMap<(String, String), Why>,
    raised: Rises,
}

impl Digest {
    /// Before the calls: `letters` have no repair, so that no call names them. `whole`: how many faults of the font there are,
    /// where the calls are about those.
    pub fn before<'n>(letters: impl IntoIterator<Item = &'n Arc<str>>, whole: Option<usize>) -> Digest {
        let stays = letters.into_iter().map(|name| ((name.to_string(), String::new()), Why::Drawing)).collect();
        Digest { whole, stays, ..Digest::default() }
    }

    /// Adds what the next `call` did, by its `reply`.
    pub fn add(&mut self, call: &Value, reply: &Value) {
        let text = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        // A call that ran and left all the faults of the font where they were repaired nothing.
        let left = || {
            let summary = reply.pointer("/remaining/summary")?;
            ["fail", "warn", "info"].iter().map(|key| summary.get(key)?.as_u64()).sum::<Option<u64>>()
        };
        let futile = self.whole.is_some_and(|whole| left().is_some_and(|left| left > 0 && left >= whole as u64));
        for entry in entries(reply, "applied").filter(|_| !futile) {
            self.changed = true;
            let glyph = text(entry, "glyph");
            if !glyph.is_empty() {
                self.stays.remove(&(glyph.clone(), text(entry, "fix")));
                self.stays.remove(&(glyph.clone(), String::new()));
                self.fixed.insert(glyph);
            }
        }
        for entry in entries(reply, "skipped") {
            let glyph = text(entry, "glyph");
            if glyph.is_empty() {
                continue;
            }
            let why = match (text(entry, "takenBack").as_str(), text(entry, "held").as_str()) {
                ("faults", _) => Why::Faults,
                ("shape", _) => Why::Shape,
                ("blending", _) => Why::Blending,
                (_, "locked") => Why::Locked,
                (_, "components") => Why::Components,
                _ => Why::Drawing,
            };
            self.stays.insert((glyph, text(entry, "fix")), why);
        }
        self.unnamed(call, reply);
        for entry in entries(reply, "raised") {
            let number = |key: &str| entry.get(key).and_then(Value::as_u64).unwrap_or_default();
            let more = usize::try_from(number("after").saturating_sub(number("before"))).unwrap_or(usize::MAX);
            let (_, sum) = self.raised.entry(text(entry, "check")).or_insert_with(|| (text(entry, "label"), 0));
            *sum = sum.saturating_add(more);
        }
    }

    /// The glyphs `call` asked for that `reply` says nothing of, though their fault is still there.
    fn unnamed(&mut self, call: &Value, reply: &Value) {
        let results = reply.pointer("/remaining/results").and_then(Value::as_array).into_iter().flatten();
        let there: BTreeSet<&str> = results.filter_map(|result| result.pointer("/location/glyph")?.as_str()).collect();
        // Some results are only counted when there are many.
        let all = reply.pointer("/remaining/summary/truncated").and_then(Value::as_u64) == Some(0);
        for glyph in entries(call, "glyphs").filter_map(Value::as_str) {
            let named = self.fixed.contains(glyph) || self.stays.keys().any(|(name, _)| name == glyph);
            if !named && (there.contains(glyph) || !all) {
                self.stays.insert((glyph.to_string(), String::new()), Why::Drawing);
            }
        }
    }

    /// After the calls of Fix All, whose rounds were looked at one by one: `before` and `after` them. What stays is what could
    /// be repaired and is still there, and new is only what no round settled.
    pub fn settle(&mut self, before: &[Arc<Kind>], after: &[Arc<Kind>]) {
        let letters = after.iter().filter(|kind| kind.fault()).flat_map(|kind| &kind.letters);
        let there: BTreeSet<&str> = letters.filter(|letter| letter.is_safe()).map(|letter| &*letter.name).collect();
        self.stays.retain(|(glyph, _), _| there.contains(glyph.as_str()));
        let named: BTreeSet<String> = self.stays.keys().map(|(glyph, _)| glyph.clone()).collect();
        let silent = there.into_iter().filter(|glyph| !named.contains(*glyph));
        self.stays.extend(silent.map(|glyph| ((glyph.to_string(), String::new()), Why::Drawing)));
        self.raised = risen(before, after);
    }

    /// Whether the calls repaired anything.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// How many glyphs stay for each reason.
    fn reasons(&self) -> BTreeMap<Why, usize> {
        let each: BTreeSet<(Why, &str)> = self.stays.iter().map(|((glyph, _), why)| (*why, glyph.as_str())).collect();
        let mut out: BTreeMap<Why, usize> = BTreeMap::new();
        for (why, _) in each {
            *out.entry(why).or_default() += 1;
        }
        out
    }

    /// Why nothing was repaired: the reason most glyphs have, when there is one.
    pub fn nothing<'w>(&self, words: &'w ChecksWords) -> &'w str {
        let reasons = self.reasons().into_iter().filter(|(why, _)| *why != Why::Drawing);
        // The first of those that are as many.
        let most = reasons.rev().max_by_key(|(_, n)| *n).map(|(why, _)| why);
        match most {
            Some(Why::Faults) => words.more_faults.as_str(),
            Some(Why::Shape) => words.other_shape.as_str(),
            Some(Why::Blending) => words.no_blend.as_str(),
            Some(Why::Locked) => words.locked.as_str(),
            Some(Why::Components | Why::Drawing) | None => words.nothing_fixed.as_str(),
        }
    }

    /// What one reads once the repair is in the font.
    pub fn text(&self, words: &ChecksWords, plain: &PlainWords, t: &Tongue) -> String {
        if !self.changed {
            return self.nothing(words).to_string();
        }
        let mut out = vec![match self.fixed.len() {
            0 => words.fixed_font.as_str().to_string(),
            n => words.fixed.text(n as u64, &t.count(n)),
        }];
        for (why, n) in self.reasons() {
            let words = match why {
                Why::Faults => &words.stay_faults,
                Why::Shape => &words.stay_shape,
                Why::Blending => &words.stay_blend,
                Why::Locked => &words.stay_locked,
                Why::Components => &words.stay_components,
                Why::Drawing => &words.stay_drawing,
            };
            out.push(words.fill(&[("n", t.count(n).as_str())]));
        }
        let mut raised: Vec<(&String, &(String, usize))> = self.raised.iter().collect();
        raised.sort_by_key(|(_, (_, n))| std::cmp::Reverse(*n));
        let named = raised.iter().take(NAMED).map(|(check, (label, n))| {
            let name = plain.named(check, &BTreeSet::new()).map_or_else(|| t.name(label), Into::into);
            format!("{name} ({})", t.count(*n))
        });
        let mut named: Vec<String> = named.collect();
        if !named.is_empty() {
            if raised.len() > NAMED {
                named.push("…".to_string());
            }
            out.push(words.raised.fill(&[("faults", named.join(", ").as_str())]));
        }
        out.join(" ")
    }
}

/// The checks that find more in `after` than in `before`, but for notes. Masters that don't match are one fault, whichever
/// cause it goes by: a repair can leave another cause of it.
fn risen(before: &[Arc<Kind>], after: &[Arc<Kind>]) -> Rises {
    let sum = |kinds: &[Arc<Kind>], of: &dyn Fn(&str) -> bool| kinds.iter().filter(|kind| of(&kind.check)).map(|kind| kind.count).sum::<usize>();
    let more = |of: &dyn Fn(&str) -> bool| sum(after, of).saturating_sub(sum(before, of));
    let unmatched = more(&blending::unmatched);
    let mut out = Rises::new();
    for kind in after.iter().filter(|kind| kind.worst > Severity::Info) {
        let most = if blending::unmatched(&kind.check) { unmatched } else { usize::MAX };
        let n = more(&|check: &str| *check == *kind.check).min(most);
        if n > 0 {
            out.insert(kind.check.clone(), (kind.label.clone(), n));
        }
    }
    out
}

/// The entries of the list `key` of a reply or a call.
fn entries<'v>(of: &'v Value, key: &str) -> impl Iterator<Item = &'v Value> {
    of.get(key).and_then(Value::as_array).into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use craft::ui::runtime::env::WordSet as _;
    use serde_json::json;

    use super::super::found::{self, Writing};
    use super::*;

    fn read(digest: &Digest) -> String {
        digest.text(&ChecksWords::english(), &PlainWords::english(), &Tongue::default())
    }

    /// What one reads after some calls, by what they replied.
    #[test]
    fn the_words_say_how_many_were_repaired_why_the_others_stay_and_what_is_new() {
        let done = |glyph: &str, fix: &str| json!({"glyph": glyph, "fix": fix});
        let back = |glyph: &str, fix: &str, why: &str| json!({"glyph": glyph, "fix": fix, "takenBack": why, "reason": "taken back"});
        let held = |glyph: &str, why: &str| json!({"glyph": glyph, "held": why, "reason": "held"});
        let raised = |check: &str, label: &str, after: u64| json!({"glyph": "o", "check": check, "label": label, "before": 1, "after": after});
        let crossed = raised("check.outlines.crossedHandles", "Crossed handles", 2);
        let many: Vec<Value> = ["a", "b", "c", "d"].iter().zip([2, 5, 3, 4]).map(|(id, n)| raised(id, &id.to_uppercase(), n)).collect();
        let cases = [
            // Two layers of a glyph count once.
            (vec![json!({"applied": [done("o", "round"), done("o", "round")]})], "Fixed in 1 glyph."),
            (
                vec![json!({"applied": [done("o", "tidy"), done("h", "tidy")], "skipped": [back("H", "tidy", "blending"), held("n", "locked")]})],
                "Fixed in 2 glyphs. Not fixed in 1: the weights would no longer match. Not fixed in 1: locked.",
            ),
            (vec![json!({"applied": [done("o", "round")], "raised": [crossed]})], "Fixed in 1 glyph. New: Crossed handles (1)."),
            (vec![json!({"applied": [done("o", "round")], "raised": many})], "Fixed in 1 glyph. New: B (4), D (3), C (2), …."),
            // A later call repairs what an earlier one could not.
            (
                vec![
                    json!({"applied": [done("h", "tidy")], "skipped": [back("o", "tidy", "faults"), back("H", "tidy", "shape")]}),
                    json!({"applied": [done("o", "tidy")]}),
                ],
                "Fixed in 2 glyphs. Not fixed in 1: the glyph would look different.",
            ),
            (
                vec![json!({"applied": [done("o", "tidy")], "skipped": [held("h", "components")]})],
                "Fixed in 1 glyph. Not fixed in 1: Fix All leaves components together.",
            ),
            (vec![json!({"applied": [{"fix": "syncVersion"}]})], "Fixed."),
            (
                vec![json!({"skipped": [back("o", "tidy", "shape"), back("h", "tidy", "blending"), back("H", "tidy", "blending")]})],
                "Not fixed: the weights would no longer match. Press the glyph to draw it.",
            ),
            (vec![json!({"skipped": [held("n", "locked")]})], "Not fixed: the glyph or one of its components is locked."),
            (vec![json!({"applied": [], "skipped": []})], "Nothing could be fixed"),
        ];
        for (replies, wanted) in cases {
            let mut digest = Digest::default();
            for reply in &replies {
                digest.add(&json!({}), reply);
            }
            assert_eq!(read(&digest), wanted, "{replies:?}");
        }
    }

    /// Glyphs no reply names: one without a repair, one whose fault is still there, and one whose fault went with another.
    #[test]
    fn a_glyph_the_reply_does_not_name_stays_when_its_fault_is_still_there() {
        let call = json!({"glyphs": ["o", "h", "n"]});
        for (truncated, stay) in [(0, 2), (7, 3)] {
            let without: Arc<str> = Arc::from("H");
            let mut digest = Digest::before([&without], None);
            let remaining = json!({"results": [{"location": {"glyph": "h"}}], "summary": {"truncated": truncated}});
            digest.add(&call, &json!({"applied": [{"glyph": "o", "fix": "tidy"}], "remaining": remaining}));
            assert_eq!(read(&digest), format!("Fixed in 1 glyph. Not fixed in {stay}: Fix can't repair that drawing."));
        }
    }

    /// A call can run and leave every fault of the font.
    #[test]
    fn a_fault_of_the_font_is_repaired_only_when_fewer_are_left() {
        for (left, wanted) in [(2, "Nothing could be fixed"), (1, "Fixed."), (0, "Fixed.")] {
            let mut digest = Digest::before([], Some(2));
            let summary = json!({"fail": left, "warn": 0, "info": 0});
            digest.add(&json!({}), &json!({"applied": [{"fix": "syncVersion"}], "remaining": {"summary": summary}}));
            assert_eq!((read(&digest).as_str(), digest.changed()), (wanted, left < 2));
        }
    }

    /// Fix All repairs in rounds. A repair that was taken back is not told when a later round settled the fault, and masters
    /// that still don't match for another reason are nothing new.
    #[test]
    fn fix_all_tells_what_is_left_after_its_last_round() {
        let kinds = |found: &[(&str, &str)]| {
            let result = |(check, glyph): &(&str, &str)| {
                let fix = json!({"available": true, "safe": true});
                json!({"id": "r", "check": check, "severity": "fail", "message": "m", "location": {"glyph": glyph}, "fix": fix})
            };
            let results: Vec<Value> = found.iter().map(result).collect();
            found::kinds(Some(&json!(results)), &HashMap::new(), Writing::default(), &HashSet::new(), 90)
        };
        let (open, count, kind) = ("check.outlines.openPath", "check.variations.nodeCount", "check.variations.nodeTypeMismatch");
        let before = kinds(&[(open, "n"), (open, "o"), (open, "h"), (count, "H")]);
        let after = kinds(&[(open, "h"), (kind, "H")]);
        let back = |glyph: &str| json!({"glyph": glyph, "fix": "close", "takenBack": "faults"});
        let mut digest = Digest::default();
        digest.add(&json!({}), &json!({"applied": [{"glyph": "n", "fix": "close"}], "skipped": [back("o"), back("h")]}));
        digest.settle(&before, &after);
        let words = "Fixed in 1 glyph. Not fixed in 1: that would make more faults than it repairs. Not fixed in 1: Fix can't repair that drawing.";
        assert_eq!(read(&digest), words);
        digest.settle(&after, &before);
        assert!(read(&digest).ends_with("New: Open paths (2)."), "{}", read(&digest));
    }
}
