//! The rows of the masters: each with an eye, and under it the drawings of the glyph that belong to it.

use egui::{Align2, FontId, Rect, pos2, vec2};
use glyphcraft_kit::controls::{list_row, rename_field, words, words_in};
use glyphcraft_kit::engine::cmd::layers_rows::{ColorEntry, LayerRow};
use glyphcraft_kit::menu::{context_menu, menu_check, menu_line, menu_row, submenu};
use glyphcraft_kit::{Cx, Look, Ui, gap, icons, size};
use glyphcraft_widgets::acting::{any, chosen};

use super::editor::Editor;
use super::{Act, Here, Layers, Target, row_icon};
use crate::picture;

/// How far a drawing stands to the right of its master.
const INDENT: f32 = 14.0;

pub(super) fn show(ui: &mut Ui, cx: &Cx<'_>, here: Option<&Here<'_>>, panel: &mut Layers, acts: &mut Vec<Act>) {
    let Some(font) = cx.font() else { return };
    let several = font.masters.len() > 1;
    let many = several_glyphs(cx, here);
    for master in font.masters.iter() {
        let own = here.and_then(|here| here.layer(&master.id));
        let chosen =
            cx.master() == Some(&master.id) && here.is_none_or(|here| here.open == here.master) && !matches!(panel.picked, Some(Target::Axis(_)));
        let (rect, response) = list_row(ui, &master.id, chosen, picture::ROW);
        let look = Look::of(ui);
        if own.is_some() {
            if here.is_some_and(|here| here.open == master.id) {
                // The drawing one works in is the letter itself.
                let at = pos2(rect.left() + size::ICON / 2.0, rect.center().y);
                icons::paint(ui.painter(), at, "eye", size::ICON, look.text);
            } else {
                eye(ui, rect, &master.id, cx.desk.compared.contains(&master.id), acts);
            }
        }
        let colour = if cx.master() == Some(&master.id) { look.text } else { look.quiet };
        let mut left = rect.left() + size::ICON + gap::S;
        if let Some((doc, here)) = cx.doc().zip(here).filter(|_| own.is_some()) {
            let square = picture::frame(ui, rect.with_min_x(left));
            cx.letters.paint_in(ui.painter(), doc, &here.glyph.name, &master.id, square, look.ink);
            left = square.right() + gap::S;
        }
        words(ui, rect.with_min_x(left), &master.name, colour);
        if response.clicked() {
            acts.push(Act::Master(master.id.clone()));
        }
        if own.is_some() || many {
            let there = many || here.is_some_and(|here| here.layer(here.master).is_some());
            context_menu(ui, &response, "Row in Layers", |ui| {
                if menu_row(ui, "Copy to This Master", there && cx.master() != Some(&master.id)) {
                    acts.push(Act::CopyHere(master.id.clone()));
                }
                if menu_row(ui, "Calculate from Other Masters", several) {
                    acts.push(Act::Calculate { layer: master.id.clone(), width: false, version: false });
                }
                if menu_row(ui, "Calculate Width from Other Masters", several) {
                    acts.push(Act::Calculate { layer: master.id.clone(), width: true, version: false });
                }
            });
        }
        let Some(here) = here else { continue };
        for row in here.rows.iter().filter(|row| row.master == master.id && !row.is_master()) {
            drawing(ui, cx, here, row, panel, acts);
        }
        if let Some(editor) = panel.editor.as_mut().filter(|editor| editor.is_new() && master.id == here.master) {
            editor.show(ui, here, acts);
        }
    }
    if let Some(here) = here {
        axes(ui, here, panel, acts);
    }
}

/// Whether the rows of the masters are about the glyphs that are selected, and not about the one in hand alone.
pub(super) fn several_glyphs(cx: &Cx<'_>, here: Option<&Here<'_>>) -> bool {
    match here {
        Some(_) => chosen(cx).len() > 1,
        None => any(cx),
    }
}

/// The eye at the left of a row.
fn eye(ui: &mut Ui, row: Rect, layer: &str, on: bool, acts: &mut Vec<Act>) {
    let look = Look::of(ui);
    let rect = Rect::from_min_size(pos2(row.left(), row.top()), vec2(size::ICON, row.height()));
    let (icon, colour) = if on { ("eye", look.text) } else { ("eye-off", look.quiet.gamma_multiply(0.45)) };
    let tip = if on { "Stop showing behind the letter" } else { "Show behind the letter" };
    if row_icon(ui, rect, layer, icon, tip, colour) {
        acts.push(Act::Eye(layer.to_owned(), !on));
    }
}

