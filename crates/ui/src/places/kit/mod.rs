//! The controls every place is made of (`docs/ui-places.md`).
//!
//! They take their colours and sizes from [`crate::places::tokens`] and their words from the caller. Each one tells
//! egui what it is and what it is called, which is how assistive technology and the control channel find it.
//!
//! Typed text is craft's own field ([`field`]), so focus, input methods and the edit menu work as in the rest of the
//! app; menus are craft's too. What is painted here is what craft has no part for in this look: segments on a track,
//! icon buttons without a frame, sections that fold under a plain title, the slider with its two letters, chips of
//! letters.

pub mod chip;
pub mod controls;
pub mod field;
pub mod icon;
pub mod panel;
pub mod sign;
pub mod text;
pub mod way;

pub use chip::{Chip, chip, chips, chips_out};
pub use controls::{button, dot, icon_button, nav_button, pick, pick_width, row, segments, size_slider, switch, switch_told, tip, title};
pub use field::{Typed, after_tab, end_typing, find, menu_left, picked, typed, typed_number, typing_ended};
pub use icon::Icon;
pub use sign::{badge, badge_size, mark, mark_width, sign};
pub use text::{lay, lay_line, lay_lines, number, say, tell_cut, write_line};
pub use way::{Way, from_end, from_start};

use egui::{Id, Rect, Response, Role, Sense, Ui, UiBuilder, WidgetInfo};

/// A place to press in `rect`, called `name`.
pub fn press(ui: &Ui, rect: Rect, id: Id, name: &str, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// [`press`] for something that is on or off.
pub fn press_on(ui: &Ui, rect: Rect, id: Id, name: &str, enabled: bool, on: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, name));
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// A part of the window with a layout of its own: what `add` draws stays inside `rect`. `layout` is written for a window
/// that reads from the left; in one that reads from the right it is turned ([`way::layout`]).
pub fn part<R>(ui: &mut Ui, rect: Rect, name: impl std::hash::Hash + std::fmt::Debug, layout: egui::Layout, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(way::layout(layout)).id_salt(name));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child.spacing_mut().item_spacing = egui::Vec2::ZERO;
    add(&mut child)
}

fn keeper() -> egui::Id {
    egui::Id::unique("places.keeps keys")
}

/// The list `id` has the keyboard and keeps it after a key it used; a button gives it back to the canvas.
pub fn keep_keys(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.insert_temp(keeper(), id));
}

/// Whether `id` is the list that last called [`keep_keys`].
pub fn keeps_keys(ctx: &egui::Context, id: egui::Id) -> bool {
    ctx.data(|d| d.get_temp::<egui::Id>(keeper())) == Some(id)
}

/// Scroll bars of `ui` without a track: on light paper the theme's track is darker than the handle on it.
pub fn bare_scroll(ui: &mut Ui) {
    ui.visuals_mut().extreme_bg_color = egui::Color32::TRANSPARENT;
}
