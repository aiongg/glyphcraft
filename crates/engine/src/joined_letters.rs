//! Letters that join: the forms a letter takes in a word, and what the dotted Arabic letters are made of. Unicode says
//! which letters join (`Joining_Type`), but it has no decomposition for a letter with dots; the shapes and the dots here are
//! our own list, by the names of the glyph data. A letter Unicode does decompose, such as yeh with
//! hamza, is not on it: `glyphcraft_components::compose` builds it.

pub use glyphcraft_features::auto::{POSITIONAL_SUFFIXES, positional_forms as forms};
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

/// Letters of one shape.
struct Shape {
    /// The letter without its dots where it ends a word or stands alone, and where another letter follows it. The names go
    /// without `-ar`; of several, separated by `|`, the font's first one is taken.
    whole: &'static str,
    start: &'static str,
    /// What the letters have only where another letter follows.
    start_adds: &'static str,
    /// Each letter with its marks, separated by `+`.
    letters: &'static [(char, &'static str)],
}

const fn shape(whole: &'static str, start: &'static str, letters: &'static [(char, &'static str)]) -> Shape {
    Shape { whole, start, start_adds: "", letters }
}

const SHAPES: &[Shape] = &[
    shape(
        "behDotless",
        "behDotless",
        &[
            ('\u{0628}', "dotbelow"),
            ('\u{062A}', "twodotshorizontalabove"),
            ('\u{062B}', "threedotsupabove"),
            ('\u{0679}', "tahabove"),
            ('\u{067A}', "twodotsverticalabove"),
            ('\u{067B}', "twodotsverticalbelow"),
            ('\u{067C}', "twodotshorizontalabove+ringbelow"),
            ('\u{067D}', "threedotsdownabove"),
            ('\u{067E}', "threedotsdownbelow"),
            ('\u{067F}', "fourdotsabove"),
            ('\u{0680}', "fourdotsbelow"),
            ('\u{0750}', "threedotshorizontalbelow"),
            ('\u{0751}', "threedotsupabove+dotbelow"),
            ('\u{0752}', "threedotsupbelow"),
            ('\u{0753}', "twodotshorizontalabove+threedotsupbelow"),
            ('\u{0754}', "dotabove+twodotshorizontalbelow"),
            ('\u{0755}', "vinvertedbelow"),
            ('\u{0756}', "vabove"),
            ('\u{08A0}', "vbelow"),
        ],
    ),
    shape(
        "hah",
        "hah",
        &[
            ('\u{062C}', "dotcenter|dotbelow"),
            ('\u{062E}', "dotabove"),
            ('\u{0681}', "hamzaabove"),
            ('\u{0682}', "twodotsverticalabove"),
            ('\u{0683}', "twodotshorizontalcenter|twodotshorizontalbelow"),
            ('\u{0684}', "twodotsverticalcenter|twodotsverticalbelow"),
            ('\u{0685}', "threedotsupabove"),
            ('\u{0686}', "threedotsdowncenter|threedotsdownbelow"),
            ('\u{0687}', "fourdotscenter|fourdotsbelow"),
            ('\u{06BF}', "threedotsdowncenter|threedotsdownbelow+dotabove"),
            ('\u{0757}', "twodotshorizontalabove"),
            ('\u{0758}', "threedotsupcenter|threedotsupbelow"),
        ],
    ),
    shape(
        "dal",
        "dal",
        &[
            ('\u{0630}', "dotabove"),
            ('\u{0688}', "tahabove"),
            ('\u{0689}', "ringbelow"),
            ('\u{068A}', "dotbelow"),
            ('\u{068B}', "tahabove+dotbelow"),
            ('\u{068C}', "twodotshorizontalabove"),
            ('\u{068D}', "twodotshorizontalbelow"),
            ('\u{068E}', "threedotsupabove"),
            ('\u{068F}', "threedotsdownabove"),
            ('\u{0690}', "fourdotsabove"),
            ('\u{06EE}', "vinvertedabove"),
        ],
    ),
    shape(
        "reh",
        "reh",
        &[
            ('\u{0632}', "dotabove"),
            ('\u{0691}', "tahabove"),
            ('\u{0692}', "vabove"),
            ('\u{0693}', "ringbelow"),
            ('\u{0694}', "dotbelow"),
            ('\u{0695}', "vbelow"),
            ('\u{0696}', "dotabove+dotbelow"),
            ('\u{0697}', "twodotshorizontalabove"),
            ('\u{0698}', "threedotsupabove"),
            ('\u{0699}', "fourdotsabove"),
            ('\u{06EF}', "vinvertedabove"),
            ('\u{076B}', "twodotsverticalabove"),
            ('\u{076C}', "hamzaabove"),
        ],
    ),
    shape(
        "seen",
        "seen",
        &[
            ('\u{0634}', "threedotsupabove"),
            ('\u{069A}', "dotabove+dotbelow"),
            ('\u{069B}', "threedotsdownbelow"),
            ('\u{069C}', "threedotsupabove+threedotsdownbelow"),
            ('\u{06FA}', "threedotsupabove+dotbelow"),
            ('\u{075C}', "fourdotsabove"),
            ('\u{076D}', "twodotsverticalabove"),
        ],
    ),
    shape(
        "sad",
        "sad",
        &[('\u{0636}', "dotabove"), ('\u{069D}', "twodotshorizontalbelow"), ('\u{069E}', "threedotsupabove"), ('\u{06FB}', "dotabove+dotbelow")],
    ),
    shape("tah", "tah", &[('\u{0638}', "dotabove"), ('\u{069F}', "threedotsupabove")]),
    shape(
        "ain",
        "ain",
        &[
            ('\u{063A}', "dotabove"),
            ('\u{06A0}', "threedotsupabove"),
            ('\u{06FC}', "dotabove+dotcenter|dotbelow"),
            ('\u{075D}', "twodotshorizontalabove"),
            ('\u{075E}', "threedotsdownabove"),
            ('\u{075F}', "twodotsverticalabove"),
        ],
    ),
    shape(
        "fehDotless",
        "fehDotless",
        &[
            ('\u{0641}', "dotabove"),
            ('\u{06A2}', "dotbelow"),
            ('\u{06A3}', "dotabove+dotbelow"),
            ('\u{06A4}', "threedotsupabove"),
            ('\u{06A5}', "threedotsdownbelow"),
            ('\u{06A6}', "fourdotsabove"),
            ('\u{0760}', "twodotshorizontalbelow"),
            ('\u{0761}', "threedotsupbelow"),
        ],
    ),
    shape(
        "qafDotless",
        "qafDotless|fehDotless",
        &[('\u{0642}', "twodotshorizontalabove"), ('\u{06A7}', "dotabove"), ('\u{06A8}', "threedotsupabove")],
    ),
    shape("kaf", "kaf", &[('\u{06AC}', "dotabove"), ('\u{06AD}', "threedotsupabove"), ('\u{06AE}', "threedotsdownbelow")]),
    shape(
        "keheh",
        "keheh",
        &[
            ('\u{063B}', "twodotshorizontalabove"),
            ('\u{063C}', "threedotsdownbelow"),
            ('\u{0762}', "dotabove"),
            ('\u{0763}', "threedotsupabove"),
            ('\u{0764}', "threedotsupbelow"),
        ],
    ),
    shape(
        "gaf",
        "gaf",
        &[
            ('\u{06B1}', "twodotshorizontalabove"),
            ('\u{06B2}', "twodotshorizontalbelow"),
            ('\u{06B3}', "twodotsverticalbelow"),
            ('\u{06B4}', "threedotsupabove"),
        ],
    ),
    shape("lam", "lam", &[('\u{06B5}', "vabove"), ('\u{06B6}', "dotabove"), ('\u{06B7}', "threedotsupabove"), ('\u{06B8}', "threedotsdownbelow")]),
    shape("meem", "meem", &[('\u{0765}', "dotabove"), ('\u{0766}', "dotbelow"), ('\u{08A7}', "threedotsupabove")]),
    shape(
        "noonghunna",
        "behDotless",
        &[
            ('\u{0646}', "dotabove"),
            ('\u{06B9}', "dotabove+dotbelow"),
            ('\u{06BB}', "tahabove"),
            ('\u{06BC}', "dotabove+ringbelow"),
            ('\u{06BD}', "threedotsupabove"),
            ('\u{0767}', "dotabove+twodotshorizontalbelow"),
        ],
    ),
    shape("heh|ae", "heh", &[('\u{0629}', "twodotshorizontalabove")]),
    shape("hehgoal", "hehgoal", &[('\u{06C3}', "twodotshorizontalabove")]),
    shape(
        "waw",
        "waw",
        &[
            ('\u{06C6}', "vabove"),
            ('\u{06C9}', "vinvertedabove"),
            ('\u{06CA}', "twodotshorizontalabove"),
            ('\u{06CB}', "threedotsupabove"),
            ('\u{06CF}', "dotabove"),
        ],
    ),
    shape(
        "alefMaksura|yehFarsi",
        "behDotless",
        &[('\u{064A}', "twodotshorizontalbelow"), ('\u{06D0}', "twodotsverticalbelow"), ('\u{06D1}', "threedotsdownbelow")],
    ),
    // The Farsi yeh has its two dots only where another letter follows.
    Shape {
        whole: "alefMaksura",
        start: "behDotless",
        start_adds: "twodotshorizontalbelow",
        letters: &[
            ('\u{063D}', "vinvertedabove"),
            ('\u{063E}', "twodotshorizontalabove"),
            ('\u{063F}', "threedotsupabove"),
            ('\u{06CC}', ""),
            ('\u{06CE}', "vabove"),
        ],
    },
];

