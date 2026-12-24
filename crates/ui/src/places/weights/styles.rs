//! Adding a weight, and the button beside the views of one glyph and of a word that makes a style of the weight one holds.

use std::rc::Rc;

use egui::Ui;

use super::add::{self, Sides, Which};
use super::family::Family;
use super::{Weights, WeightsWords, fill};
use crate::places::PlaceCx;
use crate::places::edit::space::links::{self, Entered};
use crate::places::kit;
use crate::places::shared::line::Side;

/// What the question that adds a weight is called.
pub(super) const ADDED: &str = "added";
/// The room of a field for a number at the end of a line.
pub(super) const FIELD: f32 = 76.0;

pub fn typed_number(text: &str) -> Option<f64> {
    match links::read(text, Side::Left, |_| None) {
        Some(Entered::Value(v)) if v.is_finite() => Some(v),
        _ => None,
    }
}

impl Weights {
    pub(super) fn family(&mut self, cx: &PlaceCx<'_>) -> Rc<Family> {
        self.family.of(&cx.view.doc)
    }

    /// The button that makes a style of the calculated weight one holds, where the row has one without: beside the only
    /// drawing of another width.
    pub(super) fn style_here(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let held = cx.focus.weight;
        if cx.view.doc.font.axes.is_empty() || cx.view.doc.weights.get(held).is_none_or(|w| w.drawn.is_some()) {
            return;
        }
        let family = self.family(cx);
        let Some((name, command)) = add::here(&cx.view.doc, &family, held, words) else { return };
        let tip = fill(words.add_step.as_str(), "name", &name);
        if kit::button(ui, words.make_style.as_str(), false, true).on_hover_text(tip).clicked() {
            self.finish(cx);
            cx.edit(command);
        }
    }

    /// Adds the weight `which`, and holds it once it is there.
    pub(super) fn add(&mut self, cx: &mut PlaceCx<'_>, which: (Which, Sides), words: &WeightsWords) {
        let (plan, command) = match add::ready(&cx.view, which, cx.focus.weight, &self.stems, words) {
            Some(Ok(ready)) => ready,
            Some(Err(why)) => return cx.say(why),
            None => return,
        };
        self.finish(cx);
        self.hold_next = Some(plan.at);
        cx.ask(ADDED, "command.batch", command.params);
    }
}
