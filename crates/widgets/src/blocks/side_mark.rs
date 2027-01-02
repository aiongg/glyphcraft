//! Which letter of a pair something is for: A and V, the one in question in bold.

use egui::{Align2, Rect, Role, Sense, Ui, WidgetInfo, vec2};
use glyphcraft_kit::controls::{Face, words_as_in};
use glyphcraft_kit::tongue::{Label, own, t};
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Look, gap, size};

use super::wide;

/// The two letters, each with its look and its width, the one in question in bold.
fn letters(ui: &Ui, second: bool) -> [(&'static str, Face, egui::Color32, f32); 2] {
    let look = Look::of(ui);
    [("A", !second), ("V", second)].map(|(letter, meant)| {
        let (face, ink) = if meant { (Face::Bold, look.text) } else { (Face::Plain, look.pale) };
        (letter, face, ink, wide(ui, letter, face, size::TITLE))
    })
}

/// A and V from `left` on. A stays left of V in every language.
fn side_by_side(ui: &Ui, place: Rect, mut left: f32, second: bool) {
    for (letter, face, ink, width) in letters(ui, second) {
        way::as_it_is(|| words_as_in(ui, place.with_min_x(left), own(letter), face, size::TITLE, ink, Align2::LEFT_CENTER));
        left += width;
    }
}

/// The mark at the start of `place`, for the first or the `second` glyph of a pair.
pub(super) fn side_mark(ui: &Ui, place: Rect, second: bool) {
    let width: f32 = letters(ui, second).iter().map(|(.., width)| width).sum();
    let mark = Way::of(place).rect(place.with_max_x(place.left() + width));
    side_by_side(ui, place, mark.left(), second);
    let name = if second { t("Right glyph of a pair") } else { t("Left glyph of a pair") };
    let response = ui.interact(mark, ui.scope_id().with(("side", place.left() as i32, place.top() as i32)), Sense::HOVER);
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, name));
    response.on_hover_text(name);
}

/// The mark in the middle of `rect`.
fn pair(ui: &Ui, rect: Rect, second: bool) {
    let width: f32 = letters(ui, second).iter().map(|(.., width)| width).sum();
    side_by_side(ui, rect, rect.center().x - width / 2.0, second);
}

/// A switch for kerning groups, as wide as a button that is only an icon; `name` names it.
pub fn groups_toggle<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, on: bool) -> bool {
    let (look, name) = (Look::of(ui), name.into());
    let (rect, response) = ui.allocate_exact_size(vec2(size::control(), size::control()), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name.shown()));
    if on || response.hovered() {
        ui.painter().rect_filled(rect, size::RADIUS, if on { look.chosen } else { look.hover });
    }
    if response.has_focus() {
        ui.painter().rect_stroke(rect, size::RADIUS, egui::Stroke::new(2.0, look.hold), egui::StrokeKind::Inside);
    }
    pair(ui, rect, false);
    response.on_hover_text(name.shown()).clicked()
}

/// The mark for columns: A above V, the one in question in bold.
fn stacked(ui: &Ui, rect: Rect, second: bool) {
    let look = Look::of(ui);
    for (at, letter) in [false, true].into_iter().zip(["A", "V"]) {
        let (face, ink) = if at == second { (Face::Bold, look.text) } else { (Face::Plain, look.pale) };
        let y = rect.center().y + if at { 5.5 } else { -5.5 };
        let width = wide(ui, letter, face, size::SMALL);
        let place = Rect::from_min_size(egui::pos2(rect.center().x - width / 2.0, y - 6.0), vec2(width, 12.0));
        words_as_in(ui, place, own(letter), face, size::SMALL, ink, Align2::LEFT_CENTER);
    }
}

/// The marks as a switch: which letter of a pair what is shown is for. 0 and 1 are the first and the second of a line; with
/// `columns`, 2 and 3 are those of a column, the upper and the lower. Gives the one picked.
pub fn side_switch(ui: &mut Ui, now: usize, columns: bool) -> Option<usize> {
    let look = Look::of(ui);
    let mut picked = None;
    let names = [t("Left glyph of a pair"), t("Right glyph of a pair"), t("Top glyph of a pair"), t("Bottom glyph of a pair")];
    // The switch of the left glyph stays left of the other one where the row goes from the right.
    let order = if way::from_right() { [1, 0, 2, 3] } else { [0, 1, 2, 3] };
    for own in order.into_iter().take(if columns { 4 } else { 2 }) {
        let Some(name) = names.get(own).copied() else { continue };
        if own == 2 {
            ui.add_space(gap::s());
        }
        let (rect, response) = ui.allocate_exact_size(vec2(if own < 2 { 44.0 } else { 30.0 }, size::control() + gap::xs()), Sense::click());
        let on = own == now;
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
        if on || response.hovered() {
            ui.painter().rect_filled(rect, size::RADIUS, if on { look.chosen } else { look.hover });
        }
        if response.has_focus() {
            ui.painter().rect_stroke(rect, size::RADIUS, egui::Stroke::new(2.0, look.hold), egui::StrokeKind::Inside);
        }
        if own < 2 {
            pair(ui, rect, own == 1);
        } else {
            stacked(ui, rect, own == 3);
        }
        if response.on_hover_text(name).clicked() && !on {
            picked = Some(own);
        }
    }
    picked
}
