//! The letters with a mark that has no place: a combination a language of the font writes, where no anchor says where the
//! mark stands. The languages and their combinations are those of `check.layout.languageShaping`: the built-in language data,
//! every language of which the fonts have nearly all characters, and its letters of several characters. That check shapes a
//! built font; this one reads the anchors the font is built from, at the default master.

use std::collections::{HashMap, HashSet};

use glyphcraft_components::propagate::effective_anchors_with;
use glyphcraft_model::glyphdata::{GeneralCategory, GlyphData, sets};
use glyphcraft_model::{Font, Shape};

use super::*;

/// The share of a language's characters the fonts must have for it to count: the default of the check's `minCoverage`.
const MIN_COVERAGE: f64 = 0.9;
/// Most combinations listed.
const MOST: usize = 500;
/// Marks that overlay their letter lie where they are drawn (combining class 1); this class stands below.
const OVERLAY: u8 = 1;
const BELOW: u8 = 220;

/// `{glyph, mark, anchor, on}` of each letter and mark that have no place, once each: `anchor` is missing `on` the letter or
/// the mark.
pub(super) fn missing(font: &Font, data: &GlyphData, exported: &HashSet<String>) -> Vec<Value> {
    let (Ok(sets), Some(master)) = (sets::builtin(), font.default_master()) else { return Vec::new() };
    let mut cmap: HashMap<u32, &str> = HashMap::new();
    for glyph in font.glyphs.iter().filter(|glyph| exported.contains(glyph.name.as_str())) {
        for &code in &glyph.unicodes {
            cmap.entry(code).or_insert(glyph.name.as_str());
        }
    }
    let mut anchors: HashMap<&str, HashSet<String>> = HashMap::new();
    let mut anchors_of = |name: &str| -> Option<HashSet<String>> {
        let glyph = font.glyph(name)?;
        let layer = glyph.layer(&master.id)?;
        let name = glyph.name.as_str();
        if let Some(found) = anchors.get(name) {
            return Some(found.clone());
        }
        let own = effective_anchors_with(font, Some(data), name, &layer.id).ok()?;
        let found: HashSet<String> = own.into_iter().map(|anchor| anchor.name).collect();
        anchors.insert(name, found.clone());
        Some(found)
    };
    let drawn = |name: &str| {
        font.glyph(name)
            .and_then(|glyph| glyph.layer(&master.id))
            .is_some_and(|layer| layer.shapes.iter().any(|shape| !matches!(shape, Shape::Guide(_))))
    };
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
            for c in sequence.chars() {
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
                if !drawn(base) || font.glyph(&format!("{base}_{mark}")).is_some() {
                    continue;
                }
                let Some(of_mark) = anchors_of(mark) else { continue };
                let Some(of_base) = anchors_of(base) else { continue };
                let wanted: Vec<&str> = of_mark.iter().filter_map(|name| name.strip_prefix('_')).collect();
                let placed = wanted.iter().any(|name| of_base.contains(*name) || brought.contains(*name));
                brought.extend(of_mark.iter().filter(|name| !name.starts_with('_')).cloned());
                if placed || !seen.insert((base.to_owned(), mark.to_owned())) {
                    continue;
                }
                let usual = if class == BELOW { "bottom" } else { "top" };
                let (anchor, on) = match wanted.iter().copied().min() {
                    Some(name) => (name.to_owned(), base),
                    None => (format!("_{usual}"), mark),
                };
                out.push(json!({"glyph": base, "mark": mark, "anchor": anchor, "on": on}));
                if out.len() >= MOST {
                    return out;
                }
            }
        }
    }
    out
}
