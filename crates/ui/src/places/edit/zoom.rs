//! The zoom of the canvas in percent, and Fit Glyph, Fit Line and Fit All Lines, in the row at the bottom of the window. The
//! same three end the list of the field.

use craft::ui::runtime::env::Env;
use egui::{Rect, Ui, pos2, vec2};

use super::eye::ZOOM;
use super::hand::ZoomBarWords;
use super::{Edit, EditWords};
use crate::places::kit::panel::{IconButton, Number};
use crate::places::kit::{Icon, Way};
use crate::places::shared::turned;
use crate::places::tokens::{part, size};
use crate::places::{Place as _, PlaceCx};

const COMMON: [f64; 6] = [25.0, 50.0, 100.0, 200.0, 400.0, 800.0];
/// The width of the field.
const WIDE: f32 = 84.0;

impl Edit {
    /// The field and the buttons. At 100 % a line has the size its label says.
    pub(super) fn zoom_field(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<EditWords>();
        let names = Env::of(ui).words::<ZoomBarWords>();
        let rows = [names.fit_glyph.as_str(), names.fit_line.as_str(), names.fit_all.as_str()];
        let high = part::slot().min(ui.available_height());
        let field = ui.allocate_space(vec2(size::line(WIDE), high)).1;
        let way = Way::of(field);
        let now = self.canvas.eye.zoom * 100.0;
        let number = Number::new(words.zoom_field.as_str(), Some(now)).unit("%").decimals(0).common(&COMMON).more(&rows);
        let (turn, mut fit) = number.range(*ZOOM.start() * 100.0..=*ZOOM.end() * 100.0).show_more(ui, field);
        if let Some(to) = turn.and_then(|turn| turned::value(ui, cx.slot.with("zoom from"), now, turn)) {
            self.canvas.zoom_by(to / now);
            ui.ctx().request_repaint();
        }
        let views = self.canvas.fits();
        let signs = [(Icon::FitGlyph, "Ctrl 0"), (Icon::FitLine, ""), (Icon::FitAll, "Ctrl Shift 0")];
        let mut left = field.right() + part::M;
        for (nth, (((sign, key), name), view)) in signs.into_iter().zip(rows).zip(&views).enumerate() {
            let button = Rect::from_min_size(pos2(left, field.top()), vec2(high, high));
            if IconButton::new(sign, name).key(key).off(view.is_none()).show(ui, way.rect(button)).clicked() {
                fit = Some(nth);
            }
            left = button.right();
        }
        left += part::M;
        let (alone, off) = (self.canvas.is_alone(), self.one_glyph().is_none());
        for (sign, name, one) in [(Icon::ViewLines, &words.lines, false), (Icon::ViewOne, &words.one_glyph, true)] {
            let button = Rect::from_min_size(pos2(left, field.top()), vec2(high, high));
            if IconButton::new(sign, name.as_str()).on(alone == one).off(off).show(ui, way.rect(button)).clicked() && alone != one {
                // Of an empty line there is none to show.
                let _ = self.show_one_glyph(one, cx);
                ui.ctx().request_repaint();
                return;
            }
            left = button.right();
        }
        match (fit, views) {
            (Some(0), [Some(_), ..]) => self.canvas.fit_glyph(false),
            (Some(1), [_, Some(eye), _]) | (Some(2), [.., Some(eye)]) => self.canvas.frame(eye),
            _ => return,
        }
        self.canvas.looks_elsewhere();
        ui.ctx().request_repaint();
    }
}
