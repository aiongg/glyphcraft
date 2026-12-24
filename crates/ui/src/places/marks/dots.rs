//! Letters that keep their dot under a mark above, as i does where the font's code leaves out the mark, and the way to
//! take the dot off all of them at once.
//!
//! Told from the shaped line and the drawing alone, so that it does not matter how the font takes a dot off: a letter that
//! Unicode calls soft-dotted stands there, drawn with its dot, and a mark above of its own follows it.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, PathEl, Shape as _};
use egui::Ui;
use glyphcraft_engine::cmd::features_dots::is_soft_dotted;
use glyphcraft_engine::cmd::text_preview_lines::LineText;
use serde_json::{Value, json};

use super::badge::fact;
use super::known::Known;
use super::shaped::{Shape, State};
use super::{Marks, MarksWords};
use crate::places::kit::{self, Icon};
use crate::places::shared::store::Drawn;
use crate::places::tokens::gap;
use crate::places::{PlaceCx, Seen, inset};

/// The canonical combining class of the marks above.
const ABOVE: u8 = 230;

impl Known {
    /// Whether a character of `glyph`, or of the letter it is a form of, passes `is`.
    fn any_code(&self, glyph: &str, is: impl Fn(u32) -> bool) -> bool {
        let codes = |name: &str| self.font.glyph(name).map(|g| g.unicodes.as_slice()).filter(|codes| !codes.is_empty());
        let codes = codes(glyph).or_else(|| codes(self.data.split_suffix(glyph).0));
        codes.unwrap_or_default().iter().any(|c| is(*c))
    }

    /// Whether `glyph` is a letter whose dot goes under a mark above.
    pub fn is_dotted(&self, glyph: &str) -> bool {
        self.any_code(glyph, is_soft_dotted)
    }

    /// Whether `glyph` is a mark above, a form of one, or marks with one among them (`brevecomb_acutecomb`).
    pub fn is_above(&self, glyph: &str) -> bool {
        let above = |name: &str| self.any_code(name, |c| self.data.canonical_combining_class(c) == ABOVE);
        above(glyph) || (self.is_mark(glyph) && glyph.split('_').any(above))
    }
}

/// Whether the highest part of a letter stands over the rest of it, lower than that: the dot of i. A dot below stands under
/// the rest and is none.
fn has_dot(outline: &BezPath) -> bool {
    let mut parts: Vec<BezPath> = Vec::new();
    for element in outline.elements() {
        match parts.last_mut() {
            Some(part) if !matches!(element, PathEl::MoveTo(_)) => part.push(*element),
            _ => parts.push(BezPath::from_vec(vec![*element])),
        }
    }
    let boxes = parts.iter().map(|p| p.bounding_box()).filter(|b| b.is_finite() && b.height() > 0.0);
    let mut spans: Vec<(f64, f64)> = boxes.map(|b| (b.y0, b.y1)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(bottom) = spans.first().map(|s| s.0) else { return false };
    let top = spans.iter().fold(bottom, |top, s| top.max(s.1));
    let mut below = bottom;
    for (from, to) in spans {
        if below > bottom && from > below && top - from < below - bottom {
            return true;
        }
        below = below.max(to);
    }
    false
}

/// What takes the dot off a letter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cure {
    /// The generated feature, for every letter at once.
    Press,
    /// The font lacks the form without a dot: its name, and its character if it has one.
    Lacks(String, Option<String>),
    /// This form is empty.
    Undrawn(Arc<str>),
    /// Not to be had here: the generated feature is up to date, and the dot stays all the same.
    Features,
}

/// The dots of the font.
#[derive(Default)]
pub struct Dots {
    known: Option<Rc<Known>>,
    dotted: HashMap<Arc<str>, bool>,
    /// What `font.features.softDotted` says.
    letters: Option<Value>,
}

impl Dots {
    fn refresh(&mut self, known: &Rc<Known>) {
        if !self.known.as_ref().is_some_and(|k| Rc::ptr_eq(k, known)) {
            *self = Dots { known: Some(Rc::clone(known)), ..Dots::default() };
        }
    }

    /// The first letter of `shape` that is drawn with a dot under a mark above.
    pub fn kept(&mut self, shape: &Shape, known: &Rc<Known>, cx: &PlaceCx<'_>) -> Option<Arc<str>> {
        self.refresh(known);
        let doc = &cx.view.doc;
        let master = doc.weights.get(doc.start)?.nearest()?;
        let mut drawn = |name: &Arc<str>| {
            *self.dotted.entry(Arc::clone(name)).or_insert_with(|| {
                let glyph = known.font.glyph(name);
                glyph.is_some_and(|g| has_dot(&Drawn::of(&known.font, g, master).outline))
            })
        };
        shape.under_marks(known).find(|name| drawn(name)).cloned()
    }

