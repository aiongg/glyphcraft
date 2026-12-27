//! The rows of the menu bar that act on the Glyphs view and its selected glyphs.

use glyphcraft_kit::engine::model::{Font, Shape};
use glyphcraft_kit::{Cx, RowDef, RowState, json};

/// The glyphs a row or menu acts on: the selected ones in the Glyphs view, else the open letter of the tab.
pub(crate) fn targets(cx: &Cx<'_>) -> Vec<String> {
    let Some(font) = cx.font() else { return Vec::new() };
    match cx.tab() {
        None => cx.stand.picked.iter().filter(|name| font.glyph(name).is_some()).cloned().collect(),
        Some(tab) => tab.open_letter().filter(|name| font.glyph(name).is_some()).map(str::to_owned).into_iter().collect(),
    }
}

/// Every glyph that has one of `names` as a component.
pub(crate) fn users<'a>(font: &'a Font, names: &'a [String]) -> impl Iterator<Item = &'a str> {
    let uses = move |shape: &Shape| matches!(shape, Shape::Component(component) if names.contains(&component.glyph));
    font.glyphs.iter().filter(move |glyph| glyph.layers.iter().any(|layer| layer.shapes.iter().any(uses))).map(|glyph| glyph.name.as_str())
}

/// Removes the glyphs. Where a glyph that stays is built of one of them, the dialog asks what becomes of those parts.
pub(crate) fn delete(cx: &Cx<'_>, names: Vec<String>) {
    let Some(font) = cx.font() else { return };
    if names.is_empty() {
        return;
    }
    if users(font, &names).any(|user| !names.iter().any(|name| name == user)) {
        cx.open("23.2.6");
    } else {
        cx.run("glyph.removeGlyph", json!({ "glyphs": names }));
    }
}

/// Adds one blank glyph and selects it.
fn new_glyph(cx: &Cx<'_>) {
    cx.work(|session, _, stand| {
        let answer = match session.execute("glyph.newGlyph", &json!({})) {
            Ok(answer) => answer,
            Err(e) => return Some(e.to_string()),
        };
        if let Some(name) = answer.get("name").and_then(|name| name.as_str()) {
            stand.picked.clear();
            stand.picked.insert(name.to_owned());
        }
        None
    });
}

fn has_font(cx: &Cx<'_>) -> RowState {
    enabled(cx.doc().is_some())
}

fn in_glyphs(cx: &Cx<'_>) -> RowState {
    enabled(cx.doc().is_some() && cx.tab().is_none())
}

fn has_targets(cx: &Cx<'_>) -> RowState {
    enabled(!targets(cx).is_empty())
}

fn picked_in_glyphs(cx: &Cx<'_>) -> RowState {
    enabled(cx.tab().is_none() && !targets(cx).is_empty())
}

fn enabled(on: bool) -> RowState {
    if on { RowState::ON } else { RowState::OFF }
}

/// Leaves a row for the view, which has the clipboard and the list of the glyphs shown.
fn wish(cx: &Cx<'_>, row: &'static str) {
    cx.desk(move |_, stand| stand.overview.wish = Some(row));
}

fn run_on(cx: &Cx<'_>, command: &'static str) {
    let glyphs = targets(cx);
    if glyphs.is_empty() {
        return;
    }
    let mut params = json!({ "glyphs": glyphs });
    if let (Some(master), Some(font), Some(map)) = (cx.master(), cx.font(), params.as_object_mut())
        && matches!(command, "glyph.decomposeGlyph" | "glyph.setAnchors" | "glyph.resetAnchors")
        && let Ok(master) = font.master(master)
    {
        map.insert("layer".into(), json!(master.id));
    }
    cx.run(command, params);
}

pub const ROWS: &[RowDef] = &[
    RowDef::new("edit.cut", |cx| wish(cx, "edit.cut")).when(picked_in_glyphs),
    RowDef::new("edit.copy", |cx| wish(cx, "edit.copy")).when(picked_in_glyphs),
    RowDef::new("edit.paste", |cx| wish(cx, "edit.paste")).when(in_glyphs),
    RowDef::new("edit.select-all", |cx| wish(cx, "edit.select-all")).when(in_glyphs),
    RowDef::new("edit.deselect-all", |cx| cx.desk(|_, stand| stand.picked.clear())).when(picked_in_glyphs),
    RowDef::new("edit.find-glyph", |cx| wish(cx, "edit.find-glyph")).when(in_glyphs),
    RowDef::new("glyph.new-glyph", new_glyph).when(has_font),
    RowDef::new("glyph.duplicate", |cx| run_on(cx, "glyph.duplicateGlyph")).when(has_targets),
    RowDef::new("glyph.delete-glyph", |cx| delete(cx, targets(cx))).when(picked_in_glyphs),
    RowDef::new("glyph.update-glyph-info", |cx| run_on(cx, "glyph.updateGlyphInfo")).when(has_targets),
    RowDef::new("glyph.decompose", |cx| run_on(cx, "glyph.decomposeGlyph")).when(has_targets),
    RowDef::new("glyph.set-anchors", |cx| run_on(cx, "glyph.setAnchors")).when(has_targets),
    RowDef::new("glyph.reset-anchors", |cx| run_on(cx, "glyph.resetAnchors")).when(has_targets),
];
