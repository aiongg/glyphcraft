//! What the Arabic letters with dots are made of: a letter without them and the dots, and the same for a hamza, a small tah and
//! other small signs. Unicode has no decomposition for these letters. Which of them share a shape follows Unicode's joining
//! groups, and what they carry follows the names Unicode gives their shapes (`ArabicShaping.txt`); the list is written by hand,
//! by the names of the glyph data. Not on it:
//! - a letter that Unicode does decompose, such as yeh with hamza;
//! - one whose sign is joined to the letter or changes its shape, such as kaf with a ring;
//! - one whose sign no usual glyph draws.

/// Letters of one shape.
struct Shape {
    /// The letter without its dots where it ends a word or stands alone, and where another letter follows it: empty for
    /// letters that join no letter after them. The names go without `-ar`. Of several, separated by `|`, the font's first one is
    /// taken; the first, or the one with a star, is the one a font without any of them lacks.
    whole: &'static str,
    start: &'static str,
    /// What the letters have only where another letter follows.
    start_adds: &'static str,
    /// Each letter with its marks, separated by `+`. One that ends in `center` stands in the bowl of a letter that ends a
    /// word, so it is no part of a form without a bowl.
    letters: &'static [(char, &'static str)],
}

const fn shape(whole: &'static str, start: &'static str, letters: &'static [(char, &'static str)]) -> Shape {
    Shape { whole, start, start_adds: "", letters }
}