    fn cure(&mut self, letter: &str, known: &Rc<Known>, cx: &mut PlaceCx<'_>) -> Cure {
        self.refresh(known);
        let said = self.letters.get_or_insert_with(|| cx.query("font.features.softDotted", &json!({})).unwrap_or_default());
        let letters = said.get("letters").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let text = |value: &Value, name: &str| value.get(name).and_then(Value::as_str).map(str::to_string);
        let of = |name: &str| letters.iter().find(|l| l.get("glyph").and_then(Value::as_str) == Some(name));
        let own = of(letter).or_else(|| of(known.data.split_suffix(letter).0));
        if let Some(lacks) = own.and_then(|l| l.get("lacks")).filter(|l| !l.is_null()) {
            return Cure::Lacks(text(lacks, "name").unwrap_or_default(), text(lacks, "unicode").map(|c| format!("U+{c}")));
        }
        // An empty form of any letter keeps the feature from being made: the letter would vanish.
        if let Some(form) = own.into_iter().chain(letters).find_map(|l| text(l, "undrawn")) {
            return Cure::Undrawn(form.as_str().into());
        }
        if own.is_some() && said.get("repair").and_then(Value::as_bool) == Some(true) { Cure::Press } else { Cure::Features }
    }
}

impl Marks {
    /// Says that a letter of `line` keeps its dot under a mark above, with the next step. `true` when that is the press that
    /// takes off all dots: the mark may have its place on the letter without the dot.
    pub(super) fn keeps_dot(
        &mut self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        known: &Rc<Known>,
        (line, shape): (&LineText, &Shape),
        words: &MarksWords,
    ) -> bool {
        if !matches!(shape.state, State::Sits | State::Loose) {
            return false;
        }
        let Some(letter) = self.sheet.keeps_dot(line, shape, known, cx) else { return false };
        let cure = self.sheet.dots.cure(&letter, known, cx);
        let button = match &cure {
            Cure::Press => &words.take_dots,
            Cure::Lacks(..) => &words.add_letters,
            Cure::Undrawn(_) => &words.draw,
            Cure::Features => &words.to_features,
        };
        let mut pressed = false;
        inset(ui, gap::L, |ui| {
            fact(ui, Icon::Warning, words.keeps_dot.as_str(), &self.name(known, &letter, cx));
            match &cure {
                Cure::Lacks(name, code) => fact(ui, Icon::Warning, name, code.as_deref().unwrap_or_default()),
                Cure::Undrawn(name) => fact(ui, Icon::Warning, words.not_drawn.as_str(), name),
                Cure::Press | Cure::Features => {}
            }
            pressed = kit::button(ui, button.as_str(), true, true).clicked();
        });
        let press = cure == Cure::Press;
        if pressed {
            self.finish(cx);
            match cure {
                Cure::Press => cx.run("font.features.takeDotsOff", json!({})),
                Cure::Lacks(..) => cx.go(crate::places::glyphs::DEF.id, Value::Null),
                Cure::Undrawn(name) => cx.open_in_edit(Seen::letter(&name)),
                Cure::Features => cx.go(crate::places::features::DEF.id, Value::Null),
            }
        }
        press
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft::behavior::kurbo::Rect;

    #[test]
    fn a_dot_stands_over_the_rest_and_is_lower_than_it() {
        let outline = |boxes: &[(f64, f64)]| {
            let rects = boxes.iter().map(|(from, to)| Rect::new(0.0, *from, 80.0, *to).to_path(0.1));
            BezPath::from_vec(rects.flat_map(|p| p.elements().to_vec()).collect())
        };
        let (stem, dot, below) = ((0.0, 500.0), (600.0, 700.0), (-200.0, -100.0));
        for (name, boxes, expected) in [
            ("nothing", vec![], false),
            ("a letter without a dot", vec![stem], false),
            ("i", vec![stem, dot], true),
            ("i, the dot drawn first", vec![dot, stem], true),
            ("i with a stroke through it", vec![stem, (200.0, 260.0), dot], true),
            ("i with a dot below", vec![below, stem, dot], true),
            ("the same without its dot", vec![below, stem], false),
            ("a dot that touches", vec![stem, (450.0, 700.0)], false),
            ("a dot of two parts", vec![stem, dot, (620.0, 680.0)], true),
        ] {
            assert_eq!(has_dot(&outline(&boxes)), expected, "{name}");
        }
    }
}
