//! The letters with a mark that has no place: a combination a language of the font writes, where no anchor says where the
//! mark stands. The languages and their combinations are those of `check.layout.languageShaping`: the built-in language data,
//! every language of which the fonts have nearly all characters, and its letters of several characters. That check shapes a
//! built font; this one reads the anchors the font is built from, in every master. What the anchors leave is then shaped with
//! the finished font, which lists a mark only if nothing in it places that either. A mark's forms, such as `acutecomb.case`,
//! count for it: the features put them in its place.

use std::collections::{HashMap, HashSet};

use glyphcraft_components::propagate::effective_anchors_with;
use glyphcraft_model::glyphdata::{GeneralCategory, GlyphData, sets};
use glyphcraft_model::{Font, Shape};
use serde_json::json;

use super::*;

/// The share of a language's characters the fonts must have for it to count: the default of the check's `minCoverage`.
const MIN_COVERAGE: f64 = 0.9;
/// Marks that overlay their letter lie where they are drawn (combining class 1); this class stands below.
const OVERLAY: u8 = 1;
const BELOW: u8 = 220;

/// A letter and mark whose anchors give no place. The finished font can still have one for them, from its own code.
pub(super) struct Unanchored {
    /// `{glyph, mark, anchor, on}`: `anchor` is missing `on` the letter or the mark.
    pub entry: Value,
    /// What writes the two, the mark last, and the master that lacks the anchor.
    pub text: String,
    pub master: String,
}

/// The letters and marks the anchors give no place, once each.
pub(super) fn missing(font: &Font, data: &GlyphData, exported: &HashSet<String>) -> Vec<Unanchored> {
    let Ok(sets) = sets::builtin() else { return Vec::new() };
    let mut cmap: HashMap<u32, &str> = HashMap::new();
    for glyph in font.glyphs.iter().filter(|glyph| exported.contains(glyph.name.as_str())) {
        for &code in &glyph.unicodes {
            cmap.entry(code).or_insert(glyph.name.as_str());
        }
    }
    // By glyph and master; `None` where the glyph has no layer for the master.
    let mut anchors: HashMap<(&str, &str), Option<HashSet<String>>> = HashMap::new();
    let mut anchors_of = |name: &str, master: &str| -> Option<HashSet<String>> {
        let glyph = font.glyph(name)?;
        let layer = glyph.layer(master)?;
        let key = (glyph.name.as_str(), layer.master.as_str());
        let own = || {
            let own = effective_anchors_with(font, Some(data), glyph.name.as_str(), &layer.id).ok()?;
            Some(own.into_iter().map(|anchor| anchor.name).collect())
        };
        anchors.entry(key).or_insert_with(own).clone()
    };
    let drawn = |name: &str, master: &str| {
        font.glyph(name)
            .and_then(|glyph| glyph.layer(master))
            .is_some_and(|layer| layer.shapes.iter().any(|shape| matches!(shape, Shape::Path(_) | Shape::Component(_))))
    };
    // The forms of each glyph by its name before the first `.`.
    let mut forms: HashMap<&str, Vec<&str>> = HashMap::new();
    for glyph in font.glyphs.iter() {
        if let Some((plain, _)) = glyph.name.split_once('.').filter(|_| exported.contains(glyph.name.as_str())) {
            forms.entry(plain).or_default().push(glyph.name.as_str());
        }
    }
    let is_mark = |c: char| matches!(data.general_category(u32::from(c)), GeneralCategory::Mn | GeneralCategory::Mc | GeneralCategory::Me);
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut out = Vec::new();
    let mut done: HashSet<&str> = HashSet::new();
    for language in &sets.languages {
        let total = language.characters.len();
        let mapped = language.characters.iter().filter(|code| cmap.contains_key(code)).count();
        if total == 0 || (mapped as f64) < MIN_COVERAGE * total as f64 {
            continue;
        }
        for sequence in language.sequences.iter().filter(|sequence| done.insert(sequence.as_str())) {
            let mut letter: Option<char> = None;
            // The anchors the marks before this one bring, for a mark on a mark.
            let mut brought: HashSet<String> = HashSet::new();
            for (from, c) in sequence.char_indices() {
                if !is_mark(c) {
                    letter = Some(c);
                    brought.clear();
                    continue;
                }
                let class = data.canonical_combining_class(u32::from(c));
                if data.general_category(u32::from(c)) != GeneralCategory::Mn || class == OVERLAY {
                    continue;
                }
                let (Some(letter), Some(&mark)) = (letter, cmap.get(&u32::from(c))) else { continue };
                // Under a mark from above, i and j give up their dot.
                let dotless = match letter {
                    'i' if class != BELOW => cmap.get(&0x0131),
                    'j' if class != BELOW => cmap.get(&0x0237),
                    _ => None,
                };
                let Some(&base) = dotless.or_else(|| cmap.get(&u32::from(letter))) else { continue };
                // A glyph drawn for the two together needs no anchor.
                if !font.masters.iter().any(|m| drawn(base, &m.id)) || font.glyph(&format!("{base}_{mark}")).is_some() {
                    continue;
                }
                // The first master where neither an anchor of the letter nor one of a mark before places it.
                let mut missed: Option<(String, &str, &str)> = None;
                let mut kept = HashSet::new();
                for master in font.masters.iter().filter(|master| drawn(base, &master.id)) {
                    let (Some(mut of_mark), Some(of_base)) = (anchors_of(mark, &master.id), anchors_of(base, &master.id)) else { continue };
                    let plain = of_mark.iter().filter_map(|name| name.strip_prefix('_')).min().map(str::to_owned);
                    for form in forms.get(mark).into_iter().flatten() {
                        of_mark.extend(anchors_of(form, &master.id).into_iter().flatten());
                    }
                    let mut wanted = of_mark.iter().filter_map(|name| name.strip_prefix('_'));
                    let placed = wanted.any(|name| of_base.contains(name) || brought.contains(name));
                    if !placed && missed.is_none() {
                        let usual = if class == BELOW { "bottom" } else { "top" };
                        missed = Some(match plain {
                            Some(name) => (name, base, master.id.as_str()),
                            None => (format!("_{usual}"), mark, master.id.as_str()),
                        });
                    }
                    kept.extend(of_mark.iter().filter(|name| !name.starts_with('_')).cloned());
                }
                brought.extend(kept);
                let Some((anchor, on, master)) = missed else { continue };
                if !seen.insert((base.to_owned(), mark.to_owned())) {
                    continue;
                }
                let text = sequence.chars().take(sequence.get(..from).map_or(0, |before| before.chars().count()).saturating_add(1)).collect();
                out.push(Unanchored { entry: json!({"glyph": base, "mark": mark, "anchor": anchor, "on": on}), text, master: master.to_owned() });
            }
        }
    }
    out
}
