//! 23.2 The dialogs about glyphs.

pub mod add;
pub mod already;
pub mod delete;
pub mod filters;
pub mod languages;
pub mod missing;
pub mod part;
pub mod paste;
pub mod rename;
pub mod replace;

use egui::{Align2, FontId, Rect};
use glyphcraft_kit::engine::model::glyphdata::{NameProblem, validate};
use glyphcraft_kit::engine::model::{Font, MAX_NAME_LEN};
use glyphcraft_kit::engine::{DocState, EngineError, Session};
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::{Cx, Look, Ui, Value, json};

/// Runs a command that adds glyphs, says what it does with those the font has, and selects what came in.
fn add_glyphs(cx: &Cx<'_>, command: &'static str, mut params: Value, on_existing: &'static str) {
    if let Some(params) = params.as_object_mut() {
        params.insert("onExisting".into(), json!(on_existing));
    }
    bring_in(cx, command, params);
}

/// Runs a command that adds glyphs and selects what came in.
fn bring_in(cx: &Cx<'_>, command: &'static str, params: Value) {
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

/// The entries of the sidebar's section Languages, as the query answers them.
fn sidebar_languages(session: &mut Session) -> Result<Vec<Value>, EngineError> {
    let mut answer = session.query("fontView.queryGlyphs", &json!({ "sidebar": true }))?;
    let Some(Value::Array(sections)) = answer.get_mut("sidebar").map(Value::take) else { return Ok(Vec::new()) };
    let own = sections.into_iter().find(|section| path(section) == "languages");
    Ok(match own.and_then(|mut section| section.get_mut("children").map(Value::take)) {
        Some(Value::Array(entries)) => entries,
        _ => Vec::new(),
    })
}

/// The path of an entry of the sidebar, as [`glyphcraft_kit::state::Overview::entries`] has it.
fn path(entry: &Value) -> String {
    let parts = entry.get("path").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    parts.collect::<Vec<_>>().join("/")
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

/// The character a glyph stands for, if it has one.
fn character(font: &Font, glyph: &str) -> Option<char> {
    font.glyph(glyph).and_then(|glyph| glyph.unicodes.first().copied()).and_then(char::from_u32)
}

/// Why a glyph can't have this name, whether or not another has it.
fn wrong_name(name: &str, exports: bool) -> Option<String> {
    if name.is_empty() {
        return Some("no name left".to_owned());
    }
    if name.len() > MAX_NAME_LEN {
        return Some("too long".to_owned());
    }
    validate(name, exports).err().map(|e| match e.character {
        Some(first) if e.problem == NameProblem::FirstCharacter => format!("begins with {first}"),
        Some(character) => format!("{character} not allowed"),
        None => e.to_string(),
    })
}