/// The end of a component's axis that a drawing is for, such as `Width 100`.
fn end_of(here: &Here<'_>, row: &LayerRow) -> Option<String> {
    let poles = &here.layer(&row.id)?.info.attrs.smart_poles;
    let ends = poles.iter().filter_map(|pole| {
        let axis = here.glyph.info.parts.iter().find(|part| part.name == pole.property)?;
        Some(format!("{} {}", axis.name, if pole.top { axis.top_value } else { axis.bottom_value }))
    });
    Some(ends.collect::<Vec<_>>().join(", ")).filter(|ends| !ends.is_empty())
}

/// What a drawing's row says: its place, its range and its color, as far as it has them, else its name.
fn name_of(row: &LayerRow) -> String {
    let color = row.color.as_ref().map(|color| match color {
        ColorEntry::Svg { .. } => "SVG",
        ColorEntry::Palette { label, .. } | ColorEntry::Full { label } | ColorEntry::IColor { label, .. } => label.as_str(),
    });
    let said: Vec<&str> = [row.brace.as_deref(), row.bracket.as_deref(), color].into_iter().flatten().collect();
    match said.as_slice() {
        [] if row.name.trim().is_empty() => "No Name".to_owned(),
        [] => row.name.clone(),
        said => said.join(" "),
    }
}

fn drawing(ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, row: &LayerRow, panel: &mut Layers, acts: &mut Vec<Act>) {
    let target = Target::Layer(row.id.clone());
    // Where a tab shows the letter the open drawing is marked, else the row that was clicked.
    let chosen = here.open == row.id || (here.open == here.master && panel.picked.as_ref() == Some(&target));
    let (rect, response) = list_row(ui, &row.id, chosen, picture::ROW);
    let look = Look::of(ui);
    let inside = rect.with_min_x(rect.left() + INDENT);
    if here.open == row.id {
        let at = pos2(inside.left() + size::ICON / 2.0, inside.center().y);
        icons::paint(ui.painter(), at, "eye", size::ICON, look.text);
    } else {
        eye(ui, inside, &row.id, row.visible, acts);
    }
    let mut text = inside.with_min_x(inside.left() + size::ICON + gap::S);
    if let Some(layer) = here.layer(&row.id) {
        let square = picture::frame(ui, text);
        if !picture::paint_color(ui, cx, square, here.font.units_per_em, here.glyph, layer) {
            picture::paint_glyph(ui, cx, square, layer.width, &here.glyph.name, &layer.id, look.ink);
        }
        text = text.with_min_x(square.right() + gap::S);
    }
    let end = end_of(here, row);
    let renaming = matches!(&panel.editor, Some(Editor::Name { layer, .. }) if *layer == row.id);
    if renaming {
        if let Some(Editor::Name { name, .. }) = &mut panel.editor
            && let Some(keep) = rename_field(ui, text, name)
        {
            acts.push(Act::Done(keep));
        }
    } else {
        words(ui, text, &end.clone().unwrap_or_else(|| name_of(row)), look.text);
    }
    if response.clicked() {
        acts.push(Act::Open(row.id.clone(), row.master.clone()));
    }
    // A version has a name to change, the others their numbers; the end of an axis is changed in the row of the axis.
    let version = row.is_backup() && row.color.is_none() && end.is_none();
    let rename = || Editor::Name { layer: row.id.clone(), name: row.name.clone() };
    let change = || {
        if row.brace.is_some() {
            Some(Editor::between(here, Some(&row.id)))
        } else if row.bracket.is_some() {
            Some(Editor::switch(here, Some(&row.id)))
        } else {
            None
        }
    };
    if response.double_clicked()
        && !renaming
        && let Some(editor) = if version { Some(rename()) } else { change() }
    {
        acts.push(Act::Edit(editor));
    }
    context_menu(ui, &response, "Row in Layers", |ui| {
        if version {
            if menu_row(ui, "Use as Master", true) {
                acts.push(Act::UseAsMaster(row.id.clone()));
            }
            if menu_row(ui, "Rename", true) {
                acts.push(Act::Edit(rename()));
            }
        } else if (row.brace.is_some() || row.bracket.is_some())
            && menu_row(ui, "Change", true)
            && let Some(editor) = change()
        {
            acts.push(Act::Edit(editor));
        }
        if end.is_none() && (version || row.brace.is_some() || row.bracket.is_some()) {
            for (label, width) in [("Calculate Again", false), ("Calculate Width Again", true)] {
                if menu_row(ui, label, here.font.masters.len() > 1) {
                    acts.push(Act::Calculate { layer: row.id.clone(), width, version });
                }
            }
        }
        if end.is_none() {
            submenu(ui, "Kind", |ui| kinds(ui, here, row, acts));
        }
        menu_line(ui);
        if menu_row(ui, "Delete", true) {
            acts.push(Act::Delete(target.clone()));
        }
    });
    if let Some(editor) = panel.editor.as_mut().filter(|editor| editor.changes(&row.id)) {
        editor.show(ui, here, acts);
    }
}

