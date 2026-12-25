//! Script › Record Macro and Script › Save Action Set.
//!
//! - Record Macro starts recording when none runs ([`fired`]); its row then has a check mark. Chosen again it asks for a
//!   name (`dialog.saveRecordedMacro`): Save ends the recording and writes the macro into the Macros folder, which lists
//!   it in the Script menu; Discard drops the recording; Keep Recording closes the dialog and goes on recording.
//! - Save Action Set (`dialog.saveActionSet`) writes the action set built in the Actions window under a name.

use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::Session;
use serde_json::{Map, Value, json};

use super::fields::Field;
use super::spec::{DialogSpec, Fields, Shaped, Third};
use crate::app::{GlyphCraftApp, Msg};

/// Starts, stops and drops a recording.
pub const RECORD: &str = "script.recordMacro";
/// Longest macro name, in characters: a file name's limit.
const MAX_MACRO_NAME: usize = 255;
/// Most numbered names tried for a recorded macro.
const MAX_NUMBER: usize = 999;

craft::ui::words! {
    /// The words of Record Macro.
    pub struct RecordWords {
        /// The status line while a recording starts.
        started: "glyphcraftRecordMacro.started" = "Recording a macro. Choose Script › Record Macro again to stop.";
        /// The name a recorded macro is offered; a number follows when it is taken.
        name: "glyphcraftRecordMacro.name" = "Recorded Macro";
    }
}

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new("dialog.saveRecordedMacro", "Save Recorded Macro", RECORD, Fields::Targeted(record_fields))
        .run_on_ok()
        .buttons("Save", "Keep Recording")
        .third(Third { id: "discard", caption: "Discard", key: "action", ok: "stop", value: "cancel", ok_caption: Some("Save") })
        .message("The macro appears in the Script menu."),
    DialogSpec::new(
        "dialog.saveActionSet",
        "Save Action Set",
        "script.saveActionSet",
        Fields::Shaped(Shaped { fields: set_fields, given: set_given, params: Map::clone, link: |_, _| {} }),
    )
    .run_on_ok()
    .buttons("Save", "")
    .from_window(set_window)
    .message("Saves the action set of the Actions window. It appears in the Script menu."),
];

/// Record Macro chosen while nothing is recorded starts a recording; `false` leaves the command to its dialog.
pub fn fired(app: &mut GlyphCraftApp, id: &str) -> bool {
    if id != RECORD || app.session.extensions().recording.is_some() {
        return false;
    }
    app.sent.push(Msg::run(RECORD, json!({"action": "start"})));
    app.status = RecordWords::english().started.as_str().to_string();
    true
}

fn replace_field() -> Field {
    Field::bool("replace", "Replace a Macro of This Name", false, "Write over the macro that has this name")
}

fn record_fields(session: &mut Session, _: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let extensions = session.extensions();
    if extensions.recording.is_none() {
        return Err("Record Macro: no macro is being recorded".into());
    }
    let base = RecordWords::english().name.as_str().to_string();
    let free = |name: &String| extensions.find_macro(name).is_none();
    let name = std::iter::once(base.clone()).chain((2..=MAX_NUMBER).map(|n| format!("{base} {n}"))).find(free).unwrap_or_else(|| base.clone());
    Ok(vec![
        Field::choice("action", "Recording", &[("stop", "Save"), ("cancel", "Discard")], "stop", "What happens to the recorded steps"),
        Field { default: json!(name), ..Field::text("name", "Name", MAX_MACRO_NAME, "The name of the macro") },
        replace_field(),
    ])
}

/// The action set of the Actions window, with its title as the name; nothing where it is somebody else's.
fn set_window(app: &GlyphCraftApp) -> Map<String, Value> {
    let actions = &app.view.actions;
    if !actions.tells_set() {
        return Map::new();
    }
    let mut out = super::actions::set_macro(actions);
    out.insert("name".into(), json!(actions.set_title()));
    out
}

fn set_given(_: &Session, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    if given.get("steps").and_then(Value::as_array).is_none_or(Vec::is_empty) {
        return Err("Save Action Set: build an action set in Script › Actions first".into());
    }
    Ok(given.clone())
}

fn set_fields(_: &Session) -> Vec<Field> {
    vec![Field::text("name", "Name", MAX_MACRO_NAME, "The name of the action set"), replace_field()]
}
