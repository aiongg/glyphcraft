//! The zoom of the canvas in percent and Fit Glyph, at the lower left of the paper.

use craft::ui::runtime::env::Env;
use egui::{Align, Layout, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

use super::eye::ZOOM;
use super::{Edit, EditWords, letter_area};
use crate::places::PlaceCx;
use crate::places::kit::controls::shortcut;
use crate::places::kit::panel::Number;
use crate::places::kit::text::beside;
use crate::places::kit::{self, Icon};
use crate::places::shared::turned;
use crate::places::tokens::{Look, gap, size};

const COMMON: [f64; 6] = [25.0, 50.0, 100.0, 200.0, 400.0, 800.0];
/// The width of the field.
const WIDE: f32 = 84.0;

impl Edit {
    /// The field and the button. At 100 % a line has the size its label says.
    pub(super) fn zoom_field(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>) {
        let (desk, look) = (self.canvas.desk(), Look::of(ui));
        let words = Env::of(ui).words::<EditWords>();
        let (wide, high) = (size::line(WIDE), size::icon_button());
        let room = vec2(wide + gap::XS + high, high);
        let ground = Rect::from_min_size(pos2(desk.left() + gap::S, desk.bottom() - gap::S - room.y), room).expand(gap::XS / 2.0);
        if !desk.contains_rect(ground) {
            return;
        }
        // Panels that stand over the canvas cover its left.
        let ground = beside(ui.ctx(), cx.slot, ground);
        self.canvas.labelled.push(ground);
        ui.painter().rect(ground, look.radius, look.frame, Stroke::new(1.0, look.split), StrokeKind::Inside);
        let inside = ground.shrink(gap::XS / 2.0);
        let field = Rect::from_min_size(inside.min, vec2(wide, inside.height()));
        let now = self.canvas.eye.zoom * 100.0;
        let number = Number::new(words.zoom_field.as_str(), Some(now)).unit("%").decimals(0).common(&COMMON);
        let number = number.range(*ZOOM.start() * 100.0..=*ZOOM.end() * 100.0).quiet(look.text);
        let turn = kit::part(ui, field, "zoom", Layout::left_to_right(Align::Center), |ui| number.show(ui, field));
        if let Some(to) = turn.and_then(|turn| turned::value(ui, cx.slot.with("zoom from"), now, turn)) {
            let about = self.canvas.zoom_at();
            self.canvas.eye.grow(to / now, about);
            ui.ctx().request_repaint();
        }
        let button = Rect::from_min_max(pos2(field.right() + gap::XS, inside.top()), inside.max);
        let area = self.canvas.held().map(|(line, letter)| letter_area(line, letter));
        let fits = kit::part(ui, button, "fit glyph", Layout::left_to_right(Align::Center), |ui| {
            let keys = shortcut(ui.ctx(), "Ctrl 0");
            kit::icon_button(ui, Icon::FitGlyph, words.fit_glyph.as_str(), &keys, None, area.is_some()).clicked()
        });
        if fits && let Some(eye) = area.and_then(|area| self.canvas.filled(area, f64::INFINITY)) {
            self.canvas.eye = eye;
            ui.ctx().request_repaint();
        }
    }
}
