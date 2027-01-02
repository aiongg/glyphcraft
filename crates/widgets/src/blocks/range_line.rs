//! The range of an axis: a bar from its lowest to its highest number, with a ring at the default. It is read, not set.

use egui::{Align2, FontId, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::{Look, fill, gap, size};

use crate::fields::trimmed;

const HEIGHT: f32 = 34.0;

/// `name` is that of the axis. `by_ratio` spaces the line by the ratio of the numbers, as for optical sizes; it needs `low` above 0.
pub fn range_line(ui: &mut Ui, name: &str, width: f32, low: f64, default: f64, high: f64, by_ratio: bool) {
    let (whole, response) = ui.allocate_exact_size(vec2(width, size::row(HEIGHT)), Sense::hover());
    let [from, to, by_default] = [low, high, default].map(|number| trimmed(number, 1));
    let words = fill!("{name}: {from} to {to}, default {by_default}", name, from, to, by_default);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words.shown()));
    let look = Look::of(ui);
    let (left, right) = (whole.left() + gap::m(), (whole.right() - gap::m()).max(whole.left() + gap::m()));
    let line = whole.top() + 10.0;
    let part = match (by_ratio && low > 0.0, high > low) {
        (_, false) => 0.0,
        (true, true) => (default / low).ln() / (high / low).ln(),
        (false, true) => (default - low) / (high - low),
    };
    let part = part.clamp(0.0, 1.0) as f32;
    let middle = left + (right - left) * part;
    ui.painter().hline(left..=right, line, egui::Stroke::new(3.0, look.hand));
    for end in [left, right] {
        ui.painter().rect_filled(Rect::from_center_size(pos2(end, line), vec2(5.0, 14.0)), 2.0, look.hand);
    }
    ui.painter().circle(pos2(middle, line), 5.0, look.paper, egui::Stroke::new(2.0, look.hand));
    let number = |x: f32, value: f64| {
        ui.painter().text(pos2(x, line + 9.0), Align2::CENTER_TOP, trimmed(value, 1), FontId::proportional(size::WORDS - 1.0), look.quiet);
    };
    number(left, low);
    number(right, high);
    // At an end, the number of the end says it.
    if (middle - left).min(right - middle) > 24.0 {
        number(middle, default);
    }
}
