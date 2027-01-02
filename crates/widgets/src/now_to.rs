//! A number to change, beside what it is now: a picture, the number of now, an arrow.

use egui::{Align2, FontId, Rect, Sense, Ui, vec2};
use glyphcraft_kit::tongue::Label;
use glyphcraft_kit::{Look, Way, icons, size};

/// The picture before a number, with what it is under the pointer. Its place, so that the number can be dragged there.
pub fn sign<'l>(ui: &mut Ui, icon: &str, tip: impl Into<Label<'l>>, enabled: bool) -> Rect {
    let (place, response) = ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
    let look = Look::of(ui);
    let ink = if enabled { look.icon } else { look.quiet.gamma_multiply(0.6) };
    icons::paint(ui.painter(), place.center(), icon, size::ICON, ink);
    response.on_hover_text(tip.into().shown());
    place
}

/// The number of now, and the arrow to the field with the one that is wanted.
pub fn now_to(ui: &mut Ui, now: Option<f64>) {
    let look = Look::of(ui);
    let (place, _) = ui.allocate_exact_size(vec2(2.0 * size::ICON, size::control()), Sense::hover());
    let words = now.map_or_else(|| "\u{2014}".to_owned(), |now| format!("{now}"));
    let way = Way::of(place);
    ui.painter().text(way.pos(place.left_center()), way.anchor(Align2::LEFT_CENTER), words, FontId::proportional(size::WORDS), look.quiet);
    let (arrow, _) = ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
    icons::paint(ui.painter(), arrow.center(), "becomes", size::ICON, look.quiet);
}
