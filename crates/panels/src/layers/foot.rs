//! The foot of Layers: why the selected shape doesn't match, the fields of what is being made or changed, and the buttons.

use egui::{Align, Layout, vec2};
use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::menu::{menu_button, menu_button_on, menu_check, menu_line, menu_row, menu_row_why};
use glyphcraft_kit::{Cx, Look, Ui, gap, message, size, way};

use super::editor::{self, Editor};
use super::tree::{Filter, Sort};
use super::{Here, Layers, act};

pub(super) fn show(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: Option<&Here<'_>>) {
    let look = Look::of(ui);
    let top = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), top + 0.5, look.rule());
    if let Some(reason) = &panel.reason {
        ui.add_space(gap::xs());
        message::under(ui, gap::s(), reason, look.text);
    }
    if let Some(here) = here {
        fields(panel, ui, cx, here);
        message::refused(ui, cx, &editor::field_of(here), gap::s());
    }
    ui.allocate_ui_with_layout(vec2(ui.available_width(), size::foot()), way::from_end(Align::Center), |ui| {
        ui.add_space(gap::xs());
        let deletes = here.is_some_and(|here| act::deletion(panel, cx, here).is_some());
        let tip = here.filter(|_| !deletes).map_or("Delete", |here| act::why_not(panel, here));
        if icon_button(ui, "minus", tip, deletes)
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
        if here.is_some() {
            let hides = panel.filter != Filter::default();
            menu_button_on(ui, "filter", "Filter", hides, |ui| filter(panel, ui));
        } else {
            menu_button(ui, "filter", "Filter", false, |_| {});
        }
    });
}

fn fields(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>) {
    // What was entered in the frame before: the form closes unless it was refused.
    let now = ui.ctx().cumulative_frame_nr();
    if panel.entered.is_some_and(|frame| frame < now) {
        panel.entered = None;
        if cx.stand.refused.as_ref().is_none_or(|refused| refused.field != editor::field_of(here)) {
            panel.editor = None;
        }
    }
    let Some(editor) = panel.editor.as_mut().filter(|editor| editor.at_foot()) else { return };
    let mut done = None;
    ui.add_space(gap::xs());
    ui.horizontal_top(|ui| {
        ui.add_space(gap::s());
        ui.with_layout(way::layout(Layout::top_down(Align::Min)), |ui| {
            ui.spacing_mut().item_spacing.y = gap::xs();
            done = editor.show(ui, here);
        });
    });
    if done == Some(true) && panel.entered.is_none() && glyphcraft_kit::controls::fresh(ui) {
        editor.clone().apply(cx, here);
        panel.entered = Some(now);
        ui.ctx().request_repaint();
    }
    if done == Some(false) {
        panel.editor = None;
    }
}

pub(super) fn add(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>) {
    let axes = !here.font.axes.is_empty();
    if menu_row(ui, "Background", !act::in_empty_background(here)) {
        act::add_background(cx, here);
    }
    // A master has one color drawing: each shape in it has its own color.
    let colored = here.drawings(Sort::Color).any(|layer| layer.master == here.master && layer.info.attrs.full_color);
    if menu_row_why(ui, "Color", !colored, "This master has its color drawing. Give each shape its own color.") {
        act::add_color(cx, here);
    }
    menu_line(ui);
    if menu_row(ui, "Intermediate Layer", axes) {
        panel.editor = Some(Editor::between(here, None));
    }
    if menu_row(ui, "Alternate Shape", axes) {
        panel.editor = Some(Editor::alternate(here, Vec::new()));
    }
    if menu_row(ui, "Axis Layer", true) {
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
