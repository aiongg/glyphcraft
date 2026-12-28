//! The foot of Layers: why the selected shape doesn't match, the fields of what is being made or changed, and the buttons.

use egui::{Align, Layout, vec2};
use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::menu::{menu_button, menu_check, menu_line, menu_row};
use glyphcraft_kit::{Cx, Look, Ui, gap, message, size};

use super::editor::{self, Editor};
use super::tree::Sort;
use super::{Here, Layers, act};

pub(super) fn show(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: Option<&Here<'_>>) {
    let look = Look::of(ui);
    let top = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), top + 0.5, look.rule());
    if let Some(reason) = &panel.reason {
        ui.add_space(gap::XS);
        message::under(ui, gap::S, reason, look.text);
    }
    if let Some(here) = here {
        fields(panel, ui, cx, here);
        if let Some(layer) = here.layer(here.open).filter(|layer| layer.is_background_layer()) {
            ui.horizontal_top(|ui| {
                ui.add_space(gap::S);
                ui.vertical(|ui| {
                    // The same margin on both sides as the rows above.
                    ui.set_max_width((ui.available_width() - gap::S).max(0.0));
                    ui.spacing_mut().item_spacing.y = gap::XS;
                    panel.source.show(ui, cx, &here.glyph.name, layer);
                });
            });
        }
        message::refused(ui, cx, &editor::field_of(here), gap::S);
    }
    ui.allocate_ui_with_layout(vec2(ui.available_width(), size::FOOT), Layout::right_to_left(Align::Center), |ui| {
        ui.add_space(gap::XS);
        let deletes = here.is_some_and(|here| act::deletion(panel, cx, here).is_some());
        if icon_button(ui, "minus", "Delete", deletes)
            && let Some(here) = here
        {
            act::delete(panel, cx, here);
        }
        let drawn = here.is_some_and(|here| here.layer(here.master).is_some());
        menu_button(ui, "plus", "Add", drawn, |ui| {
            if let Some(here) = here {
                add(panel, ui, cx, here);
            }
        });
        if icon_button(ui, "version", "Keep Version", drawn)
            && let Some(here) = here
        {
            act::keep(cx, here, ui.input(|input| input.modifiers.alt));
        }
        menu_button(ui, "filter", "Filter", here.is_some(), |ui| filter(panel, ui));
    });
}

fn fields(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>) {
    let Some(editor) = panel.editor.as_mut().filter(|editor| editor.at_foot()) else { return };
    let mut done = None;
    ui.add_space(gap::XS);
    ui.horizontal_top(|ui| {
        ui.add_space(gap::S);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = gap::XS;
            done = editor.show(ui, here);
        });
    });
    if done == Some(true)
        && let Some(editor) = panel.editor.take()
    {
        editor.apply(cx, here);
    }
    if done == Some(false) {
        panel.editor = None;
    }
}

fn add(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>) {
    let axes = !here.font.axes.is_empty();
    if menu_row(ui, "Background", !act::in_empty_background(here)) {
        act::add_background(cx, here, false);
    }
    if menu_row(ui, "Background from File\u{2026}", true) {
        act::background_from_file(cx, here, ui.input(|input| input.modifiers.alt));
    }
    if menu_row(ui, "Background for All Masters", true) {
        act::add_background(cx, here, true);
    }
    // A master has one color drawing: each shape in it has its own color.
    let colored = here.drawings(Sort::Color).any(|layer| layer.master == here.master && layer.info.attrs.full_color);
    if menu_row(ui, "Color", !colored) {
        act::add_color(cx, here);
    }
    menu_line(ui);
    if menu_row(ui, "Intermediate Layer", axes) {
        panel.editor = Some(Editor::between(here, None));
    }
    if menu_row(ui, "Alternate Shape", axes) {
        panel.editor = Some(Editor::alternate(here, Vec::new()));
    }
    if here.part() && menu_row(ui, "Axis Layer", true) {
        panel.editor = Some(Editor::Axis { axis: None, name: String::new(), min: 0.0, max: 100.0 });
    }
}

fn filter(panel: &mut Layers, ui: &mut Ui) {
    let filter = &mut panel.filter;
    for (label, on) in [("Shapes", &mut filter.shapes), ("Anchors", &mut filter.anchors), ("Background and Versions", &mut filter.apart)] {
        if menu_check(ui, label, Some(*on)) {
            *on = !*on;
        }
    }
    menu_line(ui);
    for (label, on) in [("Only This Master", &mut filter.this_master), ("Hide Empty Layers", &mut filter.no_empty)] {
        if menu_check(ui, label, Some(*on)) {
            *on = !*on;
        }
    }
}
