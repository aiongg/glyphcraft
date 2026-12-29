//! Which letter of a pair something is for: A and V, the one in question in bold.

use egui::{Align2, Rect, Role, Sense, Ui, WidgetInfo, vec2};
use glyphcraft_kit::controls::{Face, words_as_in};
use glyphcraft_kit::{Look, gap, size};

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

/// The mark in the middle of `rect`.
fn pair(ui: &Ui, rect: Rect, second: bool) {
    let look = Look::of(ui);
    let face = |at: bool| if at == second { (Face::Bold, look.text) } else { (Face::Plain, look.pale) };
    let widths = [wide(ui, "A", face(false).0, size::TITLE), wide(ui, "V", face(true).0, size::TITLE)];
    let mut left = rect.center().x - (widths[0] + widths[1]) / 2.0;
    for (letter, (width, at)) in ["A", "V"].into_iter().zip(widths.into_iter().zip([false, true])) {
        let (face, ink) = face(at);
        words_as_in(ui, rect.with_min_x(left), letter, face, size::TITLE, ink, Align2::LEFT_CENTER);
        left += width;
    }
}

/// A switch for kerning groups, as wide as a button that is only an icon; `name` names it.
pub fn groups_toggle(ui: &mut Ui, name: &str, on: bool) -> bool {
    let look = Look::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(size::CONTROL, size::CONTROL), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    if on || response.hovered() {
        ui.painter().rect_filled(rect, size::RADIUS, if on { look.chosen } else { look.hover });
    }
    if response.has_focus() {
        ui.painter().rect_stroke(rect, size::RADIUS, egui::Stroke::new(2.0, look.hold), egui::StrokeKind::Inside);
    }
    pair(ui, rect, false);
    response.on_hover_text(name).clicked()
}

/// The two marks as a switch: which letter of a pair what is shown is for, the `second` or the first. Gives the one picked.
pub fn side_switch(ui: &mut Ui, second: bool) -> Option<bool> {
    let look = Look::of(ui);
    let mut picked = None;
    for own in [false, true] {
        let (rect, response) = ui.allocate_exact_size(vec2(44.0, size::CONTROL + gap::XS), Sense::click());
        let on = own == second;
        let name = if own { "Right glyph of a pair" } else { "Left glyph of a pair" };
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
        if on || response.hovered() {
            ui.painter().rect_filled(rect, size::RADIUS, if on { look.chosen } else { look.hover });
        }
        if response.has_focus() {
            ui.painter().rect_stroke(rect, size::RADIUS, egui::Stroke::new(2.0, look.hold), egui::StrokeKind::Inside);
        }
        pair(ui, rect, own);
        if response.on_hover_text(name).clicked() && !on {
            picked = Some(own);
        }
    }
    picked
}
