//! Glyph sets of signs that every script uses: figures, punctuation, currencies, arrows, mathematics. They stand after the
//! sets of the scripts, under a script id of their own that no letter has ([`SIGNS`]).

use crate::code_point_name;
use crate::sets::{GlyphSet, SetGlyph, Sets};

/// The script id these sets are listed under.
pub const SIGNS: &str = "signs";

/// A set of signs.
struct Signs {
    id: &'static str,
    name: &'static str,
    /// Other words people look for it by, in lowercase.
    also: &'static [&'static str],
    /// Its characters. A currency sign that belongs to one script comes with the languages of that script.
    signs: &'static str,
}

const ALL: &[Signs] = &[
    Signs { id: "signs-figures", name: "Figures", also: &["numbers", "numerals", "digits"], signs: "0123456789" },
    Signs {
        id: "signs-fractions",
        name: "Fractions and small figures",
        also: &["raised", "lowered", "superscript", "subscript", "superiors", "inferiors", "exponents", "small numbers"],
        signs: "\u{2044}½⅓⅔¼¾⅛⅜⅝⅞⁰¹²³⁴⁵⁶⁷⁸⁹₀₁₂₃₄₅₆₇₈₉",
    },
    Signs {
        id: "signs-punctuation",
        name: "Punctuation",
        also: &["quotes", "quotation marks", "brackets", "parentheses", "dashes", "hyphen", "commas", "full stop", "period", "bullet"],
        signs: ".,:;…!¡?¿·•'\"‘’‚“”„‹›«»-–—_()[]{}/\\|@&*#§¶†‡",
    },
    Signs {
        id: "signs-currency",
        name: "Currency",
        also: &["currencies", "money", "dollar", "euro", "pound", "yen"],
        signs: "$¢£¥€ƒ฿₡₦₩₪₫₭₮₱₲₴₵₸₹₺₼₽₾₿¤",
    },
    Signs { id: "signs-arrows", name: "Arrows", also: &["arrow"], signs: "←↑→↓↔↕↖↗↘↙↩↪" },
    Signs {
        id: "signs-mathematics",
        name: "Mathematics",
        also: &["maths", "math symbols", "operators", "plus", "minus", "equals", "percent"],
        signs: "+−±×÷=≠<>≤≥≈~¬^∞∫∑∏√∂∆πµ%‰°",
    },
];

/// Other words the set `id` is looked for by, in lowercase; none for a set of letters.
pub fn also_called(id: &str) -> &'static [&'static str] {
    ALL.iter().find(|s| s.id == id).map_or(&[], |s| s.also)
}

/// Adds the sets of signs. One whose id another set has is left out.
pub(crate) fn add(sets: &mut Sets) {
    for set in ALL {
        if sets.glyph_set(set.id).is_some() {
            continue;
        }
        let glyph = |c: char| SetGlyph { name: code_point_name(u32::from(c)), code_point: Some(u32::from(c)) };
        let glyphs = set.signs.chars().map(glyph).collect();
        sets.glyph_sets.push(GlyphSet { id: set.id.to_string(), name: set.name.to_string(), script: SIGNS.to_string(), default: false, glyphs });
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
