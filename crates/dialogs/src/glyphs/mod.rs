//! 23.2 The dialogs about glyphs.

pub mod add;
pub mod already;
pub mod delete;
pub mod rename;

use egui::{Align2, FontId, Rect};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::{Cx, Look, Ui, Value, json};

/// Runs a command that adds glyphs, says what it does with those the font has, and selects what came in.
fn add_glyphs(cx: &Cx<'_>, command: &'static str, mut params: Value, on_existing: &'static str) {
    if let Some(params) = params.as_object_mut() {
        params.insert("onExisting".into(), json!(on_existing));
    }
    cx.work(move |session, _, stand| {
        let answer = match session.execute(command, &params) {
            Ok(answer) => answer,
            Err(e) => return Some(e.to_string()),
        };
        let came: std::collections::BTreeSet<String> = ["added", "replaced"].iter().flat_map(|key| names(&answer, key)).collect();
        if !came.is_empty() {
            stand.picked = came;
        }
        None
    });
}

/// The names under `key` of a command's answer.
fn names(answer: &Value, key: &str) -> Vec<String> {
    answer.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The small picture of a glyph in a list: its drawing, or its character in gray while it has none.
fn picture(ui: &Ui, place: Rect, letters: &Letters, doc: &DocState, glyph: &str, master: &str, character: Option<char>) {
    let look = Look::of(ui);
    let empty = letters.outline(doc, glyph, master).is_none_or(|path| path.elements().is_empty());
    match character.filter(|_| empty) {
        Some(character) => {
            ui.painter().text(place.center(), Align2::CENTER_CENTER, character, FontId::proportional(place.height() * 0.6), look.pale);
        }
        None => letters.paint_in(ui.painter(), doc, glyph, master, place, look.ink),
    }
}
