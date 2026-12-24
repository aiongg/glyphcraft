//! Scripts, by the Unicode property of each letter: the script a font is mostly made for, the letter one begins with, and
//! the plain letters another one of the script is judged by.

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use glyphcraft_engine::model::glyphdata::{GeneralCategory, GlyphData};
use glyphcraft_model::{Font, Glyph};

use super::doc::Doc;
use super::order::{Entry, Kind};

/// A script with a straight and a round letter, large and small. A script without case has the same twice.
type Plain = (&'static str, [char; 2], [char; 2]);

/// The letters that type designers judge others by, where a script has such a custom. Any other script, and a font that
/// lacks these, takes its first two letters.
const PLAIN: [Plain; 7] = [
    ("Latin", ['H', 'O'], ['n', 'o']),
    ("Greek", ['Η', 'Ο'], ['η', 'ο']),
    ("Cyrillic", ['Н', 'О'], ['н', 'о']),
    ("Armenian", ['Ո', 'Օ'], ['ո', 'օ']),
    ("Hebrew", ['ח', 'ס'], ['ח', 'ס']),
    ("Arabic", ['ا', 'د'], ['ا', 'د']),
    ("Thai", ['บ', 'อ'], ['บ', 'อ']),
];

/// The scripts whose letters fonts for other scripts have as well, and how many letters of another one make it the main one
/// beside them.
const ALONG: [&str; 3] = ["Latin", "Greek", "Cyrillic"];
const ALPHABET: usize = 20;

/// A word for each script that has no list of words, in the letters every font for it has.
const WORDS: [(&str, &str); 21] = [
    ("Hebrew", "שלום"),
    ("Arabic", "سلام"),
    ("Armenian", "բարեւ"),
    ("Georgian", "ქართული"),
    ("Ethiopic", "ሰላም"),
    ("Devanagari", "नमस्ते"),
    ("Bengali", "বাংলা"),
    ("Gurmukhi", "ਪੰਜਾਬੀ"),
    ("Gujarati", "ગુજરાતી"),
    ("Tamil", "தமிழ்"),
    ("Telugu", "తెలుగు"),
    ("Kannada", "ಕನ್ನಡ"),
    ("Malayalam", "മലയാളം"),
    ("Sinhala", "සිංහල"),
    ("Thai", "ภาษาไทย"),
    ("Lao", "ລາວ"),
    ("Khmer", "ខ្មែរ"),
    ("Myanmar", "မြန်မာ"),
    ("Hangul", "한글"),
    ("Hiragana", "ひらがな"),
    ("Katakana", "カタカナ"),
];

fn data() -> Option<&'static GlyphData> {
    static DATA: OnceLock<Option<GlyphData>> = OnceLock::new();
    DATA.get_or_init(|| GlyphData::new().ok()).as_ref()
}

/// The script of a letter; `None` for signs, figures and marks that go with any script.
pub fn script_of(c: char) -> Option<&'static str> {
    let script = data()?.unicode_script(u32::from(c))?;
    (c.is_alphabetic() && !matches!(script, "Common" | "Inherited" | "Unknown")).then_some(script)
}

/// The Unicode name of the letter that `c` is or is a joined form of, and for a form with a code of its own whether it is
/// joined to the letter before it and to the one after it.
pub fn letter_name(c: char) -> Option<(String, Option<(bool, bool)>)> {
    const FORMS: [(&str, (bool, bool)); 4] =
        [(" ISOLATED FORM", (false, false)), (" INITIAL FORM", (false, true)), (" MEDIAL FORM", (true, true)), (" FINAL FORM", (true, false))];
    let (data, code) = (data()?, u32::from(c));
    // The forms are no characters of their own there: they are kept with the letter's glyphs, by their old codes.
    let name = data.unicode_name(code).or_else(|| data.by_legacy_code_point(code)?.description)?.to_uppercase();
    let form = FORMS.iter().find_map(|(end, joined)| Some((name.strip_suffix(end)?.to_string(), Some(*joined))));
    Some(form.unwrap_or((name, None)))
}

/// The same for a letter that is not another one with an accent.
pub fn plain_script_of(c: char) -> Option<&'static str> {
    script_of(c).filter(|_| data().is_some_and(|d| d.canonical_decomposition(u32::from(c)).is_none()))
}

