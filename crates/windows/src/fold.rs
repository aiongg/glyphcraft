//! The heading of a group that folds.

use egui::{Sense, Ui, vec2};
use glyphcraft_kit::{Look, gap, icons, size};

/// `true` when it was clicked.
pub(crate) fn fold(ui: &mut Ui, words: &str, open: bool) -> bool {
    let look = Look::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, words));
    let arrow = if open { "chevron-down" } else { "chevron-right" };
    icons::paint(ui.painter(), egui::pos2(rect.left() + size::ICON / 2.0, rect.center().y), arrow, 12.0, look.icon);
    let text = rect.with_min_x(rect.left() + size::ICON + gap::S);
    glyphcraft_kit::controls::words(ui, text, words, look.quiet);
    response.clicked()
}
