//! What is wrong with the ending of a glyph name: one no feature uses (`a.smcp2`), two in an order in which no feature
//! reaches the glyph (`h.ss02.sc`), a code of no language (`s.loclXYZ`), or a form of a glyph the font lacks. The name is
//! allowed all the same: the person may use the glyph in code of their own.

use std::collections::{BTreeSet, HashSet};

use glyphcraft_model::Features;

use super::suffix::suffix_features;
use super::{AutoContext, POSITIONAL_SUFFIXES, generators, rank};
use crate::FeatureError;
use crate::glyph_refs::{Kind, text, tokenize};
use crate::source_map::EntryKind;

/// Most glyph names looked at in one call.
pub const MAX_CHECKED: usize = 65_535;

/// Endings the generators read in other ways than as the name of a feature.
const OTHERS: [&str; 14] = ["lf", "tf", "osf", "tosf", "liga", "dlig", "hlig", "rlig", "ornm", "below", "straight", "zero", "slash", "slashed"];
/// Forms for a place in another glyph, which stand in components.
const PLACES: [&str; 6] = ["left", "right", "top", "bottom", "middle", "around"];
/// What people write for an ending, and the ending.
const MEANT: [(&str, &str); 16] = [
    ("smallcap", "sc"),
    ("smallcaps", "sc"),
    ("small", "sc"),
    ("caps", "case"),
    ("cap", "case"),
    ("onum", "osf"),
    ("lnum", "lf"),
    ("tnum", "tf"),
    ("swash", "swsh"),
    ("superior", "sups"),
    ("sup", "sups"),
    ("inferior", "subs"),
    ("sub", "subs"),
    ("numerator", "numr"),
    ("denominator", "dnom"),
    ("titling", "titl"),
];

/// What is wrong with a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No feature uses the ending.
    Unused,
    /// The endings stand in another order than the features apply in.
    Order,
    /// The code after `.locl` is no language's.
    Language,
    /// The font lacks the glyph this is a form of.
    Base,
}

impl Fault {
    pub fn name(self) -> &'static str {
        match self {
            Fault::Unused => "unused",
            Fault::Order => "order",
            Fault::Language => "language",
            Fault::Base => "base",
        }
    }
}

/// A name with a fault, as a sentence for the person, and the name they likely mean.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Advice {
    pub glyph: String,
    pub fault: Fault,
    pub message: String,
    pub likely: Option<String>,
}

/// The faults of `names`, glyphs of `cx`; `is_language` knows the codes of languages, and `drawn_with` whether a glyph is a
/// component of another one.
pub fn advice(
    cx: &AutoContext,
    names: &[&str],
    is_language: impl Fn(&str) -> bool,
    drawn_with: impl Fn(&str) -> bool,
) -> Result<Vec<Advice>, FeatureError> {
    let own = in_own_code(cx.existing());
    let mut out = Vec::new();
    let mut unknown = Vec::new();
    for name in names.iter().take(MAX_CHECKED) {
        match fault_of(cx, name, &is_language) {
            Found::Nothing => {}
            // A name that is in the person's code is used, whatever its endings say.
            Found::Fault(advice) if advice.fault != Fault::Language && own.contains(*name) => {}
            Found::Fault(advice) => out.push(advice),
            Found::Unknown(ending) => unknown.push((*name, ending)),
        }
    }
    unknown.retain(|(name, _)| !own.contains(*name) && !drawn_with(name));
    if unknown.is_empty() {
        return Ok(out);
    }
    // The generators read some endings in rules of their own.
    let used = in_generated_code(cx)?;
    for (name, ending) in unknown.into_iter().filter(|(name, _)| !used.contains(*name)) {
        let likely = likely(ending).and_then(|meant| Some(format!("{}.{meant}", name.strip_suffix(ending)?.strip_suffix('.')?)));
        let hint = likely.as_ref().map(|l| format!(" Did you mean {l}?")).unwrap_or_default();
        out.push(Advice { glyph: name.to_string(), fault: Fault::Unused, message: format!("No feature uses the ending .{ending}.{hint}"), likely });
    }
    Ok(out)
}

/// Of the faults of [`advice`], those told by the name and the order of the features alone: a code of no language, and
/// endings in the wrong order.
pub fn misnamed(cx: &AutoContext, names: &[&str], is_language: impl Fn(&str) -> bool) -> Vec<Advice> {
    let own = in_own_code(cx.existing());
    let found = names.iter().take(MAX_CHECKED).filter_map(|name| match fault_of(cx, name, &is_language) {
        Found::Fault(advice) => Some(advice),
        Found::Nothing | Found::Unknown(_) => None,
    });
    found.filter(|a| a.fault == Fault::Language || (a.fault == Fault::Order && !own.contains(&a.glyph))).collect()
}

enum Found<'n> {
    Nothing,
    Fault(Advice),
    /// The last ending is none this module knows.
    Unknown(&'n str),
}