/// The letter that `c` is with one accent or more.
pub fn plain_of(c: char) -> Option<char> {
    let parts = data()?.full_canonical_decomposition(u32::from(c))?;
    parts.first().filter(|_| parts.len() > 1).and_then(|code| char::from_u32(*code))
}

/// A word of `script`, where no list has words of it.
pub fn word_of(script: &str) -> Option<&'static str> {
    WORDS.iter().find(|(s, _)| *s == script).map(|(_, word)| *word)
}

/// Whether `c` is two letters in one or a letter drawn wide to fill a line: a letter of the alphabet it is not.
pub fn is_joined_or_wide(c: char) -> bool {
    let name = data().and_then(|d| d.unicode_name(u32::from(c))).unwrap_or_default().to_uppercase();
    name.split(' ').any(|word| matches!(word, "LIGATURE" | "WIDE"))
}

/// Whether some layer of `glyph` has something in it.
pub fn is_drawn(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|l| !l.shapes.is_empty())
}

/// Whether the name of a family has the name of a script in it as a word: `Noto Sans Hebrew`, `AlefHebrew`.
fn names(family: &str, script: &str) -> bool {
    let script = script.replace('_', " ");
    let ends = |(at, _): (usize, &str)| family.get(at + script.len()..).and_then(|rest| rest.chars().next()).is_none_or(|c| !c.is_lowercase());
    !script.is_empty() && family.match_indices(script.as_str()).any(ends)
}

/// The script a font is made for: one its name says and it has letters of, else the one most letters of it belong to, the
/// first of them where two have as many. Drawn letters count, or all of them while none is drawn. Accented letters do not
/// count, and a letter in two cases counts once: otherwise the Latin letters beside another alphabet would outnumber it.
/// Fonts for other scripts often have all of Latin, and Greek and Cyrillic too: where one other script has an alphabet, it
/// is the main one however few its letters are.
pub fn main_of(font: &Font) -> Option<&'static str> {
    let most = |every: bool| {
        let mut scripts: Vec<(&'static str, HashSet<char>)> = Vec::new();
        for glyph in font.glyphs.iter().filter(|g| every || is_drawn(g)) {
            for c in glyph.unicodes.iter().filter_map(|u| char::from_u32(*u)) {
                let Some(script) = plain_script_of(c) else { continue };
                let small = c.to_lowercase().next().unwrap_or(c);
                match scripts.iter().position(|(s, _)| *s == script).and_then(|i| scripts.get_mut(i)) {
                    Some((_, letters)) => {
                        letters.insert(small);
                    }
                    None => scripts.push((script, HashSet::from([small]))),
                }
            }
        }
        scripts.sort_by_key(|(_, letters)| std::cmp::Reverse(letters.len()));
        let named = scripts.iter().find(|(script, _)| names(&font.family_name, script));
        let mut others = scripts.iter().filter(|(script, letters)| !ALONG.contains(script) && letters.len() >= ALPHABET);
        let only = others.next().filter(|_| others.next().is_none());
        named.or(only).or_else(|| scripts.first()).map(|(script, _)| *script)
    };
    most(false).or_else(|| most(true))
}

fn char_of(entry: &Entry) -> Option<char> {
    entry.code.and_then(char::from_u32)
}

/// The letter one begins with in a font: the first drawn letter of its main script, as Glyphs lists them. Without one
/// it is the first drawn character, then the first glyph.
pub fn first_letter(doc: &Doc) -> Option<Arc<str>> {
    let entries = &doc.order.entries;
    let drawn = |e: &&Entry| e.code.is_some() && doc.font.glyph(&e.name).is_some_and(|g| is_drawn(g));
    let main = main_of(&doc.font);
    let of_main = |e: &&Entry| {
        let plain = matches!(e.kind, Kind::Upper | Kind::Lower | Kind::Letter);
        plain && main.is_some() && char_of(e).and_then(plain_script_of) == main
    };
    let first = entries.iter().find(|e| of_main(e) && drawn(e)).or_else(|| entries.iter().find(drawn)).or_else(|| entries.first());
    first.map(|e| Arc::clone(&e.name))
}

