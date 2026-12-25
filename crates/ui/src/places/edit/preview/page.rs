//! The text of the preview laid out: the same way as the canvas ([`lay`]), at one size, with each line broken where the
//! panel ends. It is laid out again when the text, the font or the breaks change; another size only scales it.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glyphcraft_model::Font;
use glyphcraft_textlayout::Item;

use super::super::lay::{self, Laid, Line};
use super::super::texts::{Ids, Offer, Stack, Text, TextId, With};
use super::{Source, Style};
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::stand::Stand;
use crate::places::shared::weights::Weight;

/// The points per em a page is laid out at.
pub const UNIT: f32 = 100.0;

/// A number no page and no picture had before: what kept textures go by.
pub fn fresh() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What the text was made from, beside the font.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Of {
    /// The texts of the canvas, and the one worked in.
    pub texts: u64,
    pub text: Option<TextId>,
    pub source: Source,
    /// The texts of the person, while those show.
    pub mine: Vec<String>,
    pub style: Style,
    /// The place on the axes they are set at, while no text of the canvas says it.
    pub stand: Option<Stand>,
}

/// Where a line ends that is too long for the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Break {
    /// The first item of the next line, or the space between the two.
    pub at: usize,
    pub space: bool,
}

#[derive(Default)]
pub struct Page {
    of: Of,
    font: Option<(Arc<Font>, Rc<Vec<Weight>>)>,
    text: Option<Text>,
    /// The lines as they were typed.
    flat: Rc<Laid>,
    /// They need not be laid out again in the next pass.
    whole: bool,
    /// They were shaped in the last pass.
    shaped: bool,
    /// The lines were laid out since they were broken last, and the room they were broken for, in font units.
    due: bool,
    room: f64,
    breaks: Vec<Break>,
    /// The lines as they show.
    pub laid: Rc<Laid>,
    /// Differs for all that was ever laid out.
    pub turn: u64,
}

impl Page {
    /// Whether the text was made from `of` and this font.
    pub fn is_of(&self, of: &Of, doc: &Doc) -> bool {
        let same = |(font, weights): &(Arc<Font>, Rc<Vec<Weight>>)| Arc::ptr_eq(font, &doc.font) && Rc::ptr_eq(weights, &doc.weights);
        self.of == *of && self.font.as_ref().is_some_and(same)
    }

    /// Takes the text made from `of`.
    pub fn take(&mut self, of: Of, text: Option<Text>, doc: &Doc) {
        self.of = of;
        self.font = Some((Arc::clone(&doc.font), Rc::clone(&doc.weights)));
        self.text = text;
        (self.whole, self.shaped, self.due) = (false, false, true);
    }

    /// Lays the text out for lines `room` font units long, where something changed.
    pub fn lay(&mut self, room: f64, cx: &mut PlaceCx<'_>) {
        if !self.whole {
            let (laid, shaped) = self.text.clone().map_or_else(|| (Laid::default(), true), |text| of_text(text, cx));
            let later = laid.lines.iter().any(|line| line.view.weight().is_some_and(|w| w.drawn.is_none()));
            // Letters between two drawings are made after the pass that asked for them.
            self.whole = shaped && (self.shaped || !later);
            self.shaped = shaped;
            self.flat = Rc::new(laid);
            self.due = true;
        }
        if !self.due && self.room == room {
            return;
        }
        self.room = room;
        let items = self.text.as_ref().map(|text| text.items.items()).unwrap_or_default();
        let breaks: Vec<Break> = self.flat.lines.iter().flat_map(|line| breaks_of(line, items, room)).collect();
        if !self.due && breaks == self.breaks {
            return;
        }
        self.laid = match self.text.clone().filter(|_| !breaks.is_empty()) {
            Some(text) => Rc::new(of_text(broken(text, &breaks, &self.flat), cx).0),
            None => Rc::clone(&self.flat),
        };
        self.breaks = breaks;
        self.due = false;
        self.turn = fresh();
    }

