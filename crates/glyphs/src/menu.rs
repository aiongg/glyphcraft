//! 21.2.14 The menu of a glyph cell, and the clipboard of the Glyphs view.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use egui::{Context, ViewportCommand};
use glyphcraft_kit::engine::model::ColorLabel;
use glyphcraft_kit::list::{self, Node};
use glyphcraft_kit::menu::{menu_check, menu_color, menu_line, menu_row, submenu};
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Ui, Value, json};
use glyphcraft_widgets::acting::{PASTE_SPECIAL, targets, users};
use glyphcraft_widgets::glyph_cell::{COLORS, label_color};

use crate::rows::delete;
use crate::shown::List;
use crate::{Glyphs, open};

/// The rows of the menu, read once: each reading keeps the ids it makes.
fn rows() -> &'static [Node] {
    static ROWS: OnceLock<Vec<Node>> = OnceLock::new();
    ROWS.get_or_init(|| list::context_menu("21.2.14").map(|menu| menu.rows).unwrap_or_default())
}

/// The formats of Copy Glyph Names, by the row.
fn format_of(row: &str) -> Option<&'static str> {
    Some(match row.rsplit('.').next()? {
        "with-spaces" => "spaceSeparated",
        "one-per-line" => "onePerLine",
        "with-commas" => "commaSeparated",
        "with-slashes" => "slashed",
        "as-a-python-list" => "pythonList",
        "as-unicode" => "unicodes",
        _ => return None,
    })
}

/// Puts the text a query answers under `key` on the clipboard.
fn copy_answer(cx: &Cx<'_>, ctx: &Context, command: &'static str, params: Value, key: &'static str) {
    let ctx = ctx.clone();
    cx.work(move |session, _, _| {
        let answer = match session.query(command, &params) {
            Ok(answer) => answer,
            Err(e) => return Some(e.to_string()),
        };
        if let Some(text) = answer.get(key).and_then(Value::as_str) {
            ctx.copy_text(text.to_owned());
        }
        None
    });
}

/// Copies the glyphs, with the master in view as the one they are pasted from.
pub(crate) fn copy(cx: &Cx<'_>, ctx: &Context, glyphs: &[String]) {
    let Some(master) = cx.master().filter(|_| !glyphs.is_empty()) else { return };
    copy_answer(cx, ctx, "edit.copy", json!({ "glyphs": glyphs, "master": master }), "json");
}

/// Copies the glyphs and then removes them.
pub(crate) fn cut(cx: &Cx<'_>, ctx: &Context, glyphs: Vec<String>) {
    copy(cx, ctx, &glyphs);
    delete(cx, glyphs);
}

/// Pastes the text of the clipboard into the font: copied glyphs are added.
pub(crate) fn paste(text: String, cx: &Cx<'_>) {
    let Some(master) = cx.master() else { return };
    let params = json!({ "text": text, "front": "fontView", "glyphs": targets(cx), "master": master });
    cx.work(move |session, _, stand| {
        let plan = match session.query("edit.pasteTarget", &params) {
            Ok(plan) => plan,
            Err(e) => return Some(e.to_string()),
        };
        if let Some(refused) = plan.get("refused").and_then(Value::as_str) {
            return Some(refused.to_owned());
        }
        let command = plan.get("command").and_then(Value::as_str)?;
        let answer = match session.execute(command, plan.get("params").unwrap_or(&Value::Null)) {
            Ok(answer) => answer,
            Err(e) => return Some(e.to_string()),
        };
        // What came in is selected.
        let added: Vec<&str> = answer.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        if !added.is_empty() {
            stand.picked = added.into_iter().map(str::to_owned).collect();
        }
        None
    });
}

/// Opens the dialog that asks what to paste, with the text of the clipboard: a dialog can't ask the system for it.
pub(crate) fn paste_special(text: Option<String>, cx: &Cx<'_>) {
    let question = Question { command: PASTE_SPECIAL, params: json!({ "json": text }), names: Vec::new() };
    cx.desk(move |_, stand| stand.question = Some(question));
    cx.open("23.2.11");
}

impl Glyphs {
    pub(crate) fn cell_menu(&mut self, ui: &mut Ui, cx: &Cx<'_>, list: &List) {
        let glyphs = targets(cx);
        self.menu_rows(ui, cx, list, &glyphs, rows());
    }