fn known(script: &str, upper: bool) -> Option<[char; 2]> {
    PLAIN.iter().find(|(s, _, _)| *s == script).map(|(_, large, small)| if upper { *large } else { *small })
}

/// The character a glyph is judged as: its own, else that of the letter it is made of or a form of (`a.alt`).
fn judged_as(doc: &Doc, name: &str) -> Option<char> {
    let entry = doc.order.entry(name);
    let of = |name: &str| doc.order.entry(name).and_then(char_of);
    let form = name.split_once('.').map(|(plain, _)| plain);
    entry.and_then(char_of).or_else(|| entry.and_then(|e| of(&e.base))).or_else(|| form.and_then(of))
}

/// The figures 0 and 1 of the script `c` is a figure of.
fn figures(c: char) -> [char; 2] {
    let is = |c: char| data().is_some_and(|d| d.general_category(u32::from(c)) == GeneralCategory::Nd);
    let before = |c: char| u32::from(c).checked_sub(1).and_then(char::from_u32).filter(|c| is(*c));
    if !is(c) {
        return ['0', '1'];
    }
    let mut zero = c;
    for _ in 0..9 {
        let Some(less) = before(zero) else { break };
        zero = less;
    }
    [zero, char::from_u32(u32::from(zero).saturating_add(1)).unwrap_or(zero)]
}

/// The letters to judge the glyph `name` between, a straight and a round one ([`plain_beside`]); for a figure 0 and 1.
pub fn beside(doc: &Doc, name: &str) -> [Option<Arc<str>>; 2] {
    let c = judged_as(doc, name);
    let figure = doc.order.entry(name).is_some_and(|e| e.kind == Kind::Figure);
    let two = if figure { Some(figures(c.unwrap_or('0'))) } else { plain_beside(doc, &c.map(String::from).unwrap_or_default()) };
    two.map_or([None, None], |two| two.map(|c| doc.letter(c).cloned()))
}

/// The letter whose stem the glyph `name` is measured by: the straight one of its script and case, for a figure 1.
/// `None` for signs and for scripts without such a letter.
pub fn straight(doc: &Doc, name: &str) -> Option<Arc<str>> {
    let c = judged_as(doc, name)?;
    let by = match doc.order.entry(name)?.kind.plain() {
        Kind::Figure => figures(c).into_iter().next_back(),
        Kind::Upper | Kind::Lower | Kind::Letter => known(script_of(c)?, c.is_uppercase()).and_then(|two| two.into_iter().next()),
        _ => None,
    };
    doc.letter(by?).cloned()
}

/// A straight and a round letter to set `letters` between: of the script of the first letter among them, and large when
/// that is. Signs stand between letters of the font's main script. `None` when the font has none to give.
pub fn plain_beside(doc: &Doc, letters: &str) -> Option<[char; 2]> {
    let held = letters.chars().find_map(|c| script_of(c).map(|script| (c, script)));
    let script = held.map(|(_, script)| script).or_else(|| main_of(&doc.font))?;
    let upper = held.is_some_and(|(c, _)| c.is_uppercase());
    known(script, upper).filter(|two| two.iter().all(|c| doc.letter(*c).is_some())).or_else(|| {
        let alike = |c: &char| plain_script_of(*c) == Some(script) && c.is_uppercase() == upper && !letters.contains(*c);
        let mut some = doc.order.entries.iter().filter_map(char_of).filter(alike);
        let first = some.next()?;
        Some([first, some.next().unwrap_or(first)])
    })
}

