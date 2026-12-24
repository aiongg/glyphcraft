//! The word the letter stands in. It is the text of the canvas: what is typed there with the Text tool is the word too,
//! and it stays while it has the letter one goes to.

use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_textlayout::{Item, Text};

use crate::app::GlyphCraftApp;
use crate::canvas::text;
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Order;
use crate::places::shared::scripts;
use crate::places::shared::words::Words;

/// The lists answer with this many made-up words for a letter no word has.
const NONE: usize = 3;
/// Most words to choose from.
const GIVEN: usize = 12;
/// Words up to this long are given first: both neighbours of the letter are in view.
const SHORT: usize = 5;
/// Most characters of the word the options row writes.
const READ: usize = 40;

/// What the letter stands in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Around {
    #[default]
    Word,
    Nothing,
}

/// A word to choose: how it reads, and its letters.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub reads: String,
    pub letters: Vec<Arc<str>>,
}

/// What some words were made of: the letter, the order of letters, and the words that hold it.
struct Made {
    letter: Arc<str>,
    order: Rc<Order>,
    from: Option<Rc<Vec<String>>>,
    samples: Rc<Vec<Sample>>,
}

#[derive(Default)]
pub struct Word {
    pub around: Around,
    /// The word the person typed.
    pub typed: Option<String>,
    /// A word chosen from the list.
    picked: Option<Vec<Arc<str>>>,
    /// The place of the letter in the word shown last.
    at: usize,
    /// The canvas has to show another word, even when the one it shows has the letter.
    pub(super) fresh: bool,
    /// The lists the words come from.
    pub lists: Words,
    samples: Option<Made>,
}

impl Word {
    pub fn stand_in(&mut self, around: Around) {
        self.around = around;
        self.fresh = true;
    }

    pub fn pick(&mut self, letters: Vec<Arc<str>>) {
        self.typed = None;
        self.picked = Some(letters);
        self.fresh = true;
    }

    pub fn write(&mut self, text: String) {
        self.picked = None;
        self.typed = Some(text);
        self.fresh = true;
    }

    /// Whether the canvas shows the letter `held` as it should stand. A word somebody is typing may have one letter.
    pub fn has(&self, app: &GlyphCraftApp, held: &str) -> bool {
        let now = &app.view.text;
        let enough = self.around == Around::Nothing || now.text.len() > 1 || text::text_mode(&app.view);
        now.current() == Some(held) && enough
    }

    /// The words come from another list.
    pub fn list_changed(&mut self) {
        self.typed = None;
        self.picked = None;
        self.fresh = true;
    }

    /// Puts the word on the canvas, with the letter `held` in it as the one that is edited.
    pub fn show(&mut self, cx: &mut PlaceCx<'_>, held: &Arc<str>) {
        let doc = Rc::clone(&cx.view.doc);
        let samples = self.samples(cx, held);
        let app = cx.old_window();
        let fresh = std::mem::take(&mut self.fresh);
        let now = &mut app.view.text;
        let stands = (0..now.text.len()).find(|i| now.item_glyph(*i) == Some(&**held));
        if let Some(at) = stands.filter(|_| !fresh && self.around == Around::Word && now.text.len() > 1) {
            self.at = at;
            now.text.set_cursor(at);
        } else {
            let (letters, at) = self.letters(&doc, held, &samples);
            let items: Vec<Item> = letters.iter().map(|n| text::commands::glyph_item(&doc.font, n)).collect();
            let mut next = Text::new();
            if next.replace(0..0, items).is_err() {
                return;
            }
            next.set_cursor(at);
            self.at = at;
            now.text = next;
        }
        text::follow(app);
    }

