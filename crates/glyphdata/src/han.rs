//! The character sets for China, Hong Kong, Japan and Taiwan: the Han characters of each, as the Unihan database lists them
//! (`data/han-sets.txt`, made by `cargo run -p glyphcraft-han-data -- han-sets`), with the punctuation, the full-width forms and the phonetic letters
//! texts there are written with. They stand among the sets of Han, under the ids `han-china` and so on.

use crate::code_point_name;
use crate::sets::{GlyphSet, SetGlyph, Sets};

const HAN: &str = include_str!("../data/han-sets.txt");

/// Most characters one of these sets takes.
const MAX_CHARACTERS: u32 = 65_535;

/// Ideographic punctuation and brackets, and the full-width forms of ASCII.
const SHARED: &[(u32, u32)] = &[(0x3000, 0x3002), (0x3008, 0x3011), (0x3014, 0x3015), (0xFF01, 0xFF5E)];
/// Hiragana, Katakana and the marks of their words.
const KANA: &[(u32, u32)] = &[(0x3005, 0x3005), (0x3041, 0x3096), (0x3099, 0x309E), (0x30A1, 0x30FE)];
/// Bopomofo and its tone marks.
const BOPOMOFO: &[(u32, u32)] = &[(0x02C7, 0x02C7), (0x02C9, 0x02CB), (0x02D9, 0x02D9), (0x3105, 0x312F)];

/// The id in the data, the name, and what stands before the Han characters besides [`SHARED`].
const REGIONS: &[(&str, &str, &[(u32, u32)])] =
    &[("china", "China", &[]), ("hong-kong", "Hong Kong", &[]), ("japan", "Japan", KANA), ("taiwan", "Taiwan", BOPOMOFO)];

/// The ranges listed after `@id`, up to the next set. What does not read is left out.
fn listed(id: &str) -> Vec<(u32, u32)> {
    let mut lines = HAN.lines().skip_while(|line| line.strip_prefix('@') != Some(id)).skip(1);
    let mut out = Vec::new();
    for line in lines.by_ref().take_while(|line| !line.starts_with('@')) {
        for range in line.split_whitespace() {
            let (first, last) = range.split_once('-').unwrap_or((range, range));
            if let (Ok(first), Ok(last)) = (u32::from_str_radix(first, 16), u32::from_str_radix(last, 16)) {
                out.push((first, last));
            }
        }
    }
    out
}

/// Puts the characters that are in most of the sets first; those in equally many stay in their order.
pub(crate) fn common_first(codes: &mut [u32]) {
    let sets: Vec<Vec<(u32, u32)>> = REGIONS.iter().map(|(id, ..)| listed(id)).collect();
    let within = |set: &Vec<(u32, u32)>, code: u32| {
        // The ranges are in rising order.
        let after = set.partition_point(|(first, _)| *first <= code);
        after.checked_sub(1).and_then(|at| set.get(at)).is_some_and(|(_, last)| code <= *last)
    };
    codes.sort_by_cached_key(|code| std::cmp::Reverse(sets.iter().filter(|set| within(set, *code)).count()));
}

/// The 38 strokes of Unicode in the order to draw them: 橫 豎 撇 點 捺 提, then 豎鉤 橫折鉤 斜鉤 豎彎鉤 橫撇 橫折, then
/// the others from common to rare, and the circle last.
const STROKES: [u32; 38] = [
    0x31D0, 0x31D1, 0x31D2, 0x31D4, 0x31CF, 0x31C0, 0x31DA, 0x31C6, 0x31C2, 0x31DF, 0x31C7, 0x31D5, 0x31D6, 0x31D7, 0x31DC, 0x31DB, 0x31D9, 0x31C1,
    0x31D3, 0x31C4, 0x31E2, 0x31C8, 0x31CC, 0x31CA, 0x31DE, 0x31C9, 0x31E0, 0x31E1, 0x31CB, 0x31CD, 0x31C5, 0x31CE, 0x31DD, 0x31C3, 0x31D8, 0x31E4,
    0x31E5, 0x31E3,
];

/// The set of the strokes and that of the components, in the order to draw them. They stand before the sets of the regions.
pub const STROKES_SET: &str = "han-strokes";
pub const COMPONENTS_SET: &str = "han-components";

fn add_parts(sets: &mut Sets) {
    let strokes = STROKES.into_iter().map(|code| SetGlyph { name: code_point_name(code), code_point: Some(code) }).collect();
    let used = crate::han_parts::parts();
    let glyph = |part: &crate::han_parts::Component| SetGlyph { name: part.name(), code_point: part.code_point() };
    let components: Vec<SetGlyph> = used.components.iter().take(used.used).map(glyph).collect();
    for (id, name, glyphs) in [(STROKES_SET, "Strokes", strokes), (COMPONENTS_SET, "Components", components)] {
        if sets.glyph_set(id).is_none() && !glyphs.is_empty() {
            sets.glyph_sets.push(GlyphSet { id: id.to_string(), name: name.to_string(), script: "han".to_string(), default: false, glyphs });
        }
    }
}

/// Adds the sets. One whose id another set has, or that has no characters, is left out.
pub(crate) fn add(sets: &mut Sets) {
    add_parts(sets);
    for (region, name, own) in REGIONS {
        let id = format!("han-{region}");
        let han = listed(region);
        if sets.glyph_set(&id).is_some() || han.is_empty() {
            continue;
        }
        let ranges = SHARED.iter().chain(*own).chain(&han);
        let codes = ranges.flat_map(|&(first, last)| first..=last.min(first.saturating_add(MAX_CHARACTERS)));
        let glyph = |code: u32| SetGlyph { name: code_point_name(code), code_point: Some(code) };
        let glyphs = codes.take(MAX_CHARACTERS as usize).map(glyph).collect();
        sets.glyph_sets.push(GlyphSet { id, name: (*name).to_string(), script: "han".to_string(), default: false, glyphs });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::collections::HashSet;

    use crate::GlyphData;
    use crate::sets::builtin;

    /// The sizes of the lists as published: 8,105 (China's table of 2013), 5,402 (Taiwan: Big5, first
    /// level, and 彞).
    #[test]
    fn the_sets_of_the_regions_hold_the_published_lists() {
        let (sets, data) = (builtin().unwrap(), GlyphData::new().unwrap());
        for (id, at_least) in [("han-china", 8105), ("han-hong-kong", 4800), ("han-japan", 6355), ("han-taiwan", 5402)] {
            let codes: Vec<u32> = sets.glyph_set(id).unwrap().glyphs.iter().filter_map(|g| g.code_point).collect();
            assert!(codes.len() >= at_least, "{id}: {}", codes.len());
            assert_eq!(codes.iter().collect::<HashSet<_>>().len(), codes.len(), "{id}: a character stands twice");
            assert!(codes.iter().all(|c| data.is_assigned(*c)), "{id}");
        }
        let taiwan: u32 = super::listed("taiwan").iter().map(|(first, last)| last - first + 1).sum();
        assert_eq!(taiwan, 5402);
    }
}
