//! Words that hold a pair.

use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_spacing::kerning::Direction;

use super::reading::{self, Beside};
use super::values::Pair;
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Kind;
use crate::places::shared::scripts::beside;
use crate::places::shared::words::{Words, made_up};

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

/// The letters around a pair that let one judge it: a straight and a round one of the script and case of each letter,
/// figures between 0 and 1. A sign takes the ones of the letter beside it. Outer letters first on both sides. Letters read from
/// right to left take the forms that join, and nothing stands around a pair no font kerns.
pub fn around(doc: &Doc, pair: &Pair) -> (Beside, Beside) {
    match doc.order.reads(&pair.0, &pair.1) {
        Some(reads) if reads.direction == Direction::Rtl => return reading::around(doc, &reads),
        Some(_) => {}
        None => return ([None, None], [None, None]),
    }
    let letter = |n: &&Arc<str>| {
        let kind = doc.order.entry(n).map(|e| e.kind.plain());
        matches!(kind, Some(Kind::Upper | Kind::Lower | Kind::Letter | Kind::Figure))
    };
    let of = |own: &Arc<str>, other: &Arc<str>| beside(doc, [own, other].into_iter().find(letter).unwrap_or(own));
    (of(&pair.0, &pair.1), of(&pair.1, &pair.0))
}
