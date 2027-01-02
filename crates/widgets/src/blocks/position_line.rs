//! A place on an axis, set by dragging: a gray dot for each master, a small line for each other style, and the place
//! itself as a dot in color with a letter above it. An axis goes from the left to the right in every language, and so do the arrows.

use egui::{Key, Painter, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::fresh;
use glyphcraft_kit::{Look, Now, own, several, size};

use super::stop;

const HEIGHT: f32 = 56.0;
const LINE: f32 = 44.0;
/// How near the pointer has to be, in points, for a dragged place to catch on a master, a style or a round number.
const CATCH: f32 = 7.0;
const SIDE: f32 = 14.0;
const LETTER: egui::Vec2 = egui::vec2(48.0, 40.0);

/// Where a number stands on a line that is not even, and back. `to` must grow with the number.
pub struct Spread<'a> {
    pub to: &'a dyn Fn(f64) -> f64,
    pub back: &'a dyn Fn(f64) -> f64,
}

pub struct PositionLine<'a> {
    /// The name of the axis.
    pub name: &'a str,
    pub low: f64,
    pub high: f64,
    pub dots: &'a [f64],
    pub ticks: &'a [f64],
    /// The place, or those of the chosen ones.
    pub now: Now,
    pub letter: &'a dyn Fn(&Painter, Rect),
    /// `None` for an even line.
    pub spread: Option<Spread<'a>>,
}

impl PositionLine<'_> {
    /// Gives the new place, a whole number, once a drag ends, after a click, or after an arrow key.
    pub fn show(self, ui: &mut Ui, width: f32) -> Option<f64> {
        let (whole, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click_and_drag());
        let at = self.now.one();
        let said = match (at, self.now.several()) {
            (Some(at), _) => format!("{}: {at:.0}", self.name),
            (None, Some(several)) => several::hint(own(self.name), several, 0, ""),
            (None, None) => self.name.to_owned(),
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &said));
        let look = Look::of(ui);
        let (left, right) = (whole.left() + SIDE, (whole.right() - SIDE).max(whole.left() + SIDE));
        let to = |value: f64| self.spread.as_ref().map_or(value, |spread| (spread.to)(value));
        let back = |value: f64| self.spread.as_ref().map_or(value, |spread| (spread.back)(value));
        let low = to(self.low);
        let span = to(self.high) - low;
        let x = |value: f64| {
            let part = if span > 0.0 { ((to(value) - low) / span) as f32 } else { 0.0 };
            left + (right - left) * part.clamp(0.0, 1.0)
        };
        // ⌘ takes the number under the pointer as it is.
        let free = ui.input(|input| input.modifiers.command);
        let value_at = |pointer: f32| {
            let part = f64::from(((pointer - left) / (right - left).max(1.0)).clamp(0.0, 1.0));
            let value = back(low + span * part).round();
            if free {
                return value;
            }
            let near = |other: &f64| (x(*other) - pointer).abs();
            let held = self.dots.iter().chain(self.ticks).filter(|other| near(other) <= CATCH).min_by(|a, b| near(a).total_cmp(&near(b)));
            let round = [100.0, 50.0, 10.0].into_iter().map(|step| (value / step).round() * step);
            let mut round = round.filter(|other| (self.low..=self.high).contains(other) && near(other) <= CATCH / 2.0);
            held.copied().or_else(|| round.next()).unwrap_or(value)
        };
        let id = ui.scope_id().with(("position", self.name));
        let keys = stop(ui, id, whole);
        let dragged = id.with("dragged");
        let mut asked = None;
        if span > 0.0 {
            let pointer = response.interact_pointer_pos().map(|pointer| value_at(pointer.x));
            if response.dragged()
                && let Some(value) = pointer
            {
                ui.data_mut(|data| data.insert_temp(dragged, value));
            }
            if response.drag_stopped() {
                asked = ui.data_mut(|data| data.remove_temp::<f64>(dragged));
                keys.take(ui, false);
            } else if response.clicked() {
                asked = pointer;
                keys.take(ui, false);
            }
            if keys.has && fresh(ui) {
                let (less, more) = ui.input(|input| (input.key_pressed(Key::ArrowLeft), input.key_pressed(Key::ArrowRight)));
                if let Some(at) = at.filter(|_| less || more) {
                    asked = Some(at.round() + if more { 1.0 } else { -1.0 });
                }
            }
        }
        let line = whole.top() + LINE;
        let stroke = egui::Stroke::new(1.0, look.pale);
        ui.painter().hline(left..=right, line, stroke);
        for &tick in self.ticks {
            ui.painter().vline(x(tick), line - 4.5..=line + 4.5, stroke);
        }
        for &dot in self.dots {
            ui.painter().circle_filled(pos2(x(dot), line), 4.0, look.pale);
        }
        let shown = ui.data(|data| data.get_temp::<f64>(dragged)).or(at);
        if let Some(at) = shown {
            let middle = pos2(x(at), line);
            ui.painter().circle_filled(middle, 5.5, look.hand);
            if keys.ring {
                ui.painter().circle_stroke(middle, 9.0, egui::Stroke::new(2.0, look.hand));
            }
            let place = Rect::from_min_size(pos2(middle.x - LETTER.x / 2.0, line - size::ICON / 2.0 - LETTER.y), LETTER);
            (self.letter)(ui.painter(), place);
        }
        asked.filter(|value| Some(*value) != at && fresh(ui))
    }
}
