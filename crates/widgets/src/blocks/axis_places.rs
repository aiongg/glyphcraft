//! The places of an axis on a line: a dot for each with a letter above and a number below, and small lines for other places.

use egui::{Align2, FontId, Painter, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::{Look, fill, gap, size};

const HEIGHT: f32 = 96.0;
/// The room left and right of the line, for the letter and the number at its ends.
const SIDE: f32 = 30.0;
const LETTER: egui::Vec2 = egui::vec2(60.0, 56.0);
const LINE: f32 = 66.0;

/// A dot. `at` is its part of the line, 0 to 1.
pub struct AxisPlace {
    pub at: f32,
    pub number: String,
}

/// `letter` draws the letter of a dot in its place. The line runs from the left in every language.
pub fn axis_places(ui: &mut Ui, places: &[AxisPlace], ticks: &[f32], letter: &dyn Fn(&Painter, usize, Rect)) {
    let (whole, response) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let numbers: Vec<&str> = places.iter().map(|place| place.number.as_str()).collect();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, fill!("Masters at {places}", places = numbers.join(", ")).shown()));
    let look = Look::of(ui);
    let (left, right) = (whole.left() + SIDE, (whole.right() - SIDE).max(whole.left() + SIDE));
    let x = |at: f32| left + (right - left) * at.clamp(0.0, 1.0);
    let line = whole.top() + LINE;
    let stroke = egui::Stroke::new(1.5, look.pale);
    ui.painter().hline(left..=right, line, stroke);
    for &tick in ticks {
        ui.painter().vline(x(tick), line - 4.0..=line + 5.0, stroke);
    }
    for (at, place) in places.iter().enumerate() {
        let middle = x(place.at);
        letter(ui.painter(), at, Rect::from_min_size(pos2(middle - LETTER.x / 2.0, whole.top()), LETTER));
        // Small and gray: these can't be dragged.
        ui.painter().circle_filled(pos2(middle, line), 3.5, look.quiet);
        let below = pos2(middle, line + gap::m());
        ui.painter().text(below, Align2::CENTER_TOP, &place.number, FontId::proportional(size::WORDS), look.quiet);
    }
}
