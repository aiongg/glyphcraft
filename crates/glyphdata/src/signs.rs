//! Glyph sets one names by their characters. Signs that every script uses, such as figures, punctuation and arrows, stand
//! after the sets of the scripts, under a script id of their own that no letter has ([`SIGNS`]). The capitals and the small
//! letters A to Z stand behind the other Latin sets.

use crate::code_point_name;
use crate::sets::{GlyphSet, SetGlyph, Sets};

/// The script id these sets are listed under.
pub const SIGNS: &str = "signs";

/// A set of signs.
struct Signs {
    id: &'static str,
    script: &'static str,
    name: &'static str,
    /// Other words people look for it by, in lowercase.
    also: &'static [&'static str],
    /// Its characters. A currency sign that belongs to one script comes with the languages of that script.
    signs: &'static str,
}

const ALL: &[Signs] = &[
    Signs {
        id: "latin-capitals",
        script: "latin",
        name: "Capitals",
        also: &["capital letters", "uppercase", "upper case", "caps", "majuscules", "alphabet"],
        signs: "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    },
    Signs {
        id: "latin-small-letters",
        script: "latin",
        name: "Small letters",
        also: &["lowercase", "lower case", "minuscules", "alphabet"],
        signs: "abcdefghijklmnopqrstuvwxyz",
    },
    Signs { id: "signs-figures", script: SIGNS, name: "Figures", also: &["numbers", "numerals", "digits"], signs: "0123456789" },
    Signs {
        id: "signs-fractions",
        script: SIGNS,
        name: "Fractions and small figures",
        also: &["raised", "lowered", "superscript", "subscript", "superiors", "inferiors", "exponents", "small numbers"],
        signs: "\u{2044}½⅓⅔¼¾⅛⅜⅝⅞⁰¹²³⁴⁵⁶⁷⁸⁹₀₁₂₃₄₅₆₇₈₉",
    },
    Signs {
        id: "signs-punctuation",
        script: SIGNS,
        name: "Punctuation",
        also: &["quotes", "quotation marks", "brackets", "parentheses", "dashes", "hyphen", "commas", "full stop", "period", "bullet"],
        signs: ".,:;…!¡?¿·•'\"‘’‚“”„‹›«»-–—_()[]{}/\\|@&*#§¶†‡",
    },
    Signs {
        id: "signs-currency",
        script: SIGNS,
        name: "Currency",
        also: &["currencies", "money", "dollar", "euro", "pound", "yen"],
        signs: "$¢£¥€ƒ฿₡₦₩₪₫₭₮₱₲₴₵₸₹₺₼₽₾₿¤",
    },
    Signs { id: "signs-arrows", script: SIGNS, name: "Arrows", also: &["arrow"], signs: "←↑→↓↔↕↖↗↘↙↩↪" },
    Signs {
        id: "signs-mathematics",
        script: SIGNS,
        name: "Mathematics",
        also: &["maths", "math symbols", "operators", "plus", "minus", "equals", "percent"],
        signs: "+−±×÷=≠<>≤≥≈~¬^∞∫∑∏√∂∆πµ%‰°",
    },
];

/// Other words the set `id` is looked for by, in lowercase; none for a set that is not one of these.
pub fn also_called(id: &str) -> &'static [&'static str] {
    ALL.iter().find(|s| s.id == id).map_or(&[], |s| s.also)
}

/// Adds these sets, each behind the last one of its script. One whose id another set has is left out.
pub(crate) fn add(sets: &mut Sets) {
    for set in ALL {
        if sets.glyph_set(set.id).is_some() {
            continue;
        }
        let glyph = |c: char| SetGlyph { name: code_point_name(u32::from(c)), code_point: Some(u32::from(c)) };
        let glyphs = set.signs.chars().map(glyph).collect();
        let made = GlyphSet { id: set.id.to_string(), name: set.name.to_string(), script: set.script.to_string(), default: false, glyphs };
        let last = sets.glyph_sets.iter().rposition(|s| s.script == set.script);
        sets.glyph_sets.insert(last.map_or(sets.glyph_sets.len(), |at| at + 1), made);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::collections::HashSet;

    use super::*;
    use crate::GlyphData;

    #[test]
    fn a_set_of_signs_has_each_sign_once_and_the_glyph_data_knows_all_of_them() {
        let data = GlyphData::new().unwrap();
        for set in ALL {
            let mut seen = HashSet::new();
            for c in set.signs.chars() {
                assert!(seen.insert(c), "{}: {c} stands twice", set.id);
                assert!(data.is_assigned(u32::from(c)), "{}: {c}", set.id);
            }
        }
    }
}
