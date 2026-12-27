//! The glyphs on the clipboard, and what becomes of those whose names the font has (23.2.2).

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::state::Stand;
use glyphcraft_kit::{Value, json, plain};

use crate::acting::warned;

pub const COMMAND: &str = "edit.paste";

/// What a paste does with a glyph whose name the font has.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Existing {
    /// It comes in under another name.
    Copy,
    Replace,
    Keep,
}

/// The names of the copied glyphs in a text; none if it is something else.
pub fn names(text: &str) -> Vec<String> {
    let Ok(clip) = text.parse::<Value>() else { return Vec::new() };
    let glyphs = clip.get("glyphs").and_then(Value::as_array).into_iter().flatten();
    glyphs.filter_map(|copied| copied.get("glyph")?.get("name")?.as_str().map(str::to_owned)).collect()
}

/// The names of the copied glyphs in a text that the font has.
pub fn there(session: &Session, text: &str) -> Vec<String> {
    let Ok(font) = session.font() else { return Vec::new() };
    names(text).into_iter().filter(|name| font.glyph(name).is_some()).collect()
}

/// Selects the glyphs a paste brought in or changed. The components that came with them are not selected.
pub fn select(stand: &mut Stand, answer: &Value) {
    let names = ["glyphs", "added"].into_iter().filter_map(|key| answer.get(key)?.as_array()).flatten();
    let came: std::collections::BTreeSet<String> = names.filter_map(Value::as_str).map(str::to_owned).collect();
    if !came.is_empty() {
        stand.picked = came;
    }
}

/// Carries out a paste after the question; gives what is said then. `params` are those of [`COMMAND`].
pub fn paste_with(session: &mut Session, stand: &mut Stand, params: &Value, existing: Existing) -> Option<String> {
    let (command, name, value) = match existing {
        Existing::Copy => (COMMAND, "onExisting", "copy"),
        Existing::Keep => (COMMAND, "onExisting", "keep"),
        Existing::Replace => ("edit.pasteSpecial", "mode", "sameName"),
    };
    let mut params = params.clone();
    if let Some(params) = params.as_object_mut() {
        params.insert(name.to_owned(), json!(value));
    }
    let answer = match session.execute(command, &params) {
        Ok(answer) => answer,
        Err(e) => return Some(plain(&e)),
    };
    select(stand, &answer);
    told(&answer)
}

/// What is said after a paste: glyphs that stay as they were, drawings scaled to this font, and the warnings.
pub fn told(answer: &Value) -> Option<String> {
    let left = match answer.get("skipped").and_then(Value::as_array).map_or(0, Vec::len) {
        0 => None,
        1 => Some("1 glyph could not be replaced and stays as it is".to_owned()),
        count => Some(format!("{count} glyphs could not be replaced and stay as they are")),
    };
    let said: Vec<String> = left.into_iter().chain(scaled(answer)).chain(warned(answer)).collect();
    (!said.is_empty()).then(|| said.join("\n"))
}

/// Says that the drawings were scaled, when the other font has another number of units per em.
pub fn scaled(answer: &Value) -> Option<String> {
    let scaled = answer.get("scaled").filter(|scaled| !scaled.is_null())?;
    let units = |key: &str| scaled.get(key).and_then(Value::as_f64);
    let (from, to) = units("from").zip(units("to"))?;
    Some(format!("Drawings and spacing are scaled from {from} to {to} units per em"))
}
