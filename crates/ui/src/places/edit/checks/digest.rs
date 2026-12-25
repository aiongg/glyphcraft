//! What a repair did, for the words one reads after it: how many glyphs it repaired, why the others stay, and what is new.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::Value;

use super::found::{About, Kind, Whole};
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
    /// No repair fits.
    Drawing,
}

impl Why {
    /// Whether it only says that something is left, as nothing tells more.
    fn general(self) -> bool {
        matches!(self, Why::Part | Why::Drawing)
    }
}

/// The checks that find more than before: by id, what the engine calls each and how many more there are.
type Rises = BTreeMap<String, (String, usize)>;

/// What the calls of `audit.fix` behind one press did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Digest {
    /// The faults that are in no glyph, for the button of a kind of those.
    whole: Option<Whole>,
    /// How many faults in no glyph the calls left.
    rest: usize,
    /// Whether a call repaired anything.
    changed: bool,
    fixed: BTreeSet<String>,
    /// The faults that are still there, by glyph and [`fault`], which is empty for a glyph without a repair.
    stays: BTreeMap<(String, String), Why>,
    raised: Rises,
}

impl Digest {
    /// Before the calls: `letters` have no repair, so that no call names them. `whole`: the faults that are in no glyph, where
    /// the calls are about those.
    pub fn before<'n>(letters: impl IntoIterator<Item = &'n Arc<str>>, whole: Option<Whole>) -> Digest {
        let stays = letters.into_iter().map(|name| ((name.to_string(), String::new()), Why::Drawing)).collect();
        Digest { whole, stays, ..Digest::default() }
    }

    /// Adds what the next `call` did, by its `reply`. What stays is what the checks still find: the reply only gives the
    /// reasons, also for what a later step repaired all the same.
    pub fn add(&mut self, call: &Value, reply: &Value) {
        let checks: BTreeSet<&str> = names(call, "checks").map(fault).collect();
        // A call that names no glyphs is about all.
        let asked: Option<BTreeSet<&str>> = call.get("glyphs").map(|_| names(call, "glyphs").collect());
        let left: BTreeSet<(&str, &str)> = left(reply)
            .filter_map(|result| Some((result.pointer("/location/glyph")?.as_str()?, fault(text(result, "check")))))
            .filter(|(glyph, _)| !glyph.is_empty() && asked.as_ref().is_none_or(|asked| asked.contains(glyph)))
            .collect();

        self.rest = self.whole.as_ref().map_or(0, |whole| whole.left(reply));
        // A call can run and leave all those faults where they were.
        if !self.whole.as_ref().is_some_and(|whole| self.rest > 0 && self.rest >= whole.count()) {
            for entry in entries(reply, "applied") {
                match (text(entry, "glyph"), &asked) {
                    // A step for many glyphs names none.
                    ("", Some(asked)) => {
                        let still: BTreeSet<&str> = left.iter().map(|(glyph, _)| *glyph).collect();
                        let gone = asked.iter().filter(|glyph| !still.contains(*glyph)).map(|glyph| (*glyph).to_string());
                        let before = self.fixed.len();
                        self.fixed.extend(gone);
                        self.changed |= self.fixed.len() > before;
                    }
                    ("", None) => self.changed = true,
                    (glyph, _) => {
                        self.changed = true;
                        self.fixed.insert(glyph.to_string());
                    }
                }
            }
        }

        // By glyph and fault, which is empty where the reply names no check.
        let mut reasons: BTreeMap<(&str, &str), Why> = BTreeMap::new();
        for entry in entries(reply, "skipped") {
            let why = match (text(entry, "takenBack"), text(entry, "held")) {
                ("faults", _) => Why::Faults,
                ("shape", _) => Why::Shape,
                ("blending", _) => Why::Blending,
                (_, "locked") => Why::Locked,
                (_, "components") => Why::Components,
                _ => continue,
            };
            reasons.entry((text(entry, "glyph"), fault(text(entry, "check")))).or_insert(why);
        }
        self.stays
            .retain(|(glyph, fault), _| !checks.contains(fault.as_str()) || asked.as_ref().is_some_and(|asked| !asked.contains(glyph.as_str())));
        for (glyph, fault) in left {
            let general = if self.fixed.contains(glyph) { Why::Part } else { Why::Drawing };
            let why = reasons.get(&(glyph, fault)).or_else(|| reasons.get(&(glyph, ""))).copied().unwrap_or(general);
            self.stays.insert((glyph.to_string(), fault.to_string()), why);
        }

        // Masters that don't match are one fault, whichever check finds it: a call that repairs it can't bring it up.
        for entry in entries(reply, "raised") {
            let check = text(entry, "check");
            if blending::unmatched(check) && checks.contains(fault(check)) {
                continue;
            }
            let number = |key: &str| entry.get(key).and_then(Value::as_u64).unwrap_or_default();
            let more = usize::try_from(number("after").saturating_sub(number("before"))).unwrap_or(usize::MAX);
            let (_, sum) = self.raised.entry(check.to_string()).or_insert_with(|| (text(entry, "label").to_string(), 0));
            *sum = sum.saturating_add(more);
        }
    }

    /// After the calls of Fix All, whose rounds were looked at one by one: `before` and `after` them. What stays is what could
    /// be repaired and is still there, and new is only what no round settled.
    pub fn settle(&mut self, before: &[Arc<Kind>], after: &[Arc<Kind>]) {
        let mut there: BTreeSet<(String, String)> = BTreeSet::new();
        for kind in after.iter().filter(|kind| kind.fault() && kind.about == About::Letters) {
            let letters = kind.letters.iter().filter(|letter| letter.is_safe());
            there.extend(letters.map(|letter| (letter.name.to_string(), fault(&kind.check).to_string())));
        }
        self.stays.retain(|of, _| there.contains(of));
        for of in there {
            self.stays.entry(of).or_insert(Why::Part);
        }
        self.rest = after.iter().map(|kind| kind.loose()).sum();
        self.raised = risen(before, after);
    }

    /// Whether the calls repaired anything.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// How many glyphs stay for each reason. That something is left is told only of a glyph without another reason.
    fn reasons(&self) -> BTreeMap<Why, usize> {
        let mut each: BTreeMap<&str, BTreeSet<Why>> = BTreeMap::new();
        for ((glyph, _), why) in &self.stays {
            each.entry(glyph).or_default().insert(*why);
        }
        let mut out: BTreeMap<Why, usize> = BTreeMap::new();
        for whys in each.values() {
            let told = whys.iter().any(|why| !why.general());
            for why in whys.iter().filter(|why| !told || !why.general()).take(if told { usize::MAX } else { 1 }) {
                *out.entry(*why).or_default() += 1;
            }
        }
        out
    }

    /// Why nothing was repaired: the reason most glyphs have, when there is one.
    pub fn nothing<'w>(&self, words: &'w ChecksWords) -> &'w str {
        let reasons = self.reasons().into_iter().filter(|(why, _)| !why.general());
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
        let mut out = vec![match (self.fixed.len(), self.rest) {
            (0, 0) => words.fixed_font.as_str().to_string(),
            (0, left) => words.fixed_part.fill(&[("n", t.count(left).as_str())]),
            (n, _) => words.fixed.text(n as u64, &t.count(n)),
        }];
        if !self.fixed.is_empty() && self.rest > 0 {
            out.push(words.font_left.fill(&[("n", t.count(self.rest).as_str())]));
        }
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
pub fn fault(check: &str) -> &str {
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

/// The names in the list `key` of a call.
fn names<'v>(call: &'v Value, key: &str) -> impl Iterator<Item = &'v str> {
    entries(call, key).filter_map(Value::as_str)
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

    use super::super::found::{self, Chosen, Writing};
    use super::*;

    fn read(digest: &Digest) -> String {
        digest.text(&ChecksWords::english(), &PlainWords::english(), &Tongue::default())
    }

    /// A call for the faults `tidy` and `round` of `glyphs`, or of all without any.
    fn asks(glyphs: &[&str]) -> Value {
        let mut call = json!({"checks": ["tidy", "round"]});
        if !glyphs.is_empty() {
            call["glyphs"] = json!(glyphs);
        }
        call
    }

    /// Its reply: the glyphs with a step, what was skipped, and what the checks still find.
    fn replies(applied: &[&str], skipped: &[Value], left: &[(&str, &str)]) -> Value {
        let applied: Vec<Value> = applied.iter().map(|glyph| json!({"glyph": glyph, "fix": "f"})).collect();
        let left: Vec<Value> = left.iter().map(|(glyph, check)| json!({"check": check, "location": {"glyph": glyph}})).collect();
        json!({"applied": applied, "skipped": skipped, "remaining": {"results": left}})
    }

    /// What one reads after some calls, beside [`what_stays_is_what_is_left_whatever_was_pressed_and_whatever_the_reason`].
    #[test]
    fn the_words_say_how_many_were_repaired_why_the_others_stay_and_what_is_new() {
        let back = |glyph: &str, check: &str, why: &str| json!({"glyph": glyph, "check": check, "fix": "f", "takenBack": why});
        let held = |glyph: &str, why: &str| json!({"glyph": glyph, "fix": "f", "held": why});
        let raised = |check: &str, label: &str, after: u64| json!({"glyph": "o", "check": check, "label": label, "before": 1, "after": after});
        let new = |raised: Vec<Value>| {
            let mut reply = replies(&["o"], &[], &[]);
            reply["raised"] = json!(raised);
            reply
        };
        // A step for many glyphs names none.
        let loose = |skipped: &[Value], left: &[(&str, &str)]| {
            let mut reply = replies(&[], skipped, left);
            reply["applied"] = json!([{"fix": "f"}]);
            reply
        };
        let many: Vec<Value> = ["a", "b", "c", "d"].iter().zip([2, 5, 3, 4]).map(|(id, n)| raised(id, &id.to_uppercase(), n)).collect();
        let (all, one, two, font) = (asks(&["o", "h", "H", "n"]), asks(&["o"]), asks(&["o", "h"]), asks(&[]));
        let cases = [
            // Two layers of a glyph count once.
            (vec![(&one, replies(&["o", "o"], &[], &[]))], "Fixed in 1 glyph."),
            (vec![(&one, new(many))], "Fixed in 1 glyph. New: B (4), D (3), C (2), …."),
            // A reason belongs to its fault. The other fault of the glyph is not told of beside it.
            (
                vec![(&one, replies(&["o"], &[back("o", "tidy", "shape")], &[("o", "tidy"), ("o", "round")]))],
                "Fixed in 1 glyph. Not fixed in 1: the glyph would look different.",
            ),
            (vec![(&one, replies(&["o"], &[back("o", "tidy", "shape")], &[("o", "round")]))], "Fixed in 1 glyph. Problems left in 1."),
            // A later call repairs what an earlier one could not, and is not about H.
            (
                vec![
                    (&all, replies(&["h"], &[back("o", "tidy", "faults"), back("H", "tidy", "shape")], &[("o", "tidy"), ("H", "tidy")])),
                    (&one, replies(&["o"], &[], &[])),
                ],
                "Fixed in 2 glyphs. Not fixed in 1: the glyph would look different.",
            ),
            // One that was repaired has a fault again.
            (vec![(&one, replies(&["o"], &[], &[])), (&one, replies(&[], &[], &[("o", "round")]))], "Fixed in 1 glyph. Problems left in 1."),
            (vec![(&font, loose(&[], &[]))], "Fixed."),
            (vec![(&two, loose(&[held("h", "locked")], &[("h", "tidy")]))], "Fixed in 1 glyph. Not fixed in 1: locked."),
            (vec![(&two, loose(&[], &[("o", "tidy"), ("h", "tidy")]))], "Nothing could be fixed"),
            // The reason most glyphs have.
            (
                vec![(
                    &all,
                    replies(
                        &[],
                        &[back("o", "tidy", "shape"), back("h", "tidy", "blending"), back("H", "tidy", "blending")],
                        &[("o", "tidy"), ("h", "tidy"), ("H", "tidy")],
                    ),
                )],
                "Not fixed: the masters would no longer match. Press the glyph to draw it.",
            ),
        ];
        for (calls, wanted) in cases {
            let mut digest = Digest::default();
            for (call, reply) in &calls {
                digest.add(call, reply);
            }
            assert_eq!(read(&digest), wanted, "{calls:?}");
        }
    }

    /// The faults of h and e are still there, and the reply gives no reason. That of n went with another, H has no repair, and
    /// nobody asked for x.
    #[test]
    fn a_glyph_the_reply_does_not_name_stays_when_its_fault_is_still_there() {
        let without: Arc<str> = Arc::from("H");
        let reply = replies(&["o", "e"], &[], &[("h", "tidy"), ("e", "tidy"), ("x", "tidy")]);
        for (call, stay) in [(asks(&["o", "h", "n", "e"]), 2), (asks(&[]), 3)] {
            let mut digest = Digest::before([&without], None);
            digest.add(&call, &reply);
            assert_eq!(read(&digest), format!("Fixed in 2 glyphs. Problems left in 1. Not fixed in {stay}: no automatic fix."));
        }
    }

    /// What a look finds: the check, the glyph, and whether Fix All may repair it. That of z has no repair.
    fn kinds(found: &[(&str, &str, bool)]) -> Vec<Arc<Kind>> {
        let result = |(check, glyph, safe): &(&str, &str, bool)| {
            let mends = *glyph != "z";
            let fix = json!({"available": mends, "safe": mends && *safe});
            json!({"id": "r", "check": check, "severity": "fail", "message": "m", "location": {"glyph": glyph}, "fix": fix})
        };
        let results: Vec<Value> = found.iter().map(result).collect();
        found::kinds(Some(&json!(results)), &HashMap::new(), Writing::default(), &HashSet::new(), 90)
    }

    /// Faults of the font, or of a pair, whose lines are `apart`. None apart does no harm, and is no fault.
    fn loose_results(place: &Value, apart: &[f64]) -> Value {
        let result = |apart: &f64| {
            json!({
                "id": "r", "check": "check.metrics.hheaMatchesTypo", "severity": "fail", "message": "m", "location": place,
                "data": {"apart": apart}, "fix": {"available": true, "safe": true},
            })
        };
        apart.iter().map(result).collect()
    }

    /// What is known before the call of a Fix pressed for all of the one kind in `pressed`, and that call, in a font where a
    /// look finds `there`.
    fn fix(pressed: &[Arc<Kind>], there: &[Arc<Kind>]) -> Option<(Value, Digest)> {
        let [kind] = pressed else { panic!("{pressed:?}") };
        let letters: Vec<usize> = (0..kind.letters.len()).collect();
        Chosen::of(kind, (kind.about == About::Letters).then_some(&letters[..]), Vec::new()).among(there)
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Press {
        Fix,
        /// Fix, which another repair came before.
        Behind,
        FixAll,
        /// Fix All whose second round goes on with what the first left.
        TwoRounds,
    }
    const PRESSES: [Press; 4] = [Press::Fix, Press::Behind, Press::FixAll, Press::TwoRounds];

    /// Every state of o after a press, with every reason the reply can give for it, alone and beside e, which is repaired:
    /// each reads the same whichever button it was. Then the same for the faults that are in no glyph.
    #[test]
    fn what_stays_is_what_is_left_whatever_was_pressed_and_whatever_the_reason() {
        const TWICE: &str = "check.outlines.coincidentPoints";
        const COUNT: &str = "check.variations.nodeCount";
        const TYPES: &str = "check.variations.nodeTypeMismatch";
        const OPEN: &str = "check.outlines.openPath";
        // What the reply says of o, how one reads that beside a repair, and how when nothing was repaired.
        let reasons = [
            (json!({}), "", "Nothing could be fixed"),
            (json!({"held": "locked"}), "Not fixed in 1: locked.", "Not fixed: the glyph or one of its components is locked."),
            (json!({"held": "components"}), "Not fixed in 1: components aren’t decomposed with Fix All.", "Nothing could be fixed"),
            (
                json!({"takenBack": "blending"}),
                "Not fixed in 1: the masters would no longer match.",
                "Not fixed: the masters would no longer match. Press the glyph to draw it.",
            ),
            (
                json!({"takenBack": "faults"}),
                "Not fixed in 1: that would make more problems than it solves.",
                "Not fixed: that would make more problems than it solves. Press the glyph to draw it.",
            ),
            (
                json!({"takenBack": "shape"}),
                "Not fixed in 1: the glyph would look different.",
                "Not fixed: the glyph would look different. Press the glyph to draw it.",
            ),
        ];
        // The fault, and the check that finds it afterwards: masters that don't match can do so for another reason.
        for (check, later) in [(TWICE, TWICE), (COUNT, TYPES)] {
            let checks: Vec<&str> = if check == COUNT { blending::UNMATCHED.to_vec() } else { vec![check] };
            let call = |glyphs: &[&str]| json!({"checks": checks, "glyphs": glyphs});
            for (reason, beside, alone) in &reasons {
                let mut skipped = reason.clone();
                skipped["glyph"] = json!("o");
                if reason.get("takenBack").is_some() {
                    skipped["check"] = json!(check);
                }
                let skipped = if *reason == json!({}) { Vec::new() } else { vec![skipped] };
                // Whether a step was made on o, and whether its fault is still there.
                for (step, stays) in [(true, false), (true, true), (false, true)] {
                    for e in [false, true] {
                        for new in [false, true] {
                            for press in PRESSES {
                                let mut applied = if step { vec!["o"] } else { Vec::new() };
                                applied.extend(e.then_some("e"));
                                // Fix All is off where it repairs nothing, and goes on only after a round that repaired something.
                                let cannot = match press {
                                    Press::Fix | Press::Behind => applied.is_empty() && new,
                                    Press::FixAll => applied.is_empty(),
                                    Press::TwoRounds => !e,
                                };
                                if cannot {
                                    continue;
                                }
                                let left = if stays { vec![("o", later)] } else { Vec::new() };
                                let mut raised = Vec::new();
                                if new {
                                    raised.push(json!({"glyph": "o", "check": OPEN, "label": "Open", "before": 0, "after": 1}));
                                }
                                if stays && later != check {
                                    raised.push(json!({"glyph": "o", "check": later, "label": "Types", "before": 0, "after": 1}));
                                }
                                let mut reply = replies(&applied, &skipped, &left);
                                reply["raised"] = json!(raised);
                                let mut asked = vec!["o"];
                                asked.extend(e.then_some("e"));
                                let mut digest = Digest::default();
                                match press {
                                    Press::Fix | Press::FixAll => digest.add(&call(&asked), &reply),
                                    Press::Behind => {
                                        // The first settled h and z, which this press was about as well.
                                        let pressed: Vec<(&str, &str, bool)> =
                                            asked.iter().chain(&["h", "z"]).map(|glyph| (check, *glyph, true)).collect();
                                        let mut there = vec![("o", later)];
                                        there.extend(e.then_some(("e", check)));
                                        let there: Vec<(&str, &str, bool)> = there.iter().map(|(glyph, check)| (*check, *glyph, true)).collect();
                                        let (anew, before) = fix(&kinds(&pressed), &kinds(&there)).unwrap();
                                        digest = before;
                                        digest.add(&anew, &reply);
                                    }
                                    Press::TwoRounds => {
                                        digest.add(&call(&asked), &replies(&["e"], &skipped, &[("o", check)]));
                                        let mut second = replies(if step { &["o"] } else { &[] }, &skipped, &left);
                                        second["raised"] = json!(raised);
                                        digest.add(&call(&["o"]), &second);
                                    }
                                }
                                if matches!(press, Press::FixAll | Press::TwoRounds) {
                                    let before: Vec<(&str, &str, bool)> = asked.iter().map(|glyph| (check, *glyph, true)).collect();
                                    let mut after: Vec<(&str, &str, bool)> = left.iter().map(|(glyph, check)| (*check, *glyph, true)).collect();
                                    after.extend(new.then_some((OPEN, "o", false)));
                                    digest.settle(&kinds(&before), &kinds(&after));
                                }
                                let wanted = match applied.len() {
                                    0 => (*alone).to_string(),
                                    n => {
                                        let fixed = if n == 1 { "Fixed in 1 glyph." } else { "Fixed in 2 glyphs." };
                                        let stay = match (stays, step) {
                                            (false, _) => "",
                                            (true, _) if !beside.is_empty() => *beside,
                                            (true, true) => "Problems left in 1.",
                                            (true, false) => "Not fixed in 1: Fix can’t repair that.",
                                        };
                                        let new = if new { "New: Open paths (1)." } else { "" };
                                        [fixed, stay, new].into_iter().filter(|part| !part.is_empty()).collect::<Vec<&str>>().join(" ")
                                    }
                                };
                                let case = format!("{check}, {reason}, step {step}, stays {stays}, e {e}, new {new}, {press:?}");
                                assert_eq!(read(&digest), wanted, "{case}");
                                assert_eq!(digest.changed(), !applied.is_empty(), "{case}");
                            }
                        }
                    }
                }
            }
        }
        // A step for many glyphs, here o and e, names none. z has no repair, and `still` is whether its fault is there.
        let held = json!({"glyph": "o", "held": "locked"});
        for (stays, skipped, still, wanted) in [
            (false, vec![], false, "Fixed in 2 glyphs."),
            (false, vec![], true, "Fixed in 2 glyphs. Not fixed in 1: Fix can’t repair that."),
            (true, vec![], false, "Fixed in 1 glyph. Not fixed in 1: Fix can’t repair that."),
            (true, vec![held.clone()], false, "Fixed in 1 glyph. Not fixed in 1: locked."),
            (true, vec![held.clone()], true, "Fixed in 1 glyph. Not fixed in 1: locked. Not fixed in 1: Fix can’t repair that."),
        ] {
            let found = |glyphs: &[&str]| kinds(&glyphs.iter().map(|glyph| (TWICE, *glyph, true)).collect::<Vec<(&str, &str, bool)>>());
            let call = |glyphs: &[&str]| json!({"checks": [TWICE], "glyphs": glyphs});
            let reply = |stays: bool| {
                let mut reply = replies(&[], &skipped, if stays { &[("o", TWICE)] } else { &[] });
                reply["applied"] = json!([{"fix": "f"}]);
                reply
            };
            for press in PRESSES {
                let there = if still { found(&["o", "e", "z"]) } else { found(&["o", "e"]) };
                let digest = match press {
                    Press::Fix | Press::Behind => {
                        // The repair before settled h, and z where it is not there any more.
                        let pressed = if press == Press::Behind { found(&["o", "e", "h", "z"]) } else { there.clone() };
                        let (call, mut digest) = fix(&pressed, &there).unwrap();
                        digest.add(&call, &reply(stays));
                        digest
                    }
                    // Fix All leaves out what has no repair.
                    Press::FixAll | Press::TwoRounds if still => continue,
                    Press::FixAll | Press::TwoRounds => {
                        let mut digest = Digest::default();
                        if press == Press::TwoRounds {
                            digest.add(&call(&["o", "e"]), &reply(true));
                            digest.add(&call(&["o"]), &reply(stays));
                        } else {
                            digest.add(&call(&["o", "e"]), &reply(stays));
                        }
                        digest.settle(&there, &if stays { found(&["o"]) } else { Vec::new() });
                        digest
                    }
                };
                assert_eq!(read(&digest), wanted, "a step without a glyph, stays {stays}, z {still}, {press:?}");
            }
        }
        // Faults in no glyph: there were two, and one more that does no harm.
        const THREE: &[f64] = &[300.0, 200.0, 100.0];
        const TWO: &[f64] = &[200.0, 100.0, 0.0];
        const ONE: &[f64] = &[200.0, 0.0];
        const NONE: &[f64] = &[0.0];
        const NOBODY: &[&str] = &[];
        const O: &[&str] = &["o"];
        for place in [json!({}), json!({"pair": ["A", "V"]})] {
            let look = |apart: &[f64]| found::kinds(Some(&loose_results(&place, apart)), &HashMap::new(), Writing::default(), &HashSet::new(), 90);
            let reply = |applied: &[&str], apart: &[f64]| {
                let mut reply = replies(applied, &[], &[]);
                if applied.is_empty() {
                    reply["applied"] = json!([{"fix": "f"}]);
                }
                reply["remaining"]["results"] = loose_results(&place, apart);
                reply
            };
            // What was there when Fix began: fewer than at the press where another repair came before it, of whatever kind.
            for (there, left, wanted) in [
                (TWO, TWO, "Nothing could be fixed"),
                (TWO, ONE, "Fixed in part: 1 left."),
                (TWO, NONE, "Fixed."),
                (ONE, ONE, "Nothing could be fixed"),
                (ONE, NONE, "Fixed."),
                (NONE, NONE, "Nothing could be fixed"),
            ] {
                let digest = fix(&look(TWO), &look(there)).map_or_else(Digest::default, |(call, mut digest)| {
                    digest.add(&call, &reply(&[], left));
                    digest
                });
                assert_eq!((read(&digest).as_str(), digest.changed()), (wanted, wanted.starts_with("Fixed")), "{place}, {there:?}, {left:?}");
            }
            // Beside a new fault, and beside o, which is locked.
            for left in [ONE, NONE] {
                for new in [false, true] {
                    for locked in [false, true] {
                        for press in PRESSES {
                            let glyphs: &[(&str, &str)] = if locked { &[("o", TWICE)] } else { &[] };
                            let reply = |apart: &[f64]| {
                                let mut reply = replies(&[], if locked { std::slice::from_ref(&held) } else { &[] }, glyphs);
                                reply["applied"] = json!([{"fix": "f"}]);
                                if new {
                                    reply["raised"] = json!([{"glyph": "o", "check": OPEN, "label": "Open", "before": 0, "after": 1}]);
                                }
                                if let (Value::Array(all), Value::Array(loose)) = (&mut reply["remaining"]["results"], loose_results(&place, apart)) {
                                    all.extend(loose);
                                }
                                reply
                            };
                            let digest = match press {
                                Press::Fix | Press::Behind => {
                                    let pressed = if press == Press::Behind { THREE } else { TWO };
                                    let (call, mut digest) = fix(&look(pressed), &look(TWO)).unwrap();
                                    digest.add(&call, &reply(left));
                                    digest
                                }
                                Press::FixAll | Press::TwoRounds => {
                                    let mut digest = Digest::default();
                                    let call = json!({"checks": ["check.metrics.hheaMatchesTypo", TWICE]});
                                    if press == Press::TwoRounds {
                                        digest.add(&call, &reply(ONE));
                                    }
                                    digest.add(&call, &reply(left));
                                    let o: Vec<(&str, &str, bool)> = glyphs.iter().map(|(glyph, check)| (*check, *glyph, true)).collect();
                                    let (mut before, mut after) = (look(TWO), look(left));
                                    before.extend(kinds(&o));
                                    after.extend(kinds(&o));
                                    after.extend(kinds(if new { &[(OPEN, "o", false)] } else { &[] }));
                                    digest.settle(&before, &after);
                                    digest
                                }
                            };
                            let wanted = [
                                if left == ONE { "Fixed in part: 1 left." } else { "Fixed." },
                                if locked { "Not fixed in 1: locked." } else { "" },
                                if new { "New: Open paths (1)." } else { "" },
                            ];
                            let wanted = wanted.into_iter().filter(|part| !part.is_empty()).collect::<Vec<&str>>().join(" ");
                            assert_eq!(read(&digest), wanted, "{place}, {left:?}, new {new}, locked {locked}, {press:?}");
                        }
                    }
                }
            }
            // Fix All, alone and beside a glyph.
            for (applied, left, wanted) in [
                (NOBODY, ONE, "Fixed in part: 1 left."),
                (NOBODY, NONE, "Fixed."),
                (O, TWO, "Fixed in 1 glyph. Left in the font: 2."),
                (O, NONE, "Fixed in 1 glyph."),
            ] {
                let mut digest = Digest::default();
                digest.add(&asks(&[]), &reply(applied, left));
                digest.settle(&look(TWO), &look(left));
                assert_eq!(read(&digest), wanted, "{place}, {applied:?}, {left:?}");
            }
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
        let (open, count, kind) = ("check.outlines.openPath", "check.variations.nodeCount", "check.variations.nodeTypeMismatch");
        let twice = "check.outlines.coincidentPoints";
        let before = kinds(&[(open, "n", true), (open, "o", true), (open, "h", true), (count, "H", true), (twice, "o", true)]);
        let after = kinds(&[(open, "h", true), (kind, "H", true), (twice, "o", true)]);
        let back = |glyph: &str| json!({"glyph": glyph, "check": open, "fix": "close", "takenBack": "faults"});
        let left: Vec<Value> =
            [(open, "h"), (open, "o"), (count, "H")].iter().map(|(check, glyph)| json!({"check": check, "location": {"glyph": glyph}})).collect();
        let mut digest = Digest::default();
        let reply = json!({"applied": [{"glyph": "n", "fix": "close"}], "skipped": [back("o"), back("h")], "remaining": {"results": left}});
        digest.add(&json!({"checks": [open, count, twice], "glyphs": ["n", "o", "h", "H"]}), &reply);
        digest.settle(&before, &after);
        let words = [
            "Fixed in 1 glyph. Problems left in 1.",
            "Not fixed in 1: that would make more problems than it solves.",
            "Not fixed in 1: Fix can’t repair that.",
        ];
        assert_eq!(read(&digest), words.join(" "));
        digest.settle(&after, &before);
        assert!(read(&digest).ends_with("New: Open paths (2)."), "{}", read(&digest));
    }
}
