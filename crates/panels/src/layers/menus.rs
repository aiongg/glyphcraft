//! The menus of a right click on the rows of Layers (21.2.16).

use egui::Response;
use glyphcraft_kit::controls::fresh;
use glyphcraft_kit::engine::cmd::layers_rows::ColorEntry;
use glyphcraft_kit::engine::model::Layer;
use glyphcraft_kit::menu::{context_menu, menu_check, menu_line, menu_row, submenu};
use glyphcraft_kit::{Cx, Ui, json};
use glyphcraft_widgets::acting::{any, chosen};
use glyphcraft_widgets::shape_menu;

use super::editor::Editor;
use super::tree::{Key, Line, Sort, What};
use super::{Here, Layers, act};

/// The menu of a master, which is about the selected glyphs when there are several.
pub(super) fn master(ui: &mut Ui, cx: &Cx<'_>, here: Option<&Here<'_>>, on: &Response, master: &str) {
    let many = here.map_or_else(|| any(cx), |_| chosen(cx).len() > 1);
    if !many && here.is_none_or(|here| here.layer(master).is_none()) {
        return;
    }
    let several = cx.font().is_some_and(|font| font.masters.len() > 1);
    let there = many || here.is_some_and(|here| here.layer(here.master).is_some());
    context_menu(ui, on, "Row in Layers", |ui| {
        let glyphs = || if many { chosen(cx).to_vec() } else { here.map(|here| here.glyph.name.clone()).into_iter().collect() };
        if menu_row(ui, "Copy to This Master", there && cx.master() != Some(master)) {
            cx.run("edit.copyLayerToLayer", json!({"glyphs": glyphs(), "from": master, "to": cx.master(), "whole": true}));
        }
        for (label, width) in [("Calculate from Other Masters", false), ("Calculate Width from Other Masters", true)] {
            if menu_row(ui, label, several) {
                act::calculate(cx, json!({"glyphs": glyphs(), "layer": master}), width, false);
            }
        }
    });
}

/// The menu of a row of the open letter.
pub(super) fn row(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>, on: &Response) {
    let current = line.place() == Some(here.place());
    match (&line.key, &line.what) {
        (Key::Layer(id), What::Master(..)) => master(ui, cx, Some(here), on, id),
        (Key::Background(_), _) | (_, What::Drawing(_, Sort::Background)) => context_menu(ui, on, "Row in Layers", |ui| {
            if menu_row(ui, "Delete", true) {
                act::delete_row(panel, cx, here, line);
            }
        }),
        (Key::Layer(_), What::Drawing(layer, sort)) => drawing(panel, ui, cx, here, line, (layer, *sort), on),
        (Key::Shape(_, index), _) if current => shape(panel, ui, cx, on, shape_menu::What::Shape(*index)),
        (Key::Attached(_, index), _) if current && !here.background => shape(panel, ui, cx, on, shape_menu::What::Attachment(*index)),
        (Key::Picture(_), _) if current && !here.background => shape(panel, ui, cx, on, shape_menu::What::Picture),
        (Key::Set(range), _) if !range.is_empty() => changed(panel, ui, cx, here, line, on),
        (Key::Axis(_), _) => changed(panel, ui, cx, here, line, on),
        _ => {}
    }
}

fn shape(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, on: &Response, what: shape_menu::What) {
    // The right click selects what it is on.
    panel.own |= on.secondary_clicked() && fresh(ui);
    panel.menu.show(ui, cx, on, what);
}

/// The menu of what has only numbers to change: an alternate shape and an axis.
fn changed(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>, on: &Response) {
    context_menu(ui, on, "Row in Layers", |ui| {
        if menu_row(ui, "Change", true) {
            panel.editor = Editor::range_of(here, line).or_else(|| Editor::of(here, line));
        }
        if menu_row(ui, "Delete", true) {
            act::delete_row(panel, cx, here, line);
        }
    });
}

fn drawing(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>, (layer, sort): (&Layer, Sort), on: &Response) {
    let glyph = &here.glyph.name;
    context_menu(ui, on, "Row in Layers", |ui| {
        if sort == Sort::Version {
            if menu_row(ui, "Use as Master", true) {
                act::use_as_master(cx, here, &layer.id);
            }
            if menu_row(ui, "Rename", true) {
                panel.editor = Editor::of(here, line);
            }
        }
        if sort == Sort::Between && menu_row(ui, "Change", true) {
            panel.editor = Editor::of(here, line);
        }
        if act::can_calculate(here, sort) {
            for (label, width) in [("Calculate Again", false), ("Calculate Width Again", true)] {
                if menu_row(ui, label, true) {
                    act::calculate(cx, json!({"glyph": glyph, "layer": layer.id}), width, sort == Sort::Version);
                }
            }
        }
        // The end of an axis is changed in the row of the axis.
        if sort != Sort::Axis {
            submenu(ui, "Kind", |ui| kinds(panel, ui, cx, here, layer));
        }
        menu_line(ui);
        if menu_row(ui, "Delete", true) {
            act::delete_row(panel, cx, here, line);
        }
    });
}

/// What a drawing is, with a check mark; a click on a kind it has takes it away. The numbers of a new one are typed at the foot.
fn kinds(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, layer: &Layer) {
    let glyph = &here.glyph.name;
    let axes = !here.font.axes.is_empty();
    let (between, alternate) = (!layer.info.attrs.coordinates.is_empty(), !layer.info.attrs.axis_rules.is_empty());
    let color = here.row(&layer.id).and_then(|row| row.color.as_ref());
    let label = match color {
        Some(ColorEntry::Palette { .. }) => "Color Palette",
        Some(ColorEntry::IColor { .. }) => "iColor",
        Some(ColorEntry::Svg { .. }) => "SVG",
        Some(ColorEntry::Full { .. }) | None => "Color",
    };
    // A master has one color drawing.
    let taken = here.glyph.layers.iter().any(|other| other.id != layer.id && other.master == layer.master && other.info.attrs.full_color);
    let own = || json!({"glyph": glyph, "layer": layer.id});
    if (axes || between) && menu_check(ui, "Between Masters", Some(between)) {
        if between {
            cx.run("layers.clearIntermediate", own());
        } else {
            panel.editor = Some(Editor::between(here, Some(&layer.id)));
        }
    }
    if (axes || alternate) && menu_check(ui, "Alternate Shape", Some(alternate)) {
        if alternate {
            cx.run("layers.clearAlternate", own());
        } else {
            panel.editor = Some(Editor::alternate(here, vec![layer.id.clone()]));
        }
    }
    if (color.is_some() || !taken) && menu_check(ui, label, Some(color.is_some())) {
        cx.run(if color.is_some() { "layers.clearColor" } else { "layer.convertToColor" }, own());
    }
}
