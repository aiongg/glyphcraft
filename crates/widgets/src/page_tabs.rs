//! The pages of a window or a panel: their names in the middle of a row, the chosen one on gray. One of several values is
//! chosen with [`crate::blocks::Tabs`] instead.

use egui::{Align2, FontId, Sense, Ui, vec2};
use glyphcraft_kit::controls::idle_keys;
use glyphcraft_kit::{Look, gap, size};

/// Gives the place of the page that is pressed.
pub fn page_tabs(ui: &mut Ui, names: &[&str], now: usize) -> Option<usize> {
    let look = Look::of(ui);
    let font = FontId::proportional(size::WORDS);
    let mut widths: Vec<f32> =
        names.iter().map(|name| ui.painter().layout_no_wrap((*name).to_owned(), font.clone(), look.text).size().x.ceil() + 2.0 * gap::M).collect();
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
    let whole = |widths: &[f32]| widths.iter().sum::<f32>() + gap::XS * widths.len().saturating_sub(1) as f32;
    if whole(&widths) > row.width() {
        // A narrow panel.
        widths.iter_mut().for_each(|width| *width -= 2.0 * (gap::M - gap::S));
    }
    let all = whole(&widths);
    let mut left = (row.center().x - all / 2.0).round();
    let mut pressed = None;
    for (at, (name, width)) in names.iter().zip(widths).enumerate() {
        let place = egui::Rect::from_min_size(egui::pos2(left, row.top()), vec2(width, size::CONTROL));
        left += width + gap::XS;
        let tab = ui.interact(place, ui.scope_id().with(("page", at)), Sense::click());
        tab.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, at == now, *name));
        let (ground, ink) = match at == now {
            true => (look.chosen, look.text),
            false if tab.hovered() || tab.has_focus() => (look.hover, look.text),
            false => (egui::Color32::TRANSPARENT, look.text),
        };
        ui.painter().rect_filled(place, size::RADIUS, ground);
        ui.painter().text(place.center(), Align2::CENTER_CENTER, *name, font.clone(), ink);
        if at == now && tab.has_focus() {
            idle_keys(ui, tab.id);
        }
        if tab.clicked() {
            pressed = Some(at);
        }
    }
    pressed
}
