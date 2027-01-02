//! The pages of a window or a panel: their names in the middle of a row, the chosen one on gray. One of several values is
//! chosen with [`crate::blocks::Tabs`] instead.

use egui::{Align2, FontId, Sense, Ui, vec2};
use glyphcraft_kit::controls::idle_keys;
use glyphcraft_kit::tongue::{t, told};
use glyphcraft_kit::way::Way;
use glyphcraft_kit::{Look, gap, size};

/// Gives the place of the page that is pressed.
pub fn page_tabs(ui: &mut Ui, names: &[&'static str], now: usize) -> Option<usize> {
    page_tabs_but(ui, names, now, &[])
}

/// [`page_tabs`] with some that can't be opened: their places, each with the hint that says why, in English.
pub fn page_tabs_but(ui: &mut Ui, names: &[&'static str], now: usize, off: &[(usize, &str)]) -> Option<usize> {
    let look = Look::of(ui);
    let names: Vec<&str> = names.iter().map(|name| t(name)).collect();
    let font = FontId::proportional(size::WORDS);
    let mut widths: Vec<f32> =
        names.iter().map(|name| ui.painter().layout_no_wrap((*name).to_owned(), font.clone(), look.text).size().x.ceil() + 2.0 * gap::m()).collect();
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    let whole = |widths: &[f32]| widths.iter().sum::<f32>() + gap::xs() * widths.len().saturating_sub(1) as f32;
    if whole(&widths) > row.width() {
        // A narrow panel.
        widths.iter_mut().for_each(|width| *width -= 2.0 * (gap::m() - gap::s()));
    }
    let all = whole(&widths);
    let way = Way::of(row);
    let mut left = (row.center().x - all / 2.0).round();
    let mut pressed = None;
    for (at, (name, width)) in names.iter().zip(widths).enumerate() {
        let place = way.rect(egui::Rect::from_min_size(egui::pos2(left, row.top()), vec2(width, size::control())));
        left += width + gap::xs();
        let why = off.iter().find(|(gray, _)| *gray == at).map(|(_, why)| *why);
        let tab = ui.interact(place, ui.scope_id().with(("page", at)), if why.is_some() { Sense::hover() } else { Sense::click() });
        tab.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, why.is_none(), at == now, *name));
        if let Some(why) = why {
            ui.painter().text(place.center(), Align2::CENTER_CENTER, *name, font.clone(), look.quiet.gamma_multiply(0.6));
            tab.on_hover_text(told(why));
            continue;
        }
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
