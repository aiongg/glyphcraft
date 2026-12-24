//! Words that hold a pair.

use std::sync::Arc;

use super::values::Pair;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Kind;
use crate::places::shared::everyday::plain;

/// Words for pairs the everyday ones of Space lack; our own.
const MORE: &str = "avenue away table texture tomorrow travel tuesday type value vary venice voice volume vowel voyage \
    vulcan water weave wonder yard young yoga yucca father layout loyal always flower style baker kayak lovely enjoy \
    days drawn royal beyond survey forest fable final verve waves words radar tango atlas alto only bay play ferry \
    fox axis oxygen fact daylight cavity gravity argon organ energy lower tower twelve twenty typical two axle wave \
    awake award avocado aviator tyre lyre rye dye eye key grey obey they convey crew view ewe owl oval over coyote \
    fjord fleet flow baffle offer shift loft cargo target virgo curve carve serve nerve harvest agave leave weaver";
/// Most words given.
const GIVEN: usize = 24;

/// A word as its letters, and where the first letter of the pair stands in it.
pub struct Word {
    pub letters: Vec<Arc<str>>,
    pub at: usize,
}

fn char_of(doc: &Doc, name: &str) -> Option<char> {
    doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32)
}

/// The two characters words are looked for with: the letters' own.
fn chars(doc: &Doc, pair: &Pair) -> Option<(char, char)> {
    Some((char_of(doc, &pair.0)?, char_of(doc, &pair.1)?))
}

/// The same of the letters they are made from.
fn bases(doc: &Doc, pair: &Pair) -> Option<(char, char)> {
    let base = |n: &str| doc.order.entry(n).and_then(|e| char_of(doc, &e.base));
    Some((base(&pair.0)?, base(&pair.1)?))
}

fn small(c: char) -> String {
    c.to_lowercase().collect()
}

/// `word` as it holds the two characters: as it is, with a capital in front, or in capitals.
fn written(word: &str, (a, b): (char, char)) -> Option<(String, usize)> {
    let both = format!("{}{}", small(a), small(b));
    let at = word.find(&both).and_then(|i| word.get(..i)).map(|before| before.chars().count())?;
    match (a.is_uppercase(), b.is_uppercase()) {
        (false, false) => Some((word.to_string(), at)),
        (true, true) => Some((word.to_uppercase(), at)),
        (true, false) if at == 0 => {
            let mut rest = word.chars();
            let first = rest.next()?;
            Some((first.to_uppercase().chain(rest).collect(), 0))
        }
        _ => None,
    }
}

/// Words with the pair in them, short ones first. An accented letter stands in the words of its base.
pub fn with(doc: &Doc, pair: &Pair) -> Vec<Word> {
    let vocabulary: Vec<&str> = plain(doc).into_iter().chain(MORE.split_whitespace()).collect();
    for (chars, own) in [(chars(doc, pair), true), (bases(doc, pair), false)] {
        let Some(chars) = chars else { continue };
        let mut found: Vec<Word> = Vec::new();
        for word in &vocabulary {
            let Some((text, at)) = written(word, chars) else { continue };
            let mut letters = doc.letters(&text);
            // A word the font cannot set is left out, and so is one that comes twice.
            if letters.len() != text.chars().count() || found.iter().any(|w| w.letters == letters) {
                continue;
            }
            if !own {
                for (i, name) in [(at, &pair.0), (at + 1, &pair.1)] {
                    if let Some(slot) = letters.get_mut(i) {
                        *slot = Arc::clone(name);
                    }
                }
            }
            found.push(Word { letters, at });
        }
        if !found.is_empty() {
            found.sort_by_key(|w| (w.letters.len() < 4, w.letters.len()));
            found.truncate(GIVEN);
            return found;
        }
    }
    Vec::new()
}

/// The letters around a pair that let one judge it: capitals stand between H and O, lowercase between n and o, figures
/// between 0 and 1. A sign takes the ones of the letter beside it. Outer letters first on both sides.
pub fn around(doc: &Doc, pair: &Pair) -> ([Option<Arc<str>>; 2], [Option<Arc<str>>; 2]) {
    let kind = |n: &str| doc.order.entry(n).map(|e| e.kind.plain());
    let of = |own: Option<Kind>, other: Option<Kind>| {
        let letter = |k: &Option<Kind>| matches!(k, Some(Kind::Upper | Kind::Lower | Kind::Figure));
        let by = match [own, other].into_iter().find(letter).flatten() {
            Some(Kind::Upper) => ['H', 'O'],
            Some(Kind::Figure) => ['0', '1'],
            _ => ['n', 'o'],
        };
        by.map(|c| doc.letter(c).cloned())
    };
    let (left, right) = (kind(&pair.0), kind(&pair.1));
    (of(left, right), of(right, left))
}
