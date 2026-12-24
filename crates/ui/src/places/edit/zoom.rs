//! The zoom of the canvas in percent and Fit Glyph, in the row at the bottom of the window.

use craft::ui::runtime::env::Env;
use egui::{Rect, Ui, pos2, vec2};

use super::eye::ZOOM;
use super::{Edit, EditWords, letter_area};
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{IconButton, Number};
use crate::places::shared::turned;
use crate::places::tokens::{part, size};

const COMMON: [f64; 6] = [25.0, 50.0, 100.0, 200.0, 400.0, 800.0];
/// The width of the field.
const WIDE: f32 = 84.0;

impl Edit {
    /// The field and the button. At 100 % a line has the size its label says.
    pub(super) fn zoom_field(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>) {
        let words = Env::of(ui).words::<EditWords>();
        let high = part::slot().min(ui.available_height());
        let field = ui.allocate_space(vec2(size::line(WIDE), high)).1;
        let now = self.canvas.eye.zoom * 100.0;
        let number = Number::new(words.zoom_field.as_str(), Some(now)).unit("%").decimals(0).common(&COMMON);
        let turn = number.range(*ZOOM.start() * 100.0..=*ZOOM.end() * 100.0).show(ui, field);
        if let Some(to) = turn.and_then(|turn| turned::value(ui, cx.slot.with("zoom from"), now, turn)) {
            let about = self.canvas.zoom_at();
            self.canvas.eye.grow(to / now, about);
            ui.ctx().request_repaint();
        }
        let button = Rect::from_min_size(pos2(field.right() + part::M, field.top()), vec2(high, high));
        let area = self.canvas.held().map(|(line, letter)| letter_area(line, letter));
        let fits = IconButton::new(Icon::FitGlyph, words.fit_glyph.as_str()).key("Ctrl 0").off(area.is_none()).show(ui, button).clicked();
        if fits && let Some(eye) = area.and_then(|area| self.canvas.filled(area, f64::INFINITY)) {
            self.canvas.eye = eye;
            ui.ctx().request_repaint();
        }
    }
}
