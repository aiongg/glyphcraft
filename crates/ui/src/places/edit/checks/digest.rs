//! What a repair did, for the words one reads after it: how many glyphs it repaired, why the others stay, and what is new.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::Value;

use super::found::{Kind, Whole};
use super::plain::PlainWords;
use super::{ChecksWords, blending};
use crate::app::tongue::Tongue;
use crate::shell::font_audit::run::Severity;

/// Most checks one names that find more than before.
const NAMED: usize = 3;

/// Why something of a glyph stays, in the order one reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Why {
    /// Some of its faults were repaired and others not, or a repair brought up one that no round came to.
    Part,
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

/// What stays: a fault of a glyph, by the check that finds it and the fix that was tried. Each is empty where the reply names none.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Stay {
    glyph: String,
    check: String,
    fix: String,
}

/// The checks that find more than before: by id, what the engine calls each and how many more there are.
type Rises = BTreeMap<String, (String, usize)>;

/// What the calls of `audit.fix` behind one press did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Digest {
    /// The faults of the whole font, for the button of a kind that is about the font.
    whole: Option<Whole>,
    /// Whether a call repaired anything.
    changed: bool,
    fixed: BTreeSet<String>,
    stays: BTreeMap<Stay, Why>,
    raised: Rises,
}

impl Digest {
    /// Before the calls: `letters` have no repair, so that no call names them. `whole`: the faults of the font, where the
    /// calls are about those.
    pub fn before<'n>(letters: impl IntoIterator<Item = &'n Arc<str>>, whole: Option<Whole>) -> Digest {
        let stay = |name: &Arc<str>| Stay { glyph: name.to_string(), check: String::new(), fix: String::new() };
        Digest { whole, stays: letters.into_iter().map(|name| (stay(name), Why::Drawing)).collect(), ..Digest::default() }
    }

    /// Adds what the next `call` did, by its `reply`.
    pub fn add(&mut self, call: &Value, reply: &Value) {
        // A call that ran and left all the faults of the font where they were repaired nothing.
        if !self.whole.as_ref().is_some_and(|whole| whole.stays(reply)) {
            let done: BTreeSet<(&str, &str)> = entries(reply, "applied").map(|entry| (text(entry, "glyph"), text(entry, "fix"))).collect();
            self.changed |= !done.is_empty();
            let glyphs: BTreeSet<&str> = done.iter().map(|(glyph, _)| *glyph).filter(|glyph| !glyph.is_empty()).collect();
            self.stays.retain(|stay, _| {
                let (glyph, fix) = (stay.glyph.as_str(), stay.fix.as_str());
                if fix.is_empty() { !glyphs.contains(glyph) } else { !done.contains(&(glyph, fix)) }
            });
            self.fixed.extend(glyphs.into_iter().map(str::to_string));
        }
        for entry in entries(reply, "skipped") {
            let glyph = text(entry, "glyph");
            if glyph.is_empty() {
                continue;
            }
            let why = match (text(entry, "takenBack"), text(entry, "held")) {
                ("faults", _) => Why::Faults,
                ("shape", _) => Why::Shape,
                ("blending", _) => Why::Blending,
                (_, "locked") => Why::Locked,
                (_, "components") => Why::Components,
                _ => Why::Drawing,
            };
            let stay = Stay { glyph: glyph.to_string(), check: text(entry, "check").to_string(), fix: text(entry, "fix").to_string() };
            self.stays.insert(stay, why);
        }
        self.unnamed(call, reply);
        // Masters that don't match are one fault, whichever check finds it: a call that repairs it can't bring it up.
        let known = entries(call, "checks").filter_map(Value::as_str).any(blending::unmatched);
        for entry in entries(reply, "raised").filter(|entry| !(known && blending::unmatched(text(entry, "check")))) {
            let number = |key: &str| entry.get(key).and_then(Value::as_u64).unwrap_or_default();
            let more = usize::try_from(number("after").saturating_sub(number("before"))).unwrap_or(usize::MAX);
            let (_, sum) = self.raised.entry(text(entry, "check").to_string()).or_insert_with(|| (text(entry, "label").to_string(), 0));
            *sum = sum.saturating_add(more);
        }
    }

    /// The faults that are still there in the glyphs `call` asked for, of which `reply` gives no reason. A call that names no
    /// glyphs is about all.
    fn unnamed(&mut self, call: &Value, reply: &Value) {
        let asked: Option<BTreeSet<&str>> = call.get("glyphs").map(|_| entries(call, "glyphs").filter_map(Value::as_str).collect());
        let named: BTreeSet<String> = self.stays.keys().map(|stay| stay.glyph.clone()).collect();
        for result in left(reply) {
            let Some(glyph) = result.pointer("/location/glyph").and_then(Value::as_str).filter(|glyph| !glyph.is_empty()) else { continue };
            if named.contains(glyph) || asked.as_ref().is_some_and(|asked| !asked.contains(glyph)) {
                continue;
            }
            let why = if self.fixed.contains(glyph) { Why::Part } else { Why::Drawing };
            self.stays.insert(Stay { glyph: glyph.to_string(), check: text(result, "check").to_string(), fix: String::new() }, why);
        }
    }

    /// After the calls of Fix All, whose rounds were looked at one by one: `before` and `after` them. What stays is what could
    /// be repaired and is still there, and new is only what no round settled.
    pub fn settle(&mut self, before: &[Arc<Kind>], after: &[Arc<Kind>]) {
        let mut there: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for kind in after.iter().filter(|kind| kind.fault()) {
            for letter in kind.letters.iter().filter(|letter| letter.is_safe()) {
                there.entry(&*letter.name).or_default().insert(fault(&kind.check));
            }
        }
        // The reason of a fault goes with that fault. One that names no check is about the whole glyph.
        self.stays
            .retain(|stay, _| there.get(stay.glyph.as_str()).is_some_and(|faults| stay.check.is_empty() || faults.contains(fault(&stay.check))));
        let named: BTreeSet<String> = self.stays.keys().map(|stay| stay.glyph.clone()).collect();
        for glyph in there.into_keys().filter(|glyph| !named.contains(*glyph)) {
            self.stays.insert(Stay { glyph: glyph.to_string(), check: String::new(), fix: String::new() }, Why::Part);
        }
        self.raised = risen(before, after);
    }

    /// Whether the calls repaired anything.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// How many glyphs stay for each reason.
    fn reasons(&self) -> BTreeMap<Why, usize> {
        let each: BTreeSet<(Why, &str)> = self.stays.iter().map(|(stay, why)| (*why, stay.glyph.as_str())).collect();
        let mut out: BTreeMap<Why, usize> = BTreeMap::new();
        for (why, _) in each {
            *out.entry(why).or_default() += 1;
        }
        out
    }

    /// Why nothing was repaired: the reason most glyphs have, when there is one.
    pub fn nothing<'w>(&self, words: &'w ChecksWords) -> &'w str {
        let reasons = self.reasons().into_iter().filter(|(why, _)| !matches!(why, Why::Part | Why::Drawing));
        // The first of those that are as many.
        let most = reasons.rev().max_by_key(|(_, n)| *n).map(|(why, _)| why);
        match most {
            Some(Why::Faults) => words.more_faults.as_str(),
            Some(Why::Shape) => words.other_shape.as_str(),
            Some(Why::Blending) => words.no_blend.as_str(),
            Some(Why::Locked) => words.locked.as_str(),
            Some(Why::Part | Why::Components | Why::Drawing) | None => words.nothing_fixed.as_str(),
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
                Why::Part => &words.stay_part,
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

/// What tells the fault behind `check` from others of a glyph: masters that don't match are one, whichever check finds it.
fn fault(check: &str) -> &str {
    if blending::unmatched(check) { "unmatched" } else { check }
}

/// What the checks of a call still find after it, but for what somebody ignores.
pub fn left(reply: &Value) -> impl Iterator<Item = &Value> {
    let results = reply.pointer("/remaining/results").and_then(Value::as_array).into_iter().flatten();
    results.filter(|result| result.get("ignored").and_then(Value::as_bool) != Some(true))
}

fn text<'v>(entry: &'v Value, key: &str) -> &'v str {
    entry.get(key).and_then(Value::as_str).unwrap_or_default()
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

    /// The faults of o, h and e are still there, and only o has a reason in the reply. That of n went with another, H has no
    /// repair, and nobody asked for x.
    #[test]
    fn what_stays_is_what_is_still_there() {
        let (without, check): (Arc<str>, &str) = (Arc::from("H"), "check.outlines.openPath");
        let results: Vec<Value> = ["o", "h", "e", "x"].iter().map(|glyph| json!({"check": check, "location": {"glyph": glyph}})).collect();
        let reply = json!({
            "applied": [{"glyph": "o", "fix": "close"}, {"glyph": "e", "fix": "close"}],
            "skipped": [{"glyph": "o", "check": check, "fix": "close", "takenBack": "shape"}],
            "remaining": {"results": results},
        });
        for (call, stay) in [(json!({"glyphs": ["o", "h", "n", "e"]}), 2), (json!({}), 3)] {
            let mut digest = Digest::before([&without], None);
            digest.add(&call, &reply);
            let words = "Fixed in 2 glyphs. Faults left in 1. Not fixed in 1: the glyph would look different.";
            assert_eq!(read(&digest), format!("{words} Not fixed in {stay}: Fix can't repair that drawing."));
        }
    }

    /// A call can run and leave every fault of the font. What does no harm, here lines that are as far apart by both numbers,
    /// is no fault before the call, nor after it.
    #[test]
    fn a_fault_of_the_font_is_repaired_only_when_fewer_are_left() {
        let results = |apart: &[f64]| -> Value {
            let result = |apart: &f64| json!({"id": "r", "check": "check.metrics.hheaMatchesTypo", "severity": "fail", "message": "m", "location": {}, "data": {"apart": apart}});
            apart.iter().map(result).collect()
        };
        let kinds = found::kinds(Some(&results(&[200.0, 100.0, 0.0])), &HashMap::new(), Writing::default(), &HashSet::new(), 90);
        let [kind] = kinds.as_slice() else { panic!("{kinds:?}") };
        let cases: [(&[f64], &str); 5] = [
            (&[200.0, 100.0], "Nothing could be fixed"),
            (&[200.0, 100.0, 0.0], "Nothing could be fixed"),
            (&[200.0, 0.0], "Fixed."),
            (&[0.0, 0.0], "Fixed."),
            (&[], "Fixed."),
        ];
        for (left, wanted) in cases {
            let mut digest = found::before(kind, None);
            digest.add(&json!({}), &json!({"applied": [{"fix": "syncVersion"}], "remaining": {"results": results(left)}}));
            assert_eq!((read(&digest).as_str(), digest.changed()), (wanted, wanted == "Fixed."), "{left:?}");
        }
    }

    /// Masters that still don't match for another reason are the same fault, but new where nobody asked about them.
    #[test]
    fn masters_that_do_not_match_for_another_reason_are_nothing_new() {
        let raised = json!({"glyph": "o", "check": "check.variations.nodeTypeMismatch", "label": "Node types", "before": 0, "after": 1});
        let reply = json!({"applied": [{"glyph": "o", "fix": "match"}], "raised": [raised]});
        let o: Arc<str> = Arc::from("o");
        for (call, new) in [(blending::call([&o]), false), (json!({"checks": ["check.outlines.openPath"], "glyphs": ["o"]}), true)] {
            let mut digest = Digest::default();
            digest.add(&call, &reply);
            assert_eq!(read(&digest).contains("New: "), new, "{}", read(&digest));
        }
    }

    /// Fix All repairs in rounds. The reason of a repair that was taken back goes when a later round settled the fault, also
    /// from a glyph with another fault, here o. Masters that still don't match for another reason are nothing new.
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
        let twice = "check.outlines.coincidentPoints";
        let before = kinds(&[(open, "n"), (open, "o"), (open, "h"), (count, "H"), (twice, "o")]);
        let after = kinds(&[(open, "h"), (kind, "H"), (twice, "o")]);
        let back = |glyph: &str| json!({"glyph": glyph, "check": open, "fix": "close", "takenBack": "faults"});
        let left: Vec<Value> =
            [(open, "h"), (open, "o"), (count, "H")].iter().map(|(check, glyph)| json!({"check": check, "location": {"glyph": glyph}})).collect();
        let mut digest = Digest::default();
        let reply = json!({"applied": [{"glyph": "n", "fix": "close"}], "skipped": [back("o"), back("h")], "remaining": {"results": left}});
        digest.add(&json!({"glyphs": ["n", "o", "h", "H"]}), &reply);
        digest.settle(&before, &after);
        let words = [
            "Fixed in 1 glyph. Faults left in 1.",
            "Not fixed in 1: that would make more faults than it repairs.",
            "Not fixed in 1: Fix can't repair that drawing.",
        ];
        assert_eq!(read(&digest), words.join(" "));
        digest.settle(&after, &before);
        assert!(read(&digest).ends_with("New: Open paths (2)."), "{}", read(&digest));
    }
}
