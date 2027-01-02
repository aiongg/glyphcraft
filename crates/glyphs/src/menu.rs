//! 21.2.14 The menu of a glyph cell, and the clipboard of the Glyphs view.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::OnceLock;

use egui::Context;
use glyphcraft_kit::clip;
use glyphcraft_kit::controls::ask_paste;
use glyphcraft_kit::engine::model::ColorLabel;
use glyphcraft_kit::labels;
use glyphcraft_kit::list::{self, Node};
use glyphcraft_kit::menu::{menu_check, menu_label, menu_line, menu_row, submenu};
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Ui, Value, json, plain, unsorted};
use glyphcraft_widgets::acting::{self, targets};
use glyphcraft_widgets::glyph_cell::label_color;
use glyphcraft_widgets::shape_menu::{Right, draw};
use glyphcraft_widgets::{copied_glyphs, forms};

use crate::rows::delete;
use crate::shown::List;
use crate::{Glyphs, open, review};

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
    cx.look(move |session, _, _| {
        let answer = match session.query(command, &params) {
            Ok(answer) => answer,
            Err(e) => return Some(e.to_string()),
        };
        if let Some(text) = answer.get(key).and_then(Value::as_str) {
            // Other apps read the drawing, this one finds its own copy inside it.
            let drawing = answer.get("svg").and_then(Value::as_str);
            ctx.copy_text(drawing.map_or_else(|| text.to_owned(), |svg| clip::both(text, svg)));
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

/// What is said after a paste; `add` is what Add Glyphs takes for the letters in `missing`.
#[derive(Default)]
struct Said {
    words: String,
    missing: String,
    add: String,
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
            if let Some(pick) = plan.get("pick").and_then(Value::as_array) {
                stand.picked = pick.iter().filter_map(Value::as_str).map(str::to_owned).collect();
                let word = |key: &str| plan.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
                let said = match pick.len() {
                    0 => String::new(),
                    1 => "1 glyph selected".to_owned(),
                    count => format!("{count} glyphs selected"),
                };
                return Ok(Some(Said { words: said, missing: word("missing"), add: word("add") }));
            }
            let Some(command) = plan.get("command").and_then(Value::as_str) else { return Ok(Some(Said::default())) };
            let params = plan.get("params").unwrap_or(&Value::Null);
            let there = if command == copied_glyphs::COMMAND { copied_glyphs::there(session, &text) } else { Vec::new() };
            if !there.is_empty() {
                stand.question = Some(Question { command: copied_glyphs::COMMAND, params: params.clone(), names: there });
                return Ok(None);
            }
            let answer = session.execute(command, params).map_err(|e| plain(&e))?;
            copied_glyphs::select(stand, &answer);
            Ok(Some(Said { words: copied_glyphs::told(&answer).unwrap_or_default(), ..Said::default() }))
        },
        // `None`: the dialog asks first. Otherwise what is said after the paste.
        |cx, done| match done {
            Ok(None) => cx.open("23.2.2"),
            Ok(Some(said)) if !said.add.is_empty() => {
                let Said { words, missing, add } = said;
                let gap = if words.is_empty() { "" } else { ". " };
                cx.say_with(format!("{words}{gap}Not in the font: {missing}"), "Add", move |cx| cx.run("glyph.addGlyphs", json!({ "text": add })));
            }
            Ok(Some(said)) if said.words.is_empty() => {}
            Ok(Some(Said { words, .. })) | Err(words) => cx.say(words),
        },
    );
}

impl Glyphs {
    pub(crate) fn cell_menu(&mut self, ui: &mut Ui, cx: &Cx<'_>, list: &List) {
        let Some(about) = acting::about(cx) else { return };
        let facts = match &self.menu {
            Some(facts) if facts.about == about => Rc::clone(facts),
            _ => Rc::clone(self.menu.insert(Rc::new(Facts::of(cx, about, acting::chosen(cx))))),
        };
        let open_picked = || list.names.iter().filter(|name| cx.stand.picked.contains(*name)).cloned().collect();
        menu_rows(ui, cx, list, &facts, &open_picked, true);
    }
}

/// The same menu about one glyph of a panel. Paste is gray where it would go into the drawing of another letter.
pub(crate) fn one_glyph(ui: &mut Ui, cx: &Cx<'_>, name: &str) {
    thread_local! {
        static KEPT: RefCell<Option<(String, Rc<Facts>)>> = const { RefCell::new(None) };
    }
    let Some(about) = acting::about(cx) else { return };
    let facts = KEPT.with_borrow_mut(|kept| match kept {
        Some((of, facts)) if of == name && facts.about == about => Rc::clone(facts),
        _ => Rc::clone(&kept.insert((name.to_owned(), Rc::new(Facts::of(cx, about, Rc::new(vec![name.to_owned()]))))).1),
    });
    let paste = cx.tab().is_none() || cx.letter() == Some(name);
    let one = List::new(vec![name.to_owned()]);
    menu_rows(ui, cx, &one, &facts, &|| vec![name.to_owned()], paste);
}

fn menu_rows(ui: &mut Ui, cx: &Cx<'_>, list: &List, facts: &Facts, opened: &dyn Fn() -> Vec<String>, paste: bool) {
    let glyphs = facts.glyphs.as_slice();
    for node in rows() {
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
                if menu_row(ui, unsorted(row.label), any) {
                    cut(cx, ui.ctx(), glyphs.to_vec());
                }
            }
            "copy" => {
                if menu_row(ui, unsorted(row.label), any) {
                    copy(cx, ui.ctx(), glyphs);
                }
            }
            "paste" => {
                if menu_row(ui, unsorted(row.label), paste) {
                    ask_paste(ui.ctx());
                }
            }
            "delete-glyph" => {
                if menu_row(ui, unsorted(row.label), any) {
                    delete(cx, glyphs.to_vec());
                }
            }
            "open" => {
                if menu_row(ui, unsorted(row.label), any) {
                    open(opened(), cx);
                }
            }
            "show-all-glyphs-that-use-this" => {
                if menu_row(ui, unsorted(row.label), !facts.users.is_empty()) {
                    open(facts.users.clone(), cx);
                }
            }
            "copy-glyph-names" => submenu(ui, unsorted(row.label), |ui| {
                for node in &row.rows {
                    let Node::Row(one) = node else { continue };
                    let format = format_of(one.id);
                    if menu_row(ui, unsorted(one.label), any && format.is_some()) {
                        copy_answer(cx, ui.ctx(), "glyph.copyGlyphNames", json!({ "glyphs": glyphs, "format": format }), "text");
                    }
                }
            }),
            "reviewed" => {
                if menu_row(ui, unsorted(row.label), any) {
                    review::reviewed(cx, glyphs.to_vec(), list);
                }
            }
            "to-review" => {
                if menu_row(ui, unsorted(row.label), any) {
                    review::to_review(cx, glyphs.to_vec());
                }
            }
            "autohint" => {
                if menu_row(ui, unsorted(row.label), any) {
                    cx.run("hint.ps.autohintGlyph", json!({ "glyphs": glyphs, "layer": cx.layer() }));
                }
            }
            "remove-hints" => {
                let layers = if ui.input(|input| input.modifiers.alt) { json!("all") } else { json!([cx.layer()]) };
                if menu_row(ui, unsorted(row.label), any) {
                    cx.run("hint.ps.clearGlyphHints", json!({ "glyphs": glyphs, "layers": layers }));
                }
            }
            "export" => {
                if menu_check(ui, unsorted(row.label), facts.export) {
                    cx.run("glyph.setExport", json!({ "glyphs": glyphs, "export": facts.export != Some(true) }));
                }
            }
            "lock" => {
                if menu_check(ui, unsorted(row.label), facts.locked) {
                    cx.run("glyph.toggleLocked", json!({ "glyphs": glyphs }));
                }
            }
            "tags" => submenu(ui, unsorted(row.label), |ui| tag_rows(ui, cx, facts)),
            "color-label" => submenu(ui, unsorted(row.label), |ui| color_rows(ui, cx, facts)),
            "add-form" => submenu(ui, unsorted(row.label), |ui| {
                let Some(font) = cx.font().filter(|_| any) else { return };
                // A letter that glyphs are built of has places; other glyphs have their usual forms.
                thread_local! {
                    static PLACES: glyphcraft_widgets::Asked = Default::default();
                }
                let mut right = Right::default();
                if let [glyph] = glyphs {
                    right = Right { number: "21.2.11", glyph: glyph.clone(), ..right };
                    PLACES.with(|places| forms::places(places, ui, cx, &mut right));
                }
                let rows = forms::place_rows(&right.forms).unwrap_or_else(|| forms::rows(font, glyphs));
                if let Some(form) = draw(ui, cx, &right, &rows) {
                    forms::add_and_pick(cx, glyphs.to_vec(), form);
                }
            }),
            _ => {
                menu_row(ui, unsorted(row.label), false);
            }
        }
    }
}

