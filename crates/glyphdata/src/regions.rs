//! Glyph sets for the languages of a region, made from the language data: the glyphs of a basic set, and what the
//! languages need beyond it. They stand among the sets of their script after the one it begins with.

use std::collections::{BTreeSet, HashMap};

use crate::sets::{GlyphSet, SetGlyph, Sets};

/// A set for the languages of a region.
struct Region {
    id: &'static str,
    name: &'static str,
    script: &'static str,
    /// The id of the set it begins with.
    base: &'static str,
    /// The ids of its languages.
    languages: &'static [&'static str],
}

const REGIONS: &[Region] = &[Region {
    id: "latin-western-europe",
    name: "Western Europe",
    script: "latin",
    base: "latin-kernel",
    languages: &[
        "ast", "br", "ca", "co", "cy", "da", "de", "en", "es", "eu", "fi", "fo", "fr", "fur", "fy", "ga", "gd", "gl", "gsw", "gv", "is", "it", "kw",
        "lb", "nl", "no", "oc", "pt", "rm", "sc", "sv", "wa",
    ],
}];

/// The ids of the languages the set `id` is made for; `None` for a set that is not made for a region.
pub fn languages_of(id: &str) -> Option<&'static [&'static str]> {
    REGIONS.iter().find(|r| r.id == id).map(|r| r.languages)
}

/// Adds the sets of the regions. One whose basic set is not there, or whose id another set has, is left out.
pub(crate) fn add(sets: &mut Sets) {
    for region in REGIONS {
        if sets.glyph_set(region.id).is_some() {
            continue;
        }
        let Some(mut glyphs) = sets.glyph_set(region.base).map(|base| base.glyphs.clone()) else { continue };
        let there: BTreeSet<u32> = glyphs.iter().filter_map(|g| g.code_point).collect();
        let mut codes: BTreeSet<u32> = BTreeSet::new();
        for language in sets.languages.iter().filter(|l| l.script == region.script && region.languages.contains(&l.id.as_str())) {
            codes.extend([&language.characters, &language.marks, &language.figures, &language.punctuation].into_iter().flatten());
        }
        codes.retain(|c| !there.contains(c) && char::from_u32(*c).is_some_and(|c| !c.is_whitespace() && !c.is_control()));
        let named: HashMap<u32, &str> =
            sets.glyph_sets.iter().flat_map(|s| &s.glyphs).filter_map(|g| Some((g.code_point?, g.name.as_str()))).collect();
        let glyph = |code: u32| SetGlyph { name: named.get(&code).map_or_else(|| uni(code), |n| (*n).to_string()), code_point: Some(code) };
        glyphs.extend(codes.into_iter().map(glyph));
        let set = GlyphSet { id: region.id.to_string(), name: region.name.to_string(), script: region.script.to_string(), default: false, glyphs };
        let first = sets.glyph_sets.iter().position(|s| s.script == region.script && s.default);
        let at = first.map_or(sets.glyph_sets.len(), |at| at + 1);
        sets.glyph_sets.insert(at, set);
    }
}

fn uni(code: u32) -> String {
    if code > 0xFFFF { format!("u{code:X}") } else { format!("uni{code:04X}") }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::sets::builtin;

    #[test]
    fn a_region_has_every_letter_of_its_languages_once() {
        let sets = builtin().unwrap();
        for region in REGIONS {
            let set = sets.glyph_set(region.id).unwrap();
            let codes: Vec<u32> = set.glyphs.iter().filter_map(|g| g.code_point).collect();
            let each: BTreeSet<u32> = codes.iter().copied().collect();
            assert_eq!(each.len(), codes.len(), "{}: a letter stands twice", region.id);
            for id in region.languages {
                let language = sets.languages.iter().find(|l| l.id == *id && l.script == region.script);
                let has = language.is_some_and(|l| l.characters.iter().all(|c| each.contains(c)));
                assert!(has, "{}: there is no language {id}, or a letter of it is missing", region.id);
            }
        }
    }
}