/// The plain letter that stands for the whole font: of its main script, small where the script has two sizes.
pub fn plain_letter(doc: &Doc) -> Option<Arc<str>> {
    let first = first_letter(doc);
    let two = plain_beside(doc, "").or_else(|| {
        let c = first.as_ref().and_then(|name| doc.order.entry(name)).and_then(char_of)?;
        plain_beside(doc, &c.to_string())
    });
    two.and_then(|[straight, _]| doc.letter(straight).cloned()).or(first)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::places::testing::font_of;

    fn doc(drawn: &str, empty: &str) -> std::rc::Rc<Doc> {
        let codes = |text: &str| text.chars().map(u32::from).collect::<Vec<u32>>();
        Doc::read(&mut font_of(&codes(drawn), &codes(empty)), None).unwrap()
    }

    #[test]
    fn the_name_of_a_family_says_its_script() {
        let begun = |family: &str, drawn: &str| {
            let mut font = Font::clone(font_of(&drawn.chars().map(u32::from).collect::<Vec<u32>>(), &[]).font().unwrap());
            font.family_name = family.into();
            main_of(&font)
        };
        assert_eq!(begun("Noto Rashi Hebrew", "abcdeאב"), Some("Hebrew"));
        assert_eq!(begun("Test", "abcdeאב"), Some("Latin"));
        assert_eq!(begun("Noto Sans Thai", "abcאב"), Some("Latin"), "no letter of it is there");
        assert_eq!(begun("Hebrewish", "abcאב"), Some("Latin"));
    }

    #[test]
    fn a_font_begins_with_the_first_drawn_letter_of_its_main_script() {
        for (drawn, empty, first) in [
            ("กขคง", "", Some('ก')),
            ("ABCabcกขคง", "", Some('ก')),
            ("ÁÀÂÄabcαβγδ", "", Some('α')),
            ("жзБВ12", "А", Some('Б')),
            ("1!", "ABC", Some('1')),
            ("", "αβ", Some('α')),
        ] {
            let doc = doc(drawn, empty);
            let begun = first_letter(&doc).and_then(|name| doc.order.entry(&name).and_then(char_of));
            // Signs and figures have sections after the letters, in an order of their own.
            assert_eq!(begun, first, "{drawn} {empty}");
        }
    }

    #[test]
    fn plain_letters_are_of_the_script_of_the_letter_between_them() {
        let doc = doc("HOnoНОноΗΟηοחסרაბგ", "");
        for (held, plain) in [("x", ['n', 'o']), ("Ж", ['Н', 'О']), ("ж", ['н', 'о']), ("ά", ['η', 'ο']), ("!Ω", ['Η', 'Ο']), ("ר", ['ח', 'ס'])]
        {
            assert_eq!(plain_beside(&doc, held), Some(plain), "{held}");
        }
        assert_eq!(plain_beside(&doc, "ა"), Some(['ბ', 'გ']), "a script without such letters gives its first ones");
        assert_eq!(plain_beside(&doc, "ก"), None);
    }

    #[test]
    fn one_plain_letter_stands_for_the_font() {
        // More Latin letters than any other alphabet here has, and Cyrillic.
        let along = "abcdefghijklmnopqrstuvwxyzæøßðþłđıŋœабвгдежзиклмнопрстуфхцчшщъыьэюя";
        let (hebrew, arabic) = ("אבגדהוזחטיךכלםמןנסעףפץצקרשת", "ابتثجحخدذرزسشصضطظعغفقكلمنهوي");
        let (one, two) = (format!("{along}{hebrew}"), format!("{along}{hebrew}{arabic}"));
        for (drawn, plain) in [
            ("abcnoH", 'n'),
            ("ABHO", 'H'),
            ("абвно", 'н'),
            ("กขบอ", 'บ'),
            ("ა", 'ა'),
            (one.as_str(), 'ח'),
            (two.as_str(), 'n'),
            ("abcdefhחסרקם", 'a'),
        ] {
            let doc = doc(drawn, "");
            assert_eq!(plain_letter(&doc).as_ref(), doc.letter(plain), "{drawn}");
        }
    }

    #[test]
    fn a_glyph_is_judged_and_measured_by_its_own_script() {
        let doc = doc("HOnoНОноחס01٠١٢бש!კლ", "");
        let name = |c: char| doc.letter(c).cloned();
        for (held, two) in [('б', ['н', 'о']), ('H', ['H', 'O']), ('ש', ['ח', 'ס']), ('1', ['0', '1']), ('٢', ['٠', '١'])] {
            assert_eq!(beside(&doc, &name(held).unwrap()), two.map(name), "{held}");
        }
        for (held, by) in [('б', Some('н')), ('O', Some('H')), ('ש', Some('ח')), ('٢', Some('١')), ('!', None), ('კ', None)] {
            assert_eq!(straight(&doc, &name(held).unwrap()), by.and_then(name), "{held}");
        }
    }
}