/// What the drawing of a row is, each with a check mark. A kind that is on is taken away; the fields for a new place or range open
/// under the row.
fn kinds(ui: &mut Ui, here: &Here<'_>, row: &LayerRow, acts: &mut Vec<Act>) {
    let axes = !here.font.axes.is_empty();
    let color = match row.color {
        Some(ColorEntry::Palette { .. }) => "Color Palette",
        Some(ColorEntry::IColor { .. }) => "iColor",
        Some(ColorEntry::Svg { .. }) => "SVG",
        Some(ColorEntry::Full { .. }) | None => "Color",
    };
    let colored = row.color.is_some();
    // A master has one color drawing.
    let taken =
        here.rows.iter().any(|other| other.id != row.id && other.master == row.master && matches!(other.color, Some(ColorEntry::Full { .. })));
    if (axes || row.brace.is_some()) && menu_check(ui, "Between Masters", Some(row.brace.is_some())) {
        acts.push(match row.brace {
            Some(_) => Act::Plain(row.id.clone(), "layers.clearIntermediate"),
            None => Act::Edit(Editor::between(here, Some(&row.id))),
        });
    }
    if (axes || row.bracket.is_some()) && menu_check(ui, "Switch Shape", Some(row.bracket.is_some())) {
        acts.push(match row.bracket {
            Some(_) => Act::Plain(row.id.clone(), "layers.clearAlternate"),
            None => Act::Edit(Editor::switch(here, Some(&row.id))),
        });
    }
    if (colored || !taken) && menu_check(ui, color, Some(colored)) {
        acts.push(Act::Color(row.id.clone(), !colored));
    }
}

/// The axes of a glyph that is used as a component.
fn axes(ui: &mut Ui, here: &Here<'_>, panel: &mut Layers, acts: &mut Vec<Act>) {
    for part in &here.glyph.info.parts {
        let target = Target::Axis(part.name.clone());
        let chosen = panel.picked.as_ref() == Some(&target);
        let (rect, response) = list_row(ui, ("axis", &part.name), chosen, size::CONTROL);
        let look = Look::of(ui);
        let inside = rect.with_min_x(rect.left() + size::ICON + gap::S);
        words(ui, inside, &part.name, look.text);
        let range = format!("{} – {}", part.bottom_value, part.top_value);
        words_in(ui, inside, &range, FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
        if response.clicked() {
            acts.push(Act::Pick(target.clone()));
        }
        let edit = || Editor::Axis { axis: Some(part.name.clone()), name: part.name.clone(), min: part.bottom_value, max: part.top_value };
        if response.double_clicked() {
            acts.push(Act::Edit(edit()));
        }
        context_menu(ui, &response, "Row in Layers", |ui| {
            if menu_row(ui, "Change", true) {
                acts.push(Act::Edit(edit()));
            }
            if menu_row(ui, "Delete", true) {
                acts.push(Act::Delete(target.clone()));
            }
        });
        if let Some(editor) = panel.editor.as_mut().filter(|editor| matches!(editor, Editor::Axis { axis: Some(axis), .. } if *axis == part.name)) {
            editor.show(ui, here, acts);
        }
    }
}