/// What the menu shows of the glyphs it acts on, worked out once while it is open: they can be all of a large font.
pub(crate) struct Facts {
    /// The font and what is selected ([`acting::about`]).
    about: (u64, u64, u64),
    glyphs: Rc<Vec<String>>,
    /// The glyphs built with them.
    users: Vec<String>,
    export: Option<bool>,
    locked: Option<bool>,
    /// Whether all of them have a color, by its number.
    colors: [bool; 12],
    /// Every tag of the font, and who of them has it.
    tags: Vec<(String, Option<bool>)>,
}

impl Facts {
    fn of(cx: &Cx<'_>, about: (u64, u64, u64), glyphs: Rc<Vec<String>>) -> Facts {
        let (mut export, mut locked, mut colors) = (0, 0, [0; 12]);
        let mut tags: BTreeMap<&str, usize> = BTreeMap::new();
        let mut users = Vec::new();
        if let Some(font) = cx.font() {
            users = acting::users(font, &glyphs).into_iter().map(|user| user.glyph.to_owned()).collect();
            tags = font.glyphs.iter().flat_map(|glyph| glyph.info.tags.iter()).map(|tag| (tag.as_str(), 0)).collect();
            for glyph in glyphs.iter().filter_map(|name| font.glyph(name)) {
                export += usize::from(glyph.export);
                locked += usize::from(glyph.info.locked);
                if let Some(ColorLabel::Index(index)) = glyph.info.color
                    && let Some(count) = colors.get_mut(usize::from(index))
                {
                    *count += 1;
                }
                for tag in glyph.info.tags.iter().collect::<BTreeSet<_>>() {
                    *tags.entry(tag).or_default() += 1;
                }
            }
        }
        // All of them have a thing, none has it, or some do (`None`).
        let together = |with: usize| match with {
            0 => Some(false),
            n if n == glyphs.len() => Some(true),
            _ => None,
        };
        Facts {
            about,
            users,
            export: together(export),
            locked: together(locked),
            colors: colors.map(|with| together(with) == Some(true)),
            tags: tags.into_iter().map(|(tag, with)| (tag.to_owned(), together(with))).collect(),
            glyphs,
        }
    }
}

/// Every tag of the font.
fn tag_rows(ui: &mut Ui, cx: &Cx<'_>, facts: &Facts) {
    let glyphs = facts.glyphs.as_slice();
    if facts.tags.is_empty() {
        menu_row(ui, "No tags", false);
    }
    for (tag, on) in &facts.tags {
        let on = *on;
        if menu_check(ui, unsorted(tag), on) {
            let command = if on == Some(true) { "glyph.removeTag" } else { "glyph.addTag" };
            cx.run(command, json!({ "glyphs": glyphs, "tag": tag }));
        }
    }
}

/// The twelve colors and none. With ⌥ the color is that of this master alone.
fn color_rows(ui: &mut Ui, cx: &Cx<'_>, facts: &Facts) {
    let glyphs = facts.glyphs.as_slice();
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
    for ((index, name), on) in (0u8..).zip(labels::names(ui.ctx()).iter()).zip(facts.colors) {
        if menu_label(ui, unsorted(name), label_color(ColorLabel::Index(index)), on) {
            set(json!(index));
        }
    }
    menu_line(ui);
    if menu_row(ui, "No Color", true) {
        set(Value::Null);
    }
}
