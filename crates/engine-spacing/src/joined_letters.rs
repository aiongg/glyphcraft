//! Letters that join: the forms a letter takes in a word, by Unicode's `Joining_Type`, and what the dotted Arabic letters are
//! made of ([`parts`]).

pub use glyphcraft_components::dotted::parts;
pub use glyphcraft_engine_base::joined_letters::*;

use glyphcraft_model::Glyph;
use glyphcraft_model::glyphdata::GlyphData;

/// Whether the glyph called `name` is, as the form its suffix names, joined to the letter before it and to the one after it;
/// `None` for any other name.
pub fn joined_form(name: &str) -> Option<(bool, bool)> {
    name.split('.').skip(1).find_map(|part| match part {
        "init" => Some((false, true)),
        "medi" => Some((true, true)),
        "fina" => Some((true, false)),
        "isol" => Some((false, false)),
        _ => None,
    })
}

/// Whether `glyph` is joined to another letter on its left and on its right. Only letters read from right to left join there:
/// a form is known by its name or, in a font that gives the forms codes of their own, by that code. `to_left` says that the
/// glyph is read from right to left.
pub(crate) fn joined_sides(glyph: &Glyph, to_left: bool, data: &GlyphData) -> (bool, bool) {
    let by_name = joined_form(&glyph.name).filter(|_| to_left);
    let by_code = || glyph.unicodes.iter().find_map(|code| joined_form(&data.by_legacy_code_point(*code)?.name));
    let (before, after) = by_name.or_else(by_code).unwrap_or_default();
    (after, before)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_has_the_forms_its_joining_type_asks_for_in_every_script() {
        let all: &[&str] = &["init", "medi", "fina"];
        for (sign, asked) in [
            ('\u{067E}', all),                               // peh
            ('\u{0631}', &["fina"]),                         // reh
            ('\u{0621}', &[]),                               // hamza
            ('\u{064E}', &[]),                               // fatha
            ('\u{0640}', &[]),                               // kashida
            ('\u{0712}', all),                               // Syriac beth
            ('\u{0710}', &["med2", "fina", "fin2", "fin3"]), // Syriac alaph
            ('\u{07CA}', all),                               // N'Ko a
            ('\u{1820}', all),                               // Mongolian a
            ('\u{0841}', all),                               // Mandaic ab
            ('\u{A840}', all),                               // Phags-pa ka
            ('\u{A872}', &["init"]),                         // Phags-pa superfixed ra
            ('\u{1E922}', all),                              // Adlam small alif
            ('a', &[]),
            ('\u{05D0}', &[]),
        ] {
            assert_eq!(forms(u32::from(sign)), asked, "U+{:04X}", u32::from(sign));
        }
    }

    #[test]
    fn a_dotted_letter_is_its_shape_and_its_dots_in_each_form() {
        let first = |code: u32, form: Option<&str>| {
            let parts = parts(code, form)?;
            Some(parts.iter().filter_map(|names| names.first().cloned()).collect::<Vec<String>>().join(" "))
        };
        for (code, form, made) in [
            (0x067E, None, Some("behDotless-ar threedotsdownbelow-ar")),
            (0x067E, Some("medi"), Some("behDotless-ar.medi threedotsdownbelow-ar")),
            (0x0646, Some("fina"), Some("noonghunna-ar.fina dotabove-ar")),
            (0x0646, Some("init"), Some("behDotless-ar.init dotabove-ar")),
            (0x06CC, None, Some("alefMaksura-ar")),
            (0x06CC, Some("init"), Some("behDotless-ar.init twodotshorizontalbelow-ar")),
            (0x0698, Some("fina"), Some("reh-ar.fina threedotsupabove-ar")),
            (0x0698, Some("init"), None),
            (0x066E, None, None),
            (0x0061, None, None),
        ] {
            assert_eq!(first(code, form).as_deref(), made, "U+{code:04X} {form:?}");
        }
    }
}