    /// Where an item of the text stands in the broken one.
    pub fn moved(&self, item: usize) -> usize {
        item + self.breaks.iter().filter(|b| !b.space && b.at <= item).count()
    }

    /// The words, for those who cannot see them.
    pub fn words(&self) -> String {
        let items = self.text.as_ref().map(|text| text.items.items()).unwrap_or_default();
        super::super::texts::spell(items.get(..items.len().min(MAX_SPOKEN)).unwrap_or_default())
    }

    /// Letters that have colors are black all the same.
    pub fn black(&self) -> bool {
        self.text.as_ref().is_some_and(|text| text.black)
    }

    /// The weight of its first line.
    pub fn weight(&self) -> Option<&Weight> {
        self.laid.lines.first()?.view.weight()
    }
}

/// Most letters read out.
const MAX_SPOKEN: usize = 200;

/// A text alone on a canvas of its own.
fn of_text(text: Text, cx: &mut PlaceCx<'_>) -> (Laid, bool) {
    let (mut stack, font) = (Stack::default(), Arc::clone(&cx.view.doc.font));
    let offer = Offer { by: "preview", name: String::new(), text, hold: None };
    let _ = stack.offer(&mut With { ids: &mut Ids::default(), font: &font, font_step: 0 }, &offer);
    lay::lay(&stack, None, None, cx)
}

/// `text` with its lines ended at `breaks`, which go up. A line goes on in the direction it began in.
fn broken(mut text: Text, breaks: &[Break], flat: &Laid) -> Text {
    if let Some(first) = flat.lines.first().filter(|first| flat.lines.iter().all(|line| line.to_left == first.to_left)) {
        text.rtl = Some(first.to_left);
    }
    for one in breaks.iter().rev() {
        let _ = text.replace(one.at..one.at + usize::from(one.space), vec![Item::LineBreak]);
    }
    text
}

/// Where `line` ends when it has `room`.
fn breaks_of(line: &Line, items: &[Item], room: f64) -> Vec<Break> {
    if line.width <= room {
        return Vec::new();
    }
    // The room each item takes, in the order of the text: joined letters have it at their first item, marks have none.
    let mut steps = vec![0.0; line.items.len()];
    let mut letters = line.letters.iter().filter(|letter| letter.on.is_none()).peekable();
    while let Some(letter) = letters.next() {
        let next = letters.peek().map_or(line.width, |next| next.x);
        if let Some(step) = letter.items.start.checked_sub(line.items.start).and_then(|at| steps.get_mut(at)) {
            *step += next - letter.x;
        }
    }
    let space = |at: usize| match items.get(line.items.start + at) {
        Some(Item::Glyph { typed: Some(c), .. } | Item::Missing(c)) => c.is_whitespace(),
        _ => false,
    };
    let breaks = breaks(&steps, space, room);
    breaks.into_iter().map(|b| Break { at: line.items.start + b.at, ..b }).collect()
}

/// Where a line of items that take `steps` ends when it has `room`: at the last space that fits, else before the letter
/// that does not. A line has at least one letter.
pub fn breaks(steps: &[f64], space: impl Fn(usize) -> bool, room: f64) -> Vec<Break> {
    let mut out = Vec::new();
    let mut wide = 0.0;
    // The last space of the line, and the room up to its end.
    let mut gap: Option<(usize, f64)> = None;
    for (at, step) in steps.iter().copied().enumerate() {
        if !step.is_finite() || step <= 0.0 {
            continue;
        }
        if space(at) {
            // A space may stand over the end.
            gap = (wide > 0.0).then_some((at, wide + step));
            wide += step;
            continue;
        }
        while wide > 0.0 && wide + step > room {
            match gap.take() {
                Some((space, end)) => {
                    out.push(Break { at: space, space: true });
                    // What is left of a sum of the same steps is no letter.
                    wide = if wide - end > 1e-6 { wide - end } else { 0.0 };
                }
                None => {
                    out.push(Break { at, space: false });
                    wide = 0.0;
                }
            }
        }
        wide += step;
    }
    out
}
