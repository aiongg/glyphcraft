//! The panel Glyphs (card G1): finds glyphs and puts them into the text.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::Ui;
use serde_json::json;

use super::super::Edit;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::places::kit::panel::MenuRow;
use crate::places::{PlaceCx, Seen};
use crate::shell::dock::PanelId;

pub const DEF: PanelDef = PanelDef::new("edit.letters", |w| &w.edit_letters, |w| &w.edit_letters_for, "view-grid", Stands::Left, Body::Own(show))
    .replaces(&[PanelId::Sidebar])
    .menu(rows, picked);

/// Most glyphs Show in Text puts on a line.
const LINE: usize = 200;

craft::ui::words! {
    /// The rows behind the three dots of the panel Glyphs.
    pub struct PanelGlyphWords {
        add: "glyphcraftPanelGlyphs.add" = "Add Glyphs…";
        show: "glyphcraftPanelGlyphs.show" = "Show in Text";
    }
}

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let held = Arc::clone(&cx.focus.glyph);
    let note = edit.letter_note();
    if let Some(name) = edit.letters.panel(ui, &cx.view, cx.ink, &held, note) {
        // Beside a caret it is written there, and Backspace takes it back.
        if edit.tool_on().is_some_and(|tool| tool.types()) {
            cx.uses_middle(ui.ctx());
        }
        edit.tool(|tool, canvas| tool.pick(&name, canvas, cx));
    }
}

fn rows(_: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let words = Env::of(ui).words::<PanelGlyphWords>();
    vec![MenuRow::new("add", words.add.as_str()), MenuRow::new("text", words.show.as_str())]
}

fn picked(edit: &mut Edit, row: &'static str, cx: &mut PlaceCx<'_>) {
    match row {
        "add" => cx.go(crate::places::glyphs::DEF.id, json!({ "add": true })),
        "text" => {
            let letters = edit.letters.listed(&cx.view.doc.order, LINE);
            cx.open_in_edit(Seen { letters, ..Seen::default() });
        }
        _ => {}
    }
}
