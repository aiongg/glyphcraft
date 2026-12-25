//! Adding a weight, and the button beside the views of one glyph and of a word that makes a style of the weight one holds.

use std::rc::Rc;

use egui::Ui;

use super::add::{self, Sides, Which};
use super::family::Family;
use super::{Weights, WeightsWords, fill, names};
use crate::places::PlaceCx;
use crate::places::edit::space::links::{self, Entered};
use crate::places::follow::Then;
use crate::places::kit;
use crate::places::shared::line::Side;

/// What the question that adds a weight is called.
pub(super) const ADDED: &str = "added";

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
        let held = self.row_at(cx);
        if cx.view.doc.font.axes.is_empty() || cx.view.doc.weights.get(held).is_none_or(|w| w.drawn.is_some()) {
            return;
        }
        let family = self.family(cx);
        let Some((name, adding)) = add::here(&cx.view.doc, &family, held) else { return };
        let tip = names::row(&name, |name| fill(words.add_step.as_str(), "name", name));
        if kit::button(ui, words.make_style.as_str(), false, true).on_hover_text(tip).clicked() {
            self.finish(cx);
            cx.edit(adding.command);
        }
    }

    /// Adds the weight `which`, and goes there.
    pub(super) fn add(&mut self, cx: &mut PlaceCx<'_>, which: (Which, Sides)) {
        let (plan, adding) = match add::ready(&cx.view, which, self.row_at(cx), &self.stems, &cx.app.tongue) {
            Some(Ok(ready)) => ready,
            Some(Err(why)) => return cx.say(why),
            None => return,
        };
        self.finish(cx);
        let words = cx.app.tongue.words::<WeightsWords>();
        self.begun = plan.style.map(|_| fill(words.drawn_now.as_str(), "name", &plan.name));
        cx.run_then(ADDED, adding.command, Then::Hold(adding.step));
    }
}