/// Letters that join only the letter before them.
const fn ending(whole: &'static str, letters: &'static [(char, &'static str)]) -> Shape {
    shape(whole, "", letters)
}

const SHAPES: &[Shape] = &[
    ending(
        "alef",
        &[
            ('\u{0671}', "wasla"),
            ('\u{0672}', "wavyhamzaabove"),
            ('\u{0673}', "wavyhamzabelow"),
            ('\u{0773}', "twoabove"),
            ('\u{0774}', "threeabove"),
            ('\u{087A}', "dotabove"),
        ],
    ),
    shape("hehDoachashmee", "hehDoachashmee", &[('\u{06FF}', "vinvertedabove")]),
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
            ('\u{08A1}', "dotbelow+hamzaabove"),
            ('\u{08BE}', "threedotsdownbelow+vabove"),
            ('\u{08BF}', "twodotshorizontalabove+vabove"),
            ('\u{08C0}', "tahabove+vabove"),
            ('\u{08B6}', "dotbelow+meemabove"),
            ('\u{08B7}', "threedotsdownbelow+meemabove"),
        ],
    ),
    shape(
        "hah",
        "hah",
        &[
            ('\u{062C}', "dotcenter|dotbelow*"),
            ('\u{062E}', "dotabove"),
            ('\u{0681}', "hamzaabove"),
            ('\u{0682}', "twodotsverticalabove"),
            ('\u{0683}', "twodotshorizontalcenter|twodotshorizontalbelow*"),
            ('\u{0684}', "twodotsverticalcenter|twodotsverticalbelow*"),
            ('\u{0685}', "threedotsupabove"),
            ('\u{0686}', "threedotsdowncenter|threedotsdownbelow*"),
            ('\u{0687}', "fourdotscenter|fourdotsbelow*"),
            ('\u{06BF}', "threedotsdowncenter|threedotsdownbelow*+dotabove"),
            ('\u{0757}', "twodotshorizontalabove"),
            ('\u{0758}', "threedotsupcenter|threedotsupbelow*"),
            ('\u{076E}', "tahcenter|tahbelow*"),
            ('\u{0772}', "tahabove"),
            ('\u{077C}', "fourcenter|fourbelow*"),
            ('\u{088A}', "vinvertedbelow"),
            ('\u{08A2}', "dotcenter|dotbelow*+twodotshorizontalabove"),
            ('\u{08C1}', "threedotsdowncenter|threedotsdownbelow*+vabove"),
            ('\u{08C5}', "dotcenter|dotbelow*+threedotsupabove"),
        ],
    ),
    ending(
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
            ('\u{0759}', "tahabove+twodotsverticalbelow"),
            ('\u{075A}', "vinvertedbelow"),
            ('\u{08AE}', "threedotsdownbelow"),
        ],
    ),
    ending(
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
            ('\u{0771}', "twodotshorizontalabove+tahabove"),
            ('\u{08B2}', "dotabove+vinvertedabove"),
            ('\u{08B9}', "noonabove"),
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
            ('\u{0770}', "twodotshorizontalabove+tahabove"),
            ('\u{077D}', "fourabove"),
            ('\u{077E}', "vinvertedabove"),
        ],
    ),
    shape(
        "sad",
        "sad",
        &[
            ('\u{0636}', "dotabove"),
            ('\u{069D}', "twodotshorizontalbelow"),
            ('\u{069E}', "threedotsupabove"),
            ('\u{06FB}', "dotabove+dotbelow"),
            ('\u{08AF}', "threedotsdownbelow"),
        ],
    ),
    shape("tah", "tah", &[('\u{0638}', "dotabove"), ('\u{069F}', "threedotsupabove")]),
    shape(
        "ain",
        "ain",
        &[
            ('\u{063A}', "dotabove"),
            ('\u{06A0}', "threedotsupabove"),
            ('\u{06FC}', "dotabove+dotcenter|dotbelow*"),
            ('\u{075D}', "twodotshorizontalabove"),
            ('\u{075E}', "threedotsdownabove"),
            ('\u{075F}', "twodotsverticalabove"),
            ('\u{088B}', "dotbelow"),
            ('\u{088C}', "threedotsdownbelow"),
            ('\u{08A3}', "twodotshorizontalabove"),
            ('\u{08B3}', "threedotsdowncenter|threedotsdownbelow*"),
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
            ('\u{08A4}', "dotbelow+threedotsupabove"),
        ],
    ),
    shape(
        "qafDotless",
        "qafDotless|fehDotless*",
        &[
            ('\u{0642}', "twodotshorizontalabove"),
            ('\u{06A7}', "dotabove"),
            ('\u{06A8}', "threedotsupabove"),
            ('\u{08A5}', "twodotshorizontalabove+dotbelow"),
            ('\u{08B5}', "dotbelow"),
        ],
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
            ('\u{077F}', "twodotshorizontalabove"),
            ('\u{08B4}', "dotbelow"),
            ('\u{088D}', "twodotsverticalbelow"),
            ('\u{08C2}', "vabove"),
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
        "behDotless|noonghunna",
        &[
            ('\u{0646}', "dotabove"),
            ('\u{06B9}', "dotabove+dotbelow"),
            ('\u{06BB}', "tahabove"),
            ('\u{06BC}', "dotabove+ringbelow"),
            ('\u{06BD}', "threedotsupabove"),
            ('\u{0767}', "dotabove+twodotshorizontalbelow"),
            ('\u{08C7}', "tahabove"),
            ('\u{0768}', "dotabove+tahabove"),
            ('\u{0769}', "dotabove+vabove"),
            ('\u{0889}', "vinvertedabove"),
        ],
    ),
    ending("heh|ae", &[('\u{0629}', "twodotshorizontalabove")]),
    ending("hehgoal", &[('\u{06C3}', "twodotshorizontalabove")]),
    ending(
        "waw",
        &[
            ('\u{06C6}', "vabove"),
            ('\u{06C9}', "vinvertedabove"),
            ('\u{06CA}', "twodotshorizontalabove"),
            ('\u{06CB}', "threedotsupabove"),
            ('\u{06CF}', "dotabove"),
            ('\u{06C7}', "damma"),
            ('\u{06C8}', "alefabove"),
            ('\u{0778}', "twoabove"),
            ('\u{0779}', "threeabove"),
        ],
    ),
    shape(
        "alefMaksura|yehFarsi",
        "behDotless|alefMaksura",
        &[
            ('\u{064A}', "twodotshorizontalbelow"),
            ('\u{06D0}', "twodotsverticalbelow"),
            ('\u{06D1}', "threedotsdownbelow"),
            ('\u{0620}', "ringbelow"),
            ('\u{0777}', "fourbelow"),
            ('\u{08A8}', "twodotshorizontalbelow+hamzaabove"),
            ('\u{08A9}', "twodotshorizontalbelow+dotabove"),
            ('\u{08BA}', "twodotshorizontalbelow+noonabove"),
        ],
    ),
    // The Farsi yeh has its two dots only where another letter follows.
    Shape {
        whole: "alefMaksura",
        start: "behDotless|alefMaksura",
        start_adds: "twodotshorizontalbelow",
        letters: &[
            ('\u{063D}', "vinvertedabove"),
            ('\u{063E}', "twodotshorizontalabove"),
            ('\u{063F}', "threedotsupabove"),
            ('\u{0775}', "twoabove"),
            ('\u{0776}', "threeabove"),
            ('\u{06CC}', ""),
            ('\u{06CE}', "vabove"),
        ],
    },
];

