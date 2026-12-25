//! Any place on the axis: a slider with the drawings on it, the number of the place, and making it a style.

use std::rc::Rc;

use craft::ui::runtime::env::WordSet as _;
use egui::{Rect, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};

use super::axis::{APART, Axis};
use super::edit::batch;
use super::{Show, Weights, WeightsWords, add, names, step_name};
use crate::places::PlaceCx;
use crate::places::edit::space::links::{self, Entered};
use crate::places::kit::{self, number};
use crate::places::shared::line::Side;
use crate::places::shared::stand::Stand;
use crate::places::tokens::{Look, size};

/// The room of the slider, wide and narrow.
const TRACK: [f32; 2] = [220.0, 120.0];

/// A track from `low` to `high` with `marks` on it. Returns where it was pulled to.
/// It is a track of an axis, which runs from the left in every language.
fn slider(ui: &mut Ui, name: &str, now: f64, (low, high): (f64, f64), marks: impl Iterator<Item = f64>, width: f32) -> Option<f64> {
    let look = &Look::of(ui);
    let rect = ui.allocate_space(vec2(width, size::control())).1;
    let response = ui.interact(rect, ui.scope_id().with(("place", name)), Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::slider(true, now, name));
    let (from, to) = (rect.left() + 8.0, rect.right() - 8.0);
    let y = rect.center().y;
    let x = |v: f64| from + (to - from) * ((v - low) / (high - low)).clamp(0.0, 1.0) as f32;
    ui.painter().rect_filled(Rect::from_min_max(pos2(from, y - 1.5), pos2(to, y + 1.5)), 2.0, look.track);
    for v in marks {
        ui.painter().circle_filled(pos2(x(v), y), 4.0, look.dot_drawn);
    }
    let on = response.hovered() || response.dragged();
    ui.painter().circle(pos2(x(now), y), 7.0, look.paper, Stroke::new(2.0, if on { look.hold } else { look.quiet }));
    let at = response.interact_pointer_pos().filter(|_| response.dragged() || response.clicked())?;
    let part = f64::from(((at.x - from) / (to - from).max(1.0)).clamp(0.0, 1.0));
    Some((low + (high - low) * part).round())
}

impl Weights {
    /// The place one looks at, while the view asks for one.
    pub(super) fn place_shown(&self) -> Option<f64> {
        self.place.filter(|_| self.show == Show::Between)
    }

    pub(super) fn place_controls(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let Some(axis) = Axis::of(&cx.view.doc).filter(|a| a.high - a.low > APART) else { return };
        let now = self.place.unwrap_or((axis.low + axis.high) / 2.0).clamp(axis.low, axis.high);
        self.place = Some(now);
        let [wide, narrow] = TRACK;
        let track = if ui.available_width() > 560.0 { wide } else { narrow };
        let marks = axis.drawn.iter().map(|(v, _)| *v);
        if let Some(v) = slider(ui, words.place.as_str(), now, (axis.low, axis.high), marks, track) {
            self.place = Some(v.clamp(axis.low, axis.high));
        }
        let field = ui.allocate_space(vec2(60.0, size::control())).1;
        let text = number(axis.shown(now).round());
        let typed = kit::typed(ui, field, cx.slot.with("weights place"), words.place_number.as_str(), &text, "", false);
        if let Some(text) = typed.entered {
            match links::read(&text, Side::Left, |_| None) {
                Some(Entered::Value(v)) => self.place = Some(axis.design(v).clamp(axis.low, axis.high)),
                _ => cx.say(words.no_number.as_str()),
            }
        }
        let doc = Rc::clone(&cx.view.doc);
        let free = doc.weights.iter().all(|w| (axis.value(w) - now).abs() >= APART);
        if kit::button(ui, words.make_style.as_str(), false, free).clicked() {
            let class = axis.shown(now).round().clamp(1.0, 1000.0);
            let name = names::suggest(&doc.font, class);
            let mut steps = add::of_drawings(&doc.font);
            steps.extend(add::named_style(&doc.font, &name, add::places(&doc.font, &axis.weight(now).location), class));
            self.finish(cx);
            self.hold_next = Some(now);
            cx.edit(batch(&step_name(WeightsWords::english().add_step.as_str(), "name", &name), steps));
        }
    }

    /// Holds the weight that was asked for once the row has it.
    pub(super) fn hold_asked(&mut self, cx: &mut PlaceCx<'_>) {
        let Some((v, axis)) = self.hold_next.zip(Axis::of(&cx.view.doc)) else { return };
        let found = cx.view.doc.weights.iter().find(|w| (axis.value(w) - v).abs() < APART).map(Stand::of);
        if let Some(to) = found {
            self.hold_next = None;
            self.lists.follow = true;
            cx.move_to(to);
        }
    }
}