fn fault_of<'n>(cx: &AutoContext, name: &'n str, is_language: &impl Fn(&str) -> bool) -> Found<'n> {
    let Some((head, rest)) = name.split_once('.') else { return Found::Nothing };
    if head.is_empty() || head.starts_with('_') || rest.split('.').any(str::is_empty) {
        return Found::Nothing;
    }
    let endings: Vec<&'n str> = rest.split('.').collect();
    let fault = |fault, message, likely| Found::Fault(Advice { glyph: name.to_string(), fault, message, likely });
    for ending in &endings {
        let Some(code) = ending.strip_prefix("locl").filter(|c| !c.is_empty()) else { continue };
        if !is_language(code) || !super::locl::is_locl(ending) {
            let upper = code.to_ascii_uppercase();
            let likely = is_language(&upper).then(|| name.replacen(&format!(".{ending}"), &format!(".locl{upper}"), 1)).filter(|l| l != name);
            let hint = likely.as_ref().map(|l| format!(" Did you mean {l}?")).unwrap_or_default();
            return fault(Fault::Language, format!("No language has the code {code}.{hint}"), likely);
        }
    }
    // The endings that name features, in the order in which these apply: the font's when it has them all, else Update's.
    let named: Vec<(&str, &str)> = endings.iter().filter_map(|e| Some((feature_of(name, e)?, *e))).collect();
    let features = &cx.existing().features;
    let at = |feature: &str| features.iter().position(|e| e.name == feature && !e.disabled);
    let has_all = named.iter().all(|(feature, _)| at(feature).is_some());
    let place = |feature: &str| if has_all { at(feature).unwrap_or(usize::MAX) } else { rank(EntryKind::Feature, feature) };
    let mut ordered = named.clone();
    ordered.sort_by_key(|(feature, _)| place(feature));
    if ordered != named {
        let mut ordered = ordered.into_iter().map(|(_, ending)| ending);
        let sorted: Vec<&str> = endings.iter().map(|e| if feature_of(name, e).is_some() { ordered.next().unwrap_or(e) } else { e }).collect();
        let likely = format!("{head}.{}", sorted.join("."));
        let message = format!("No feature reaches {name}. The endings go in the order of the features, as in {likely}.");
        return fault(Fault::Order, message, Some(likely));
    }
    let Some(last) = endings.last().copied() else { return Found::Nothing };
    if last.starts_with("locl") || last.bytes().all(|b| b.is_ascii_digit()) || PLACES.contains(&last) {
        return Found::Nothing;
    }
    let single = feature_of(name, last).is_some();
    if !single && !OTHERS.contains(&last) {
        return Found::Unknown(last);
    }
    let base = name.strip_suffix(last).and_then(|b| b.strip_suffix('.')).unwrap_or(head);
    // A ligature is made from its letters.
    if single && !base.contains('_') && !cx.has(base) {
        let message = format!("No feature uses {name}: the font has no {base}, or does not export it.");
        return fault(Fault::Base, message, None);
    }
    Found::Nothing
}

/// The feature that takes `glyph` by the ending `ending` of its name.
fn feature_of(glyph: &str, ending: &str) -> Option<&'static str> {
    // A half form, not a half width.
    if ending == "half" && super::indic::parse(glyph).is_some() {
        return Some("half");
    }
    suffix_features().find_map(|(feature, endings)| endings.contains(&ending).then_some(feature))
}

/// Every glyph with an ending that `code` names.
fn read(code: &str, out: &mut HashSet<String>) {
    let words = tokenize(code).into_iter().filter(|t| t.kind == Kind::Word);
    out.extend(words.map(|t| text(code, &t).trim_start_matches('\\').to_string()).filter(|w| w.contains('.')));
}

/// Those the person's own code names.
fn in_own_code(entries: &Features) -> HashSet<String> {
    let mut out = HashSet::new();
    for entry in entries.prefixes.iter().chain(&entries.classes).chain(&entries.features).filter(|e| !e.automatic && !e.disabled) {
        read(&entry.code, &mut out);
    }
    out
}

/// Those a generated rule names. Capital Spacing takes every capital, whatever its ending, so it says nothing about one.
fn in_generated_code(cx: &AutoContext) -> Result<HashSet<String>, FeatureError> {
    let mut out = HashSet::new();
    for generator in generators().iter().filter(|g| g.kind() == EntryKind::Feature) {
        for entry in generator.generate(cx)?.into_iter().filter(|entry| entry.name != "cpsp") {
            read(&entry.code, &mut out);
        }
    }
    Ok(out)
}

/// The ending that `ending` is likely meant to be.
fn likely(ending: &str) -> Option<String> {
    let lower = ending.to_ascii_lowercase();
    if let Some((_, meant)) = MEANT.iter().find(|(written, _)| *written == lower) {
        return Some((*meant).to_string());
    }
    let known: BTreeSet<&str> = suffix_features().flat_map(|(_, endings)| endings.iter().copied()).chain(OTHERS).chain(POSITIONAL_SUFFIXES).collect();
    if known.contains(lower.as_str()) {
        return Some(lower);
    }
    // `ss1` for ss01, `cv7` for cv07.
    let letters = lower.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = lower.get(letters.len()..).unwrap_or_default();
    if matches!(letters, "ss" | "cv") {
        let number: usize = digits.parse().ok()?;
        let numbered = format!("{letters}{number:02}");
        return known.contains(numbered.as_str()).then_some(numbered);
    }
    if !digits.is_empty() && known.contains(letters) {
        return Some(letters.to_string());
    }
    // One letter wrong, too many or too few, in an ending long enough for that to say something.
    (lower.len() >= 4)
        .then(|| known.iter().find(|k| k.len() >= 4 && !k.ends_with(|c: char| c.is_ascii_digit()) && near(&lower, k)))?
        .map(|k| (*k).to_string())
}

/// Whether one letter changed, added or left out, or two neighbors swapped, makes `b` of `a`.
fn near(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    let shorter = a.len().min(b.len());
    let middle = |s: &[u8]| s.len().saturating_sub(end.min(shorter.saturating_sub(start))).saturating_sub(start);
    match (middle(a), middle(b)) {
        (x, y) if x.max(y) <= 1 => true,
        (2, 2) => a.get(start) == b.get(start.saturating_add(1)) && a.get(start.saturating_add(1)) == b.get(start),
        _ => false,
    }
}