/// Marks that some fonts call otherwise than the glyph data.
const OTHER_NAMES: &[(&str, &str)] = &[("twodotshorizontalabove-ar", "twodotsabove-ar"), ("twodotshorizontalbelow-ar", "twodotsbelow-ar")];

/// Letters whose bowl holds dots: hah and ain.
const WITH_BOWL: &[u32] = &[0x062D, 0x0639];

/// One part of a letter: the letter without its dots, or a mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    /// The names it may go by, the best first, without the ending of the form.
    pub names: Vec<String>,
    /// The one of them that a font without any of them lacks.
    pub asked: String,
}

fn part(names: &str, followed: bool) -> Option<Part> {
    let named = |name: &str| format!("{}-ar", name.trim_end_matches('*'));
    let fits = || names.split('|').filter(|name| !(followed && name.ends_with("center")));
    let asked = named(fits().find(|name| name.ends_with('*')).or_else(|| fits().next())?);
    Some(Part { names: fits().map(named).collect(), asked })
}

/// Whether a glyph with the ending `suffix` (`init`, `medi.wide`) is a form that another letter follows.
pub(crate) fn followed(suffix: Option<&str>) -> bool {
    suffix.is_some_and(|s| s.split('.').any(|form| matches!(form, "init" | "medi")))
}

/// The parts of the letter `code` in the form that `suffix` names, the letter without its dots first. `None` for a letter that is
/// not on the list, and for a form it does not have.
pub(crate) fn letter_and_marks(code: u32, suffix: Option<&str>) -> Option<Vec<Part>> {
    let sign = char::from_u32(code)?;
    let (shape, marks) = SHAPES.iter().find_map(|s| s.letters.iter().find(|(c, _)| *c == sign).map(|(_, marks)| (s, *marks)))?;
    let followed = followed(suffix);
    let (letter, adds) = if followed { (shape.start, shape.start_adds) } else { (shape.whole, "") };
    if letter.is_empty() {
        return None;
    }
    let marks = adds.split('+').chain(marks.split('+')).filter(|m| !m.is_empty());
    std::iter::once(letter).chain(marks).map(|names| part(names, followed)).collect()
}

/// The names the parts of the letter `code` may go by, those of each part from the best on: the letter without its dots, with the
/// ending `suffix`, then its marks.
pub fn parts(code: u32, suffix: Option<&str>) -> Option<Vec<Vec<String>>> {
    let mut parts: Vec<Vec<String>> = letter_and_marks(code, suffix)?.into_iter().map(|part| part.names).collect();
    if let (Some(letter), Some(suffix)) = (parts.first_mut(), suffix) {
        letter.iter_mut().for_each(|name| *name = format!("{name}.{suffix}"));
    }
    Some(parts)
}

/// Another name that fonts have for the mark `name`.
pub(crate) fn other_name(name: &str) -> Option<&'static str> {
    OTHER_NAMES.iter().find(|(usual, _)| *usual == name).map(|(_, other)| *other)
}

/// Whether dots stand in the bowl of the letter `code` in the form that `suffix` names.
pub(crate) fn has_bowl(code: u32, suffix: Option<&str>) -> bool {
    WITH_BOWL.contains(&code) && !followed(suffix)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::HashSet;

    use glyphcraft_glyphdata::{Category, GlyphData};

    use super::*;

    #[test]
    fn the_glyph_data_knows_every_name_on_the_list_and_each_letter_stands_there_once() {
        let data = GlyphData::new().unwrap();
        let mut seen = HashSet::new();
        for (sign, _) in SHAPES.iter().flat_map(|s| s.letters) {
            let code = u32::from(*sign);
            assert!(seen.insert(code), "U+{code:04X} stands twice");
            for form in [None, Some("fina"), Some("init"), Some("medi")] {
                for (i, name) in
                    letter_and_marks(code, form).into_iter().flatten().enumerate().flat_map(|(i, p)| p.names.into_iter().map(move |n| (i, n)))
                {
                    let category = data.record(&name).unwrap_or_else(|| panic!("U+{code:04X}: {name}")).category;
                    assert_eq!(category == Some(Category::Mark), i > 0, "U+{code:04X}: {name}");
                }
            }
        }
    }
}