    fn menu_rows(&mut self, ui: &mut Ui, cx: &Cx<'_>, list: &List, glyphs: &[String], rows: &'static [Node]) {
        for node in rows {
            let row = match node {
                Node::Line => {
                    menu_line(ui);
                    continue;
                }
                Node::Row(row) => row,
            };
            let any = !glyphs.is_empty();
            match row.id.rsplit('.').next().unwrap_or("") {
                "cut" => {
                    if menu_row(ui, row.label, any) {
                        cut(cx, ui.ctx(), glyphs.to_vec());
                    }
                }
                "copy" => {
                    if menu_row(ui, row.label, any) {
                        copy(cx, ui.ctx(), glyphs);
                    }
                }
                "paste" => {
                    if menu_row(ui, row.label, true) {
                        ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
                    }
                }
                "delete-glyph" => {
                    if menu_row(ui, row.label, any) {
                        delete(cx, glyphs.to_vec());
                    }
                }
                "open" => {
                    if menu_row(ui, row.label, any) {
                        let shown = list.names.iter().filter(|name| cx.stand.picked.contains(*name)).cloned().collect();
                        open(shown, cx);
                    }
                }
                "show-all-glyphs-that-use-this" => {
                    let found: Vec<String> =
                        cx.font().map(|font| users(font, glyphs).into_iter().map(|user| user.glyph.to_owned()).collect()).unwrap_or_default();
                    if menu_row(ui, row.label, !found.is_empty()) {
                        open(found, cx);
                    }
                }
                "copy-glyph-names" => submenu(ui, row.label, |ui| {
                    for node in &row.rows {
                        let Node::Row(one) = node else { continue };
                        let format = format_of(one.id);
                        if menu_row(ui, one.label, any && format.is_some()) {
                            copy_answer(cx, ui.ctx(), "glyph.copyGlyphNames", json!({ "glyphs": glyphs, "format": format }), "text");
                        }
                    }
                }),
                "export" => {
                    let on = together(cx, glyphs, |glyph| glyph.export);
                    if menu_check(ui, row.label, on) {
                        cx.run("glyph.setExport", json!({ "glyphs": glyphs, "export": on != Some(true) }));
                    }
                }
                "lock" => {
                    if menu_check(ui, row.label, together(cx, glyphs, |glyph| glyph.info.locked)) {
                        cx.run("glyph.toggleLocked", json!({ "glyphs": glyphs }));
                    }
                }
                "tags" => submenu(ui, row.label, |ui| tag_rows(ui, cx, glyphs)),
                "color-label" => submenu(ui, row.label, |ui| color_rows(ui, cx, glyphs)),
                // The engine has no command for these rows.
                _ => {
                    menu_row(ui, row.label, false);
                }
            }
        }
    }
}

/// Whether all of `glyphs` have a thing, none has it, or some do (`None`).
fn together(cx: &Cx<'_>, glyphs: &[String], has: impl Fn(&glyphcraft_kit::engine::model::Glyph) -> bool) -> Option<bool> {
    let Some(font) = cx.font() else { return Some(false) };
    let with = glyphs.iter().filter(|name| font.glyph(name).is_some_and(|glyph| has(glyph))).count();
    match with {
        0 => Some(false),
        n if n == glyphs.len() => Some(true),
        _ => None,
    }
}

/// Every tag of the font.
fn tag_rows(ui: &mut Ui, cx: &Cx<'_>, glyphs: &[String]) {
    let Some(font) = cx.font() else { return };
    let tags: BTreeSet<&str> = font.glyphs.iter().flat_map(|glyph| glyph.info.tags.iter()).map(String::as_str).collect();
    if tags.is_empty() {
        menu_row(ui, "No tags", false);
    }
    for tag in tags {
        let on = together(cx, glyphs, |glyph| glyph.info.tags.iter().any(|own| own == tag));
        if menu_check(ui, tag, on) {
            let command = if on == Some(true) { "glyph.removeTag" } else { "glyph.addTag" };
            cx.run(command, json!({ "glyphs": glyphs, "tag": tag }));
        }
    }
}

/// The twelve colors and none. With ⌥ the color is that of this master alone.
fn color_rows(ui: &mut Ui, cx: &Cx<'_>, glyphs: &[String]) {
    let one_master = ui.input(|input| input.modifiers.alt);
    let set = |color: Value| {
        let mut params = json!({ "glyphs": glyphs, "color": color });
        match (one_master, cx.master(), params.as_object_mut()) {
            (true, Some(master), Some(map)) => {
                map.insert("layer".into(), json!(master));
                cx.run("glyph.setLayerColorLabel", params);
            }
            _ => cx.run("glyph.setColorLabel", params),
        }
    };
    for (index, name) in (0u8..).zip(COLORS) {
        let on = together(cx, glyphs, |glyph| glyph.info.color == Some(ColorLabel::Index(index))) == Some(true);
        if menu_color(ui, name, label_color(ColorLabel::Index(index)), on) {
            set(json!(index));
        }
    }
    menu_line(ui);
    if menu_row(ui, "No Color", true) {
        set(Value::Null);
    }
}
