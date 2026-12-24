//! Words that hold a pair.

use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_spacing::kerning::Direction;

use super::reading::{self, Beside, Reading};
use super::values::Pair;
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::{Flow, Kind};
use crate::places::shared::words::Words;

/// Most words of a list looked at for a line to read.
const READ: usize = 40;

/// A word as its letters from left to right, and where the left letter of the pair stands in it.
pub struct Word {
    pub letters: Vec<Arc<str>>,
    pub at: usize,
}

/// The words of a pair, with the texts they were made of.
struct Kept {
    pair: Pair,
    from: Rc<Vec<String>>,
    words: Rc<Vec<Word>>,
}

/// The words for the held pair, from the list one chose.
#[derive(Default)]
pub struct Found {
    pub lists: Words,
    kept: Option<Kept>,
}

fn char_of(doc: &Doc, name: &str) -> Option<char> {
    doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32)
}

/// The pair as two characters: the letters' own.
fn own(doc: &Doc, pair: &Pair) -> Option<String> {
    Some([char_of(doc, &pair.0)?, char_of(doc, &pair.1)?].iter().collect())
}

/// The same of the letters they are made from.
fn bases(doc: &Doc, pair: &Pair) -> Option<String> {
    let base = |n: &str| doc.order.entry(n).and_then(|e| char_of(doc, &e.base));
    Some([base(&pair.0)?, base(&pair.1)?].iter().collect())
}

/// Whether no word of a language holds `text`: it stands between control letters only.
fn made_up(list: &[String], text: &str) -> bool {
    list.iter().all(|w| w.replace(text, "").chars().all(|c| "HOno".contains(c)))
}

impl Found {
    /// Words with the pair in them, good ones first. An accented letter no word holds stands in the words of its base.
    pub fn with(&mut self, cx: &PlaceCx<'_>, pair: &Pair) -> Rc<Vec<Word>> {
        let doc = &cx.view.doc;
        if reading::to_left(&cx.view, pair) {
            return self.with_turned(cx, pair);
        }
        let (own, base) = (own(doc, pair), bases(doc, pair));
        let Some(mut text) = own.clone().or_else(|| base.clone()) else { return Rc::default() };
        let mut from = self.lists.holding(cx, &text);
        if let Some(base) = base.filter(|b| *b != text)
            && made_up(&from, &text)
        {
            from = self.lists.holding(cx, &base);
            text = base;
        }
        if let Some(kept) = &self.kept
            && kept.pair == *pair
            && Rc::ptr_eq(&kept.from, &from)
        {
            return Rc::clone(&kept.words);
        }
        let swap = own.as_deref() != Some(text.as_str());
        let mut words = Vec::with_capacity(from.len());
        for word in from.iter() {
            let Some(at) = word.find(&text).and_then(|i| word.get(..i)).map(|before| before.chars().count()) else { continue };
            let mut letters = doc.letters(word);
            if letters.len() != word.chars().count() {
                continue;
            }
            if swap {
                for (i, name) in [(at, &pair.0), (at + 1, &pair.1)] {
                    if let Some(slot) = letters.get_mut(i) {
                        *slot = Arc::clone(name);
                    }
                }
            }
            words.push(Word { letters, at });
        }
        let words = Rc::new(words);
        self.kept = Some(Kept { pair: pair.clone(), from, words: Rc::clone(&words) });
        words
    }
}

impl Found {
    /// The same for a pair read from right to left: words that hold both letters in the forms of the pair. Where no list
    /// has one the pair stands alone.
    fn with_turned(&mut self, cx: &PlaceCx<'_>, pair: &Pair) -> Rc<Vec<Word>> {
        let doc = &cx.view.doc;
        let char = |n: &str| char_of(doc, n).or_else(|| char_of(doc, reading::plain(n)));
        let text: Option<String> = [char(&pair.1), char(&pair.0)].into_iter().collect();
        let from = text.map(|text| self.lists.holding(cx, &text)).unwrap_or_default();
        if let Some(kept) = &self.kept
            && kept.pair == *pair
            && Rc::ptr_eq(&kept.from, &from)
        {
            return Rc::clone(&kept.words);
        }
        let mut words = Vec::new();
        // What no list holds comes between Latin letters.
        for word in from.iter().filter(|w| !w.chars().any(|c| c.is_ascii_alphabetic())) {
            let Reading { letters, .. } = Reading::of(&cx.view, word);
            let at = letters.iter().zip(letters.iter().skip(1)).position(|(a, b)| (a, b) == (&pair.0, &pair.1));
            if let Some(at) = at {
                words.push(Word { letters, at });
            }
        }
        if words.is_empty() {
            words.push(Word { letters: vec![Arc::clone(&pair.0), Arc::clone(&pair.1)], at: 0 });
        }
        let words = Rc::new(words);
        self.kept = Some(Kept { pair: pair.clone(), from, words: Rc::clone(&words) });
        words
    }

    /// Words to read beside a pair read from right to left: those of the chosen list that are read so too.
    pub fn turned_text(&mut self, cx: &PlaceCx<'_>) -> Vec<Vec<Arc<str>>> {
        let text = self.lists.text(cx);
        let words = text.iter().take(READ).map(|w| Reading::of(&cx.view, w).letters);
        words.filter(|w| w.iter().any(|n| cx.view.doc.order.flow(n) == Flow::ToLeft)).collect()
    }
}

/// The letters around a pair that let one judge it: capitals stand between H and O, lowercase between n and o, figures
/// between 0 and 1. A sign takes the ones of the letter beside it. Outer letters first on both sides. Letters read from
/// right to left have their own, and nothing stands around a pair no font kerns.
pub fn around(doc: &Doc, pair: &Pair) -> (Beside, Beside) {
    match doc.order.reads(&pair.0, &pair.1) {
        Some(reads) if reads.direction == Direction::Rtl => return reading::around(doc, &reads),
        Some(_) => {}
        None => return ([None, None], [None, None]),
    }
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
