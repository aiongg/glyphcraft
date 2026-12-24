//! Scripts, by the Unicode property of each letter: the script a font is mostly made for, the letter one begins with, and
//! the plain letters another one of the script is judged by.

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use glyphcraft_engine::model::glyphdata::GlyphData;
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

fn data() -> Option<&'static GlyphData> {
    static DATA: OnceLock<Option<GlyphData>> = OnceLock::new();
    DATA.get_or_init(|| GlyphData::new().ok()).as_ref()
}

/// The script of a letter; `None` for signs, figures and marks that go with any script.
pub fn script_of(c: char) -> Option<&'static str> {
    let script = data()?.unicode_script(u32::from(c))?;
    (c.is_alphabetic() && !matches!(script, "Common" | "Inherited" | "Unknown")).then_some(script)
}

/// The same for a letter that is not another one with an accent.
pub fn plain_script_of(c: char) -> Option<&'static str> {
    script_of(c).filter(|_| data().is_some_and(|d| d.canonical_decomposition(u32::from(c)).is_none()))
}

/// Whether some layer of `glyph` has something in it.
pub fn is_drawn(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|l| !l.shapes.is_empty())
}

/// The script most letters of `font` belong to, the first of them where two have as many. Drawn letters count, or all of
/// them while none is drawn. Accented letters do not count, and a letter in two cases counts once: otherwise the Latin
/// letters beside another alphabet would outnumber it.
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
        scripts.first().map(|(script, _)| *script)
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

/// A straight and a round letter to set `letters` between: of the script of the first letter among them, and large when
/// that is. Signs stand between letters of the font's main script. `None` when the font has none to give.
pub fn plain_beside(doc: &Doc, letters: &str) -> Option<[char; 2]> {
    let held = letters.chars().find_map(|c| script_of(c).map(|script| (c, script)));
    let script = held.map(|(_, script)| script).or_else(|| main_of(&doc.font))?;
    let upper = held.is_some_and(|(c, _)| c.is_uppercase());
    let known = PLAIN.iter().find(|(s, _, _)| *s == script).map(|(_, large, small)| if upper { *large } else { *small });
    known.filter(|two| two.iter().all(|c| doc.letter(*c).is_some())).or_else(|| {
        let alike = |c: &char| plain_script_of(*c) == Some(script) && c.is_uppercase() == upper && !letters.contains(*c);
        let mut some = doc.order.entries.iter().filter_map(char_of).filter(alike);
        let first = some.next()?;
        Some([first, some.next().unwrap_or(first)])
    })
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
}
