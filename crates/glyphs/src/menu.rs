//! 21.2.14 The menu of a glyph cell, and the clipboard of the Glyphs view.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use egui::Context;
use glyphcraft_kit::controls::ask_paste;
use glyphcraft_kit::engine::model::ColorLabel;
use glyphcraft_kit::list::{self, Node};
use glyphcraft_kit::menu::{menu_check, menu_color, menu_line, menu_row, submenu};
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Ui, Value, json, plain};
use glyphcraft_widgets::acting::{targets, users};
use glyphcraft_widgets::glyph_cell::{COLORS, label_color};
use glyphcraft_widgets::shape_menu::{Right, draw};
use glyphcraft_widgets::{copied_glyphs, forms};

use crate::rows::delete;
use crate::shown::List;
use crate::{Glyphs, open, review};

/// The rows of the menu, read once: each reading keeps the ids it makes. The list names the submenu *Add Form* only in the menu
/// of a letter in the line.
fn rows() -> &'static [Node] {
    static ROWS: OnceLock<Vec<Node>> = OnceLock::new();
    ROWS.get_or_init(|| {
        let read = |id| list::context_menu(id).map(|menu| menu.rows).unwrap_or_default();
        let form = |node: &Node| matches!(node, Node::Row(row) if row.id.ends_with(".add-form"));
        let mut rows = read("21.2.14");
        if let Some(Node::Row(own)) = rows.iter_mut().find(|node| form(node))
            && let Some(Node::Row(line)) = read("21.2.11").into_iter().find(form)
        {
            own.rows = line.rows;
        }
        rows
    })
}

/// The rows inside Add Form: those of the menu of a letter in a line.
fn form_rows() -> &'static [Node] {
    static ROWS: OnceLock<Vec<Node>> = OnceLock::new();
    ROWS.get_or_init(|| {
        let line = list::context_menu("21.2.11").map(|menu| menu.rows).unwrap_or_default();
        let form = line.into_iter().find_map(|node| match node {
            Node::Row(row) if row.id.ends_with(".add-form") => Some(row.rows),
            _ => None,
        });
        form.unwrap_or_default()
    })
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

/// Pastes the text of the clipboard into the font: copied glyphs are added. Where the font has some of their names, the
/// dialog asks first, once for all.
pub(crate) fn paste(text: String, cx: &Cx<'_>) {
    let Some(master) = cx.master() else { return };
    let params = json!({ "text": text, "front": "fontView", "glyphs": targets(cx), "master": master });
    cx.work_then(
        move |session, _, stand| {
            let plan = session.query("edit.pasteTarget", &params).map_err(|e| plain(&e))?;
            if let Some(refused) = plan.get("refused").and_then(Value::as_str) {
                return Err(refused.to_owned());
            }
            let Some(command) = plan.get("command").and_then(Value::as_str) else { return Ok(Some(String::new())) };
            let params = plan.get("params").unwrap_or(&Value::Null);
            let there = if command == copied_glyphs::COMMAND { copied_glyphs::there(session, &text) } else { Vec::new() };
            if !there.is_empty() {
                stand.question = Some(Question { command: copied_glyphs::COMMAND, params: params.clone(), names: there });
                return Ok(None);
            }
            let answer = session.execute(command, params).map_err(|e| plain(&e))?;
            copied_glyphs::select(stand, &answer);
            Ok(Some(copied_glyphs::told(&answer).unwrap_or_default()))
        },
        // `None`: the dialog asks first. Otherwise what is said after the paste.
        |cx, done| match done {
            Ok(None) => cx.open("23.2.2"),
            Ok(Some(said)) if said.is_empty() => {}
            Ok(Some(said)) | Err(said) => cx.say(said),
        },
    );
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
                        ask_paste(ui.ctx());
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
                "reviewed" => {
                    if menu_row(ui, row.label, any) {
                        review::reviewed(cx, glyphs.to_vec(), list);
                    }
                }
                "to-review" => {
                    if menu_row(ui, row.label, any) {
                        review::to_review(cx, glyphs.to_vec());
                    }
                }
                "autohint" => {
                    if menu_row(ui, row.label, any) {
                        cx.run("hint.ps.autohintGlyph", json!({ "glyphs": glyphs, "layer": cx.layer() }));
                    }
                }
                "remove-hints" => {
                    let layers = if ui.input(|input| input.modifiers.alt) { json!("all") } else { json!([cx.layer()]) };
                    if menu_row(ui, row.label, any) {
                        cx.run("hint.ps.clearGlyphHints", json!({ "glyphs": glyphs, "layers": layers }));
                    }
                }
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
                "add-form" => submenu(ui, row.label, |ui| {
                    let Some(font) = cx.font().filter(|_| any) else { return };
                    if let Some(form) = draw(ui, cx, &Right::default(), &forms::rows(font, glyphs, form_rows())) {
                        add_form(cx, glyphs.to_vec(), form);
                    }
                }),
                _ => {
                    menu_row(ui, row.label, false);
                }
            }
        }
    }
}

/// Makes the form of the glyphs and selects the new ones.
fn add_form(cx: &Cx<'_>, glyphs: Vec<String>, form: &'static str) {
    cx.work(move |session, _, stand| match forms::add(session, &glyphs, form) {
        Ok((new, said)) => {
            stand.picked = new.into_iter().collect();
            Some(said)
        }
        Err(words) => Some(words),
    });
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