    fn letters(&mut self, doc: &Doc, held: &Arc<str>, samples: &[Sample]) -> (Vec<Arc<str>>, usize) {
        if self.around == Around::Nothing {
            return (vec![Arc::clone(held)], 0);
        }
        let place = |letters: &[Arc<str>]| letters.iter().position(|n| n == held);
        let typed = self.typed.as_ref().map(|t| doc.letters(t)).filter(|l| !l.is_empty());
        if let Some(mut letters) = typed {
            if let Some(at) = place(&letters) {
                return (letters, at);
            }
            // Another letter takes the place of the one before it in the person's own word.
            let at = self.at.min(letters.len().saturating_sub(1));
            if let Some(slot) = letters.get_mut(at) {
                *slot = Arc::clone(held);
            }
            return (letters, at);
        }
        if let Some(letters) = &self.picked
            && let Some(at) = place(letters)
        {
            return (letters.clone(), at);
        }
        self.picked = None;
        let first = samples.first().map(|s| s.letters.clone()).unwrap_or_default();
        match place(&first) {
            Some(at) => (first, at),
            None => (vec![Arc::clone(held)], 0),
        }
    }

    /// Words with the letter `held`. An accented letter no word has, or another form, stands in the words of the letter
    /// it is made of.
    pub fn samples(&mut self, cx: &PlaceCx<'_>, held: &Arc<str>) -> Rc<Vec<Sample>> {
        let doc = &cx.view.doc;
        let (own, base) = characters(doc, held);
        let mut from = own.map(|c| self.lists.holding(cx, &c.to_string()));
        if let Some(base) = base.filter(|_| from.as_ref().is_none_or(|words| words.len() <= NONE)) {
            from = Some(self.lists.holding(cx, &base.to_string()));
        }
        if let Some(made) = &self.samples
            && made.letter == *held
            && Rc::ptr_eq(&made.order, &doc.order)
            && made.from.as_ref().map(Rc::as_ptr) == from.as_ref().map(Rc::as_ptr)
        {
            return Rc::clone(&made.samples);
        }
        let samples = Rc::new(samples(doc, held, from.as_ref().map(|words| words.as_slice()).unwrap_or_default()));
        self.samples = Some(Made { letter: Arc::clone(held), order: Rc::clone(&doc.order), from, samples: Rc::clone(&samples) });
        samples
    }
}

/// The character of `held`, and that of the letter it is made of when that is another one.
fn characters(doc: &Doc, held: &str) -> (Option<char>, Option<char>) {
    let entry = doc.order.entry(held);
    let own = entry.and_then(|e| e.code).and_then(char::from_u32);
    let base = entry.filter(|e| &*e.base != held).and_then(|e| doc.order.entry(&e.base)).and_then(|e| e.code).and_then(char::from_u32);
    (own, base)
}

fn samples(doc: &Doc, held: &Arc<str>, words: &[String]) -> Vec<Sample> {
    let (own, base) = characters(doc, held);
    let mut out: Vec<Sample> = Vec::new();
    for word in words {
        let mut letters = doc.letters(word);
        let mut reads = word.clone();
        if !letters.contains(held) {
            // The word is one of the letter it is made of: it takes that one's place.
            let Some(by) = base.or(own) else { continue };
            let Some(slot) = letters.iter_mut().find(|n| Some(&**n) == doc.letter(by)) else { continue };
            *slot = Arc::clone(held);
            if let Some(own) = own {
                reads = reads.replacen(by, &own.to_string(), 1);
            }
        }
        out.push(Sample { reads, letters });
    }
    if out.is_empty() {
        // No word has it: it stands between two plain letters of its script.
        let [beside, _] = scripts::beside(doc, held);
        let mut letters = vec![Arc::clone(held)];
        if let Some(beside) = beside {
            letters.insert(0, Arc::clone(&beside));
            letters.push(beside);
        }
        let reads = letters.iter().map(|n| doc.show(n)).collect();
        out.push(Sample { reads, letters });
    }
    // First the short words that have the letter inside.
    let inside = |s: &Sample| s.letters.len() <= SHORT && s.letters.iter().position(|n| n == held).is_some_and(|i| i > 0 && i + 1 < s.letters.len());
    out.sort_by_key(|s| !inside(s));
    out.truncate(GIVEN);
    out
}

/// The word as the canvas shows it now.
pub fn reads(app: &GlyphCraftApp, doc: &Doc) -> String {
    let letter = |item: &Item| match item {
        Item::Glyph { typed: Some(c), .. } | Item::Missing(c) => c.to_string(),
        Item::Glyph { name, .. } => doc.show(name),
        Item::Placeholder => String::new(),
        Item::LineBreak => " ".into(),
    };
    app.view.text.text.items().iter().take(READ).map(letter).collect()
}
