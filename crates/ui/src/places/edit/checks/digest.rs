//! What a repair did, for the words one reads after it: how many glyphs it repaired, why the others stay, and what is new.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_model::Font;
use serde_json::Value;

use super::ChecksWords;
use super::found::Kind;
use super::plain::PlainWords;
use crate::app::tongue::Tongue;
use crate::shell::font_audit::run::Severity;

/// Most checks one names that find more than before.
const NAMED: usize = 3;

/// Why a glyph stays as it is, in the order one reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// The repair was taken back: it left more faults, another shape, or weights that don't match.
    Faults,
    Shape,
    Blending,
    Locked,
    /// No repair fits its drawing.
    Drawing,
}

/// The checks that find more than before: by id, what the engine calls each and how many more there are.
pub type Rises = BTreeMap<String, (String, usize)>;

/// What the calls of `audit.fix` behind one press did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Digest {
    /// Whether a call changed anything.
    changed: bool,
    fixed: BTreeSet<String>,
    /// The glyphs with something that stays, each with the fix that was tried, which is empty where none was.
    stays: BTreeMap<(String, String), Why>,
    pub raised: Rises,
}

impl Digest {
    /// Before the calls: `letters` have no repair, so that no call names them.
    pub fn left<'n>(letters: impl IntoIterator<Item = &'n Arc<str>>) -> Digest {
        Digest { stays: letters.into_iter().map(|name| ((name.to_string(), String::new()), Why::Drawing)).collect(), ..Digest::default() }
    }

    /// Adds what the next call did, by its `reply`. `font` tells which glyphs are locked.
    pub fn add(&mut self, reply: &Value, font: &Font) {
        let text = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        for entry in entries(reply, "applied") {
            self.changed = true;
            let glyph = text(entry, "glyph");
            if !glyph.is_empty() {
                self.stays.remove(&(glyph.clone(), text(entry, "fix")));
                self.fixed.insert(glyph);
            }
        }
        for entry in entries(reply, "skipped") {
            let glyph = text(entry, "glyph");
            if glyph.is_empty() {
                continue;
            }
            let why = match entry.get("takenBack").and_then(Value::as_str) {
                Some("faults") => Why::Faults,
                Some("shape") => Why::Shape,
                Some("blending") => Why::Blending,
                _ if font.glyph(&glyph).is_some_and(|glyph| glyph.info.locked) => Why::Locked,
                _ => Why::Drawing,
            };
            self.stays.insert((glyph, text(entry, "fix")), why);
        }
        for entry in entries(reply, "raised") {
            let number = |key: &str| entry.get(key).and_then(Value::as_u64).unwrap_or_default();
            let more = usize::try_from(number("after").saturating_sub(number("before"))).unwrap_or(usize::MAX);
            let (_, sum) = self.raised.entry(text(entry, "check")).or_insert_with(|| (text(entry, "label"), 0));
            *sum = sum.saturating_add(more);
        }
    }

    /// Whether the calls changed the font.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// How many glyphs stay for each reason.
    fn reasons(&self) -> BTreeMap<Why, usize> {
        let each: BTreeSet<(Why, &str)> = self.stays.iter().map(|((glyph, _), why)| (*why, glyph.as_str())).collect();
        let mut out = BTreeMap::new();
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
            Some(Why::Drawing) | None => words.nothing_fixed.as_str(),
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

/// The checks that find more in `after` than in `before`, but for notes.
pub fn risen(before: &[Arc<Kind>], after: &[Arc<Kind>]) -> Rises {
    let count = |kinds: &[Arc<Kind>], check: &str| kinds.iter().filter(|kind| kind.check == check).map(|kind| kind.count).sum::<usize>();
    let mut out = Rises::new();
    for kind in after.iter().filter(|kind| kind.worst > Severity::Info) {
        let more = count(after, &kind.check).saturating_sub(count(before, &kind.check));
        if more > 0 {
            out.insert(kind.check.clone(), (kind.label.clone(), more));
        }
    }
    out
}

/// The entries of the list `key` of a reply.
fn entries<'v>(reply: &'v Value, key: &str) -> impl Iterator<Item = &'v Value> {
    reply.get(key).and_then(Value::as_array).into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use craft::ui::runtime::env::WordSet as _;
    use serde_json::json;

    use super::*;

    /// What one reads after some calls, by what they replied. The n of the font is locked.
    #[test]
    fn the_words_say_how_many_were_repaired_why_the_others_stay_and_what_is_new() {
        let mut s = crate::places::testing::font();
        let locked = s.edit("a lock", |font| {
            font.glyph_mut("n")?.info.locked = true;
            Ok(())
        });
        assert!(locked.is_ok());
        let done = |glyph: &str, fix: &str| json!({"glyph": glyph, "fix": fix});
        let back = |glyph: &str, fix: &str, why: &str| json!({"glyph": glyph, "fix": fix, "takenBack": why, "reason": "taken back"});
        let raised = |check: &str, label: &str, after: u64| json!({"glyph": "o", "check": check, "label": label, "before": 1, "after": after});
        let crossed = raised("check.outlines.crossedHandles", "Crossed handles", 2);
        let many: Vec<Value> = ["a", "b", "c", "d"].iter().zip([2, 5, 3, 4]).map(|(id, n)| raised(id, &id.to_uppercase(), n)).collect();
        let cases = [
            // Two layers of a glyph count once.
            (vec![json!({"applied": [done("o", "round"), done("o", "round")]})], "Fixed in 1 glyph."),
            (
                vec![
                    json!({"applied": [done("o", "tidy"), done("h", "tidy")], "skipped": [back("H", "tidy", "blending"), {"glyph": "n", "reason": "locked"}]}),
                ],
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
            (vec![json!({"applied": [{"fix": "syncVersion"}]})], "Fixed."),
            (
                vec![json!({"skipped": [back("o", "tidy", "shape"), back("h", "tidy", "blending"), back("H", "tidy", "blending")]})],
                "Not fixed: the weights would no longer match. Press the glyph to draw it.",
            ),
            (vec![json!({"skipped": [{"glyph": "n", "reason": "locked"}]})], "Not fixed: the glyph is locked."),
            (vec![json!({"applied": [], "skipped": []})], "Nothing could be fixed"),
        ];
        let (words, plain, t) = (ChecksWords::english(), PlainWords::english(), Tongue::default());
        for (replies, wanted) in cases {
            let mut digest = Digest::default();
            for reply in &replies {
                if let Ok(font) = s.font() {
                    digest.add(reply, font);
                }
            }
            assert_eq!(digest.text(&words, &plain, &t), wanted, "{replies:?}");
        }
        let mut digest = Digest::left([&Arc::from("H")]);
        if let Ok(font) = s.font() {
            digest.add(&json!({"applied": [done("o", "tidy")]}), font);
        }
        assert_eq!(digest.text(&words, &plain, &t), "Fixed in 1 glyph. Not fixed in 1: Fix can't repair that drawing.");
    }
}
