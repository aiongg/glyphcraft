//! 23.2 The dialogs about glyphs.

pub mod add;
pub mod already;
pub mod component;
pub mod delete;
pub mod filters;
pub mod find;
pub mod glyph_sets;
pub mod missing;
pub mod part;
pub mod paste;
pub mod rename;
pub mod replace;
pub mod same_change;
pub mod sets;

use glyphcraft_kit::engine::model::glyphdata::sets::is_mark;
use glyphcraft_kit::engine::model::glyphdata::{GlyphData, NameProblem, validate};
use glyphcraft_kit::engine::model::{Font, MAX_NAME_LEN};
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Caret, Cx, Front, Place, Tool, Value, json};
use glyphcraft_widgets::acting::path;
use glyphcraft_widgets::blocks::Sign;
pub use glyphcraft_widgets::name_field::picture;

/// Runs a command that adds glyphs, says what it does with those the font has, and selects what came in.
fn add_glyphs(cx: &Cx<'_>, command: &'static str, mut params: Value, on_existing: &'static str) {
    if let Some(params) = params.as_object_mut() {
        params.insert("onExisting".into(), json!(on_existing));
    }
    bring_in(cx, command, params);
}

/// How many new glyphs go into the line of a tab at most. More are a whole set, which only gets selected.
const INTO_LINE: usize = 500;

/// *Show in Glyphs View*, which the view carries out: it lets go of a sidebar row or a search that hides what is selected.
const SHOW: &str = "view.show-in-glyphs-view";

/// Runs a command that adds glyphs and selects what came in. In a tab the new ones also go into the line, at the cursor.
fn bring_in(cx: &Cx<'_>, command: &'static str, params: Value) {
    cx.work(move |session, desk, stand| {
        let answer = match session.execute(command, &params) {
            Ok(answer) => answer,
            Err(e) => return Some(e.to_string()),
        };
        let came: glyphcraft_kit::state::Picked = ["added", "replaced"].iter().flat_map(|key| names(&answer, key)).collect();
        if !came.is_empty() {
            stand.picked = came;
            if stand.front == Front::Glyphs {
                stand.overview.wish = Some(SHOW);
            }
        }
        let added = names(&answer, "added");
        if added.len() <= INTO_LINE
            && let Front::Tab(id) = stand.front
            && let Some(tab) = desk.tab_mut(id)
        {
            for name in added {
                let at = tab.caret();
                // Undo takes the glyph out of the font and out of the line.
                tab.insert_added(Place { line: at.line, letter: at.at }, name);
                tab.set_caret(Caret { at: at.at.saturating_add(1), ..at });
            }
            if stand.tool == Tool::Text {
                tab.leave_text();
            }
        }
        None
    });
}

/// The names under `key` of a command's answer.
fn names(answer: &Value, key: &str) -> Vec<String> {
    answer.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The entries of the sidebar's section Glyph Sets, as the query answers them.
fn sidebar_sets(session: &mut Session) -> Result<Vec<Value>, EngineError> {
    let mut answer = session.query("fontView.queryGlyphs", &json!({ "sidebar": true }))?;
    let Some(Value::Array(sections)) = answer.get_mut("sidebar").map(Value::take) else { return Ok(Vec::new()) };
    let own = sections.into_iter().find(|section| path(section) == "languages");
    Ok(match own.and_then(|mut section| section.get_mut("children").map(Value::take)) {
        Some(Value::Array(entries)) => entries,
        _ => Vec::new(),
    })
}

/// What an accent stands on in place of its letter.
const RING: char = '\u{25CC}';

/// A character as it is shown, an accent on its circle; empty for one that shows nothing.
fn shown(data: &GlyphData, character: Option<char>) -> String {
    let character = character.filter(|c| !c.is_control() && !c.is_whitespace());
    character.map_or_else(String::new, |c| if is_mark(data, c.into()) { format!("{RING}{c}") } else { c.to_string() })
}

/// The character a glyph stands for, if it has one.
pub fn character(font: &Font, glyph: &str) -> Option<char> {
    font.glyph(glyph).and_then(|glyph| glyph.unicodes.first().copied()).and_then(char::from_u32)
}

/// A glyph of the font for a row of large letters, with a `note` under the pointer.
fn sign(font: &Font, glyph: &str, note: String) -> Sign {
    let letter = character(font, glyph).filter(|c| !c.is_control() && !c.is_whitespace()).map(String::from).unwrap_or_default();
    Sign { letter, name: glyph.to_owned(), there: true, note, ..Sign::default() }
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
