//! Which letter of a pair something is for: A and V, the one in question in bold.

use egui::{Align2, Rect, Role, Sense, Ui, WidgetInfo};
use glyphcraft_kit::controls::{Face, words_as_in};
use glyphcraft_kit::{Look, size};

use super::wide;

/// The mark at the left of `place`, for the first or the `second` glyph of a pair.
pub(super) fn side_mark(ui: &Ui, place: Rect, second: bool) {
    let look = Look::of(ui);
    let mut left = place.left();
    for (at, letter) in ["A", "V"].into_iter().enumerate() {
        let (face, ink) = if (at == 1) == second { (Face::Bold, look.text) } else { (Face::Plain, look.pale) };
        words_as_in(ui, place.with_min_x(left), letter, face, size::TITLE, ink, Align2::LEFT_CENTER);
        left += wide(ui, letter, face, size::TITLE);
    }
    let name = if second { "Right glyph of a pair" } else { "Left glyph of a pair" };
    let mark = place.with_max_x(left);
    let response = ui.interact(mark, ui.scope_id().with(("side", place.left() as i32, place.top() as i32)), Sense::HOVER);
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, name));
    response.on_hover_text(name);
}