/// The parts of the letter `code` in the form `form` (`init`; `None` where it stands alone), the letter without its dots
/// first. Each part has the names it may go by, the best first. `None` for a letter that is not on the list, and for a form
/// it does not have.
pub fn parts(code: u32, form: Option<&str>) -> Option<Vec<Vec<String>>> {
    let sign = char::from_u32(code)?;
    if form.is_some_and(|f| !forms(code).contains(&f)) {
        return None;
    }
    let (shape, marks) = SHAPES.iter().find_map(|s| s.letters.iter().find(|(c, _)| *c == sign).map(|(_, marks)| (s, *marks)))?;
    let start = matches!(form, Some("init" | "medi"));
    let ending = form.map(|f| format!(".{f}")).unwrap_or_default();
    let named = |names: &str, ending: &str| names.split('|').map(|n| format!("{n}-ar{ending}")).collect::<Vec<String>>();
    let adds = if start { shape.start_adds } else { "" };
    let mut out = vec![named(if start { shape.start } else { shape.whole }, &ending)];
    out.extend(adds.split('+').chain(marks.split('+')).filter(|m| !m.is_empty()).map(|m| named(m, "")));
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::HashSet;

    use glyphcraft_model::glyphdata::GlyphData;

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

    #[test]
    fn the_glyph_data_knows_every_name_on_the_list_and_each_letter_stands_there_once() {
        let data = GlyphData::new().unwrap();
        let mut seen = HashSet::new();
        for (sign, _) in SHAPES.iter().flat_map(|s| s.letters) {
            let code = u32::from(*sign);
            assert!(seen.insert(code), "U+{code:04X} stands twice");
            for form in std::iter::once(None).chain(forms(code).iter().copied().map(Some)) {
                for name in parts(code, form).unwrap().into_iter().flatten() {
                    let (base, _) = data.split_suffix(&name);
                    assert!(data.record(base).is_some(), "U+{code:04X}: {name}");
                }
            }
        }
    }
}
