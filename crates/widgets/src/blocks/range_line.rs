//! The range of an axis: a bar from its lowest to its highest number, with a ring at the default. It is read, not set.

use egui::{Align2, FontId, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::{Look, gap, size};

use crate::fields::trimmed;

const HEIGHT: f32 = 34.0;

pub fn range_line(ui: &mut Ui, name: &str, width: f32, low: f64, default: f64, high: f64) {
    let (whole, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
    let words = format!("{name}: {} to {}, default {}", trimmed(low, 1), trimmed(high, 1), trimmed(default, 1));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words.clone()));
    let look = Look::of(ui);
    let (left, right) = (whole.left() + gap::M, (whole.right() - gap::M).max(whole.left() + gap::M));
    let line = whole.top() + 10.0;
    let part = if high > low { ((default - low) / (high - low)).clamp(0.0, 1.0) as f32 } else { 0.0 };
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
