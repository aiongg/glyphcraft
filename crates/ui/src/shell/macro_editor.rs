//! The Macro Panel's editor: a macro written in the Command Console window, one step per line, run in place, opened
//! from and saved to `.fcmacro` files, and filled by recording.
//!
//! | Command | Does |
//! |---|---|
//! | `macroPanel.setText {text}` | puts the text in the editor |
//! | `macroPanel.runAll` | runs every line as one macro (`script.run`), one undo step |
//! | `macroPanel.runSelection {first, last}` | runs those lines, counted from 1, as one macro |
//! | `macroPanel.open {path}` | reads a macro file into the editor, one step per line |
//! | `macroPanel.save {path}` | writes the editor as a macro file (`script.saveActionSet`) |
//! | `macroPanel.record {on?}` | starts recording (`script.recordMacro`), or stops it and appends the steps |
//!
//! The editor holds a macro text (`glyphcraft_engine::macros::text`): one step per line, a command id then its JSON
//! parameters, or a run-style line, which gives one step per `--cmd`. Blank lines are skipped. Running hands the
//! text and the line range to `script.runText`, which reads, checks and runs it. The file is the
//! engine's macro format (`glyphcraft_engine::macros`): the editor holds its steps, and the title, description,
//! arguments and required modules of the file opened last ride along unchanged, so placeholders (`{"$arg": name}`)
//! keep working. Running fills `glyphs` and `layers` from the selection as the Script menu does
//! (`app::menus_dynamic::fill_targets`).
//!
//! Without `path`, Open and Save ask for the file first (`app::files::PICKED`).

use std::path::Path;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::macros::text as macro_text;
use glyphcraft_engine::macros::{self, MAX_MACRO_BYTES, Macro, Step};
use serde_json::{Map, Value, json};

use super::commands::{Module, UiCommand};
use crate::app::GlyphCraftApp;
use crate::app::script_texts::Which;
use crate::control::for_reader;
use crate::dialogs::lent::because;

pub const MODULE: Module = Module { commands: COMMANDS, run };

/// Largest editor text, in bytes: a macro file's limit.
pub const MAX_EDITOR_BYTES: usize = MAX_MACRO_BYTES;
/// The macro file extension the pickers offer.
pub const EXTENSION: &str = macros::MACRO_EXTENSION;
/// The engine command that runs the editor's lines.
pub const RUN_TEXT: &str = "script.runText";
/// Why a text was not run or saved for the person who asked for it.
pub const TEXT_LENT: &str = "An agent wrote this text, so it does not run or save as yours: read it, and change it to make it yours";
/// A macro's title when the editor's was never named.
const UNTITLED: &str = "Macro Panel";

const COMMANDS: &[UiCommand] = &[
    UiCommand {
        id: "macroPanel.setText",
        label: "Set Macro Text",
        menu: &[],
        shortcut: None,
        params: "{text: string (at most 4 MiB)} put the text in the Macro Panel's editor: one step per line, a command id then its JSON parameters, or a run-style line (`run --cmd ID --params JSON`, the pair repeated)",
    },
    UiCommand {
        id: "macroPanel.runAll",
        label: "Run All",
        menu: &[],
        shortcut: None,
        params: "{} run every line of the Macro Panel's editor as one macro: one undo step; if a step fails, none takes effect and the error names it. `glyphs` and `layers` placeholders take the selection",
    },
    UiCommand {
        id: "macroPanel.runSelection",
        label: "Run Selection",
        menu: &[],
        shortcut: None,
        params: "{first: line, last: line} run the editor's lines from first to last (counted from 1) as one macro, as macroPanel.runAll runs them all",
    },
    UiCommand {
        id: "macroPanel.open",
        label: "Open Macro…",
        menu: &[],
        shortcut: None,
        params: "{path?: path} read a .fcmacro file into the Macro Panel's editor in place of its text, one step per line; a text no file has is put aside, and the panel Scripts lists it; its title, description, arguments and required modules are kept for running and saving. Without path the window asks for the file",
    },
    UiCommand {
        id: "macroPanel.save",
        label: "Save Macro…",
        menu: &[],
        shortcut: None,
        params: "{path?: path} write the Macro Panel's editor as a .fcmacro file at path, replacing a file there; every line must read as steps first. Without path the window asks for the file",
    },
    UiCommand {
        id: "macroPanel.record",
        label: "Record into Editor",
        menu: &[],
        shortcut: None,
        params: "{on?: bool (default: the opposite of now)} on: start recording every font-changing command that succeeds, as script.recordMacro does; off: stop and add the recorded steps to the end of the Macro Panel's editor, one per line",
    },
];

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let p = &command.params;
    match command.id.as_str() {
        "macroPanel.setText" => {
            let text = p.get("text").and_then(Value::as_str).ok_or("`text` (a string) is required")?;
            if text.len() > MAX_EDITOR_BYTES {
                return Err(format!("the editor holds at most {} MiB", MAX_EDITOR_BYTES >> 20));
            }
            let console = &mut app.view.commands.console;
            // The same text stays whose it is.
            if console.editor != text {
                console.editor = text.to_string();
                console.lend_text();
            }
            Ok(())
        }
        "macroPanel.runAll" => run_lines(app, None),
        "macroPanel.runSelection" => {
            let line = |key: &str| {
                p.get(key)
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| format!("`{key}` (a line, counted from 1) is required"))
            };
            run_lines(app, Some((line("first")?, line("last")?)))
        }
        "macroPanel.open" => open(app, path(p)?),
        "macroPanel.save" => save(app, path(p)?),
        "macroPanel.record" => {
            let on = match p.get("on") {
                None | Some(Value::Null) => app.session.extensions().recording.is_none(),
                Some(Value::Bool(on)) => *on,
                Some(_) => return Err("`on` must be true or false".into()),
            };
            if on { app.session.execute("script.recordMacro", &json!({"action": "start"})).map(|_| ()).map_err(|e| e.to_string()) } else { stop(app) }
        }
        other => Err(format!("no Macro Panel command `{other}`")),
    }
}

fn path(p: &Value) -> Result<&str, String> {
    match p.get("path") {
        Some(Value::String(s)) if !s.is_empty() && s.len() <= macros::MAX_MACRO_TEXT => Ok(s),
        Some(Value::String(_)) => Err(format!("`path` has 1 to {} bytes", macros::MAX_MACRO_TEXT)),
        _ => Err("`path` (a .fcmacro file) is required".into()),
    }
}

/// The number of lines of `text`: a last line without a line break counts, an empty text has none.
pub fn line_count(text: &str) -> usize {
    macro_text::line_count(text)
}

/// Every line of `text` as macro steps, checked against `header`'s arguments; the first bad line is the error.
pub fn steps(text: &str, header: &Macro) -> Result<Vec<Step>, String> {
    let parsed = macro_text::parse_text(text, Some(1), Some(line_count(text).max(1)), header)?;
    Ok(parsed.into_macro(header)?.0.steps)
}

/// A step as one editor line: the command id, then its parameters as JSON unless it has none.
pub fn line_of(step: &Step) -> String {
    macro_text::line_of(step)
}

/// The editor's macro with `steps`: the title, description, arguments and required modules of the file opened last.
fn macro_of(header: &Macro, steps: Vec<Step>, fallback_title: &str) -> Map<String, Value> {
    let mut m = Map::new();
    let title = if header.title.trim().is_empty() { fallback_title } else { header.title.as_str() };
    m.insert("title".into(), json!(title));
    m.insert("description".into(), json!(header.description));
    if !header.args.is_empty() {
        m.insert("args".into(), Value::Object(header.args.clone()));
    }
    if !header.requires.is_empty() {
        m.insert("requires".into(), json!(header.requires));
    }
    if let Some(scope) = &header.scope {
        m.insert("scope".into(), json!(scope));
    }
    m.insert("steps".into(), json!(steps));
    m
}

/// Runs the editor's lines `first` to `last` (all of them without a range) as one macro.
fn run_lines(app: &mut GlyphCraftApp, range: Option<(usize, usize)>) -> Result<(), String> {
    let rights = app.view.commands.console.rights_of_text();
    for_reader(app, &rights, |app| run_lines_in(app, range)).map_err(|e| because(e, &rights, TEXT_LENT))
}

fn run_lines_in(app: &mut GlyphCraftApp, range: Option<(usize, usize)>) -> Result<(), String> {
    let state = &app.view.commands.console;
    let mut header = macro_of(&state.editor_macro, Vec::new(), UNTITLED);
    header.remove("steps");
    let mut params = json!({ "text": state.editor, "header": header });
    if let (Some((first, last)), Value::Object(map)) = (range, &mut params) {
        map.insert("first".into(), json!(first));
        map.insert("last".into(), json!(last));
    }
    let command = crate::app::menus_dynamic::fill_targets(app, CommandRef::with_params(RUN_TEXT, params))?;
    crate::places::frame::notes::before_command(app, &command.id, &command.params);
    let reply = app.session.execute(&command.id, &command.params).map_err(|e| e.to_string())?;
    if let Some(told) = app.notice(&command.id, &reply) {
        app.notify(told);
    }
    Ok(())
}

/// Reads the macro file at `path` into the editor. The text that was there waits, unless a file has it.
fn open(app: &mut GlyphCraftApp, path: &str) -> Result<(), String> {
    let bytes = macros::read_macro_file(Path::new(path)).map_err(|e| format!("{path}: {e}"))?;
    let mut m = Macro::parse(&bytes).map_err(|e| format!("{path}: {e}"))?;
    let lines: Vec<String> = m.steps.iter().map(line_of).collect();
    let text = lines.join("\n");
    if text.len() > MAX_EDITOR_BYTES {
        return Err(format!("{path}: its steps take more than the editor's {} MiB", MAX_EDITOR_BYTES >> 20));
    }
    m.steps.clear();
    app.view.commands.console.open_text(text, m)?;
    app.view.commands.console.lend_text();
    Ok(())
}

/// Writes the editor to `path` as a macro file.
pub fn save(app: &mut GlyphCraftApp, path: &str) -> Result<(), String> {
    let rights = app.view.commands.console.rights_of_text();
    for_reader(app, &rights, |app| save_in(app, path)).map_err(|e| because(e, &rights, TEXT_LENT))
}

fn save_in(app: &mut GlyphCraftApp, path: &str) -> Result<(), String> {
    let state = &app.view.commands.console;
    if line_count(&state.editor) == 0 {
        return Err("the editor holds no steps to save".into());
    }
    let steps = steps(&state.editor, &state.editor_macro)?;
    let name = Path::new(path).file_stem().and_then(|s| s.to_str()).filter(|s| !s.trim().is_empty()).unwrap_or(UNTITLED).to_string();
    let mut p = macro_of(&state.editor_macro, steps, &name);
    p.insert("name".into(), json!(name));
    p.insert("path".into(), json!(path));
    // The file picker asked before replacing a file.
    p.insert("replace".into(), json!(true));
    app.session.execute("script.saveActionSet", &Value::Object(p)).map_err(|e| e.to_string())?;
    if matches!(app.view.commands.console.scripts.on(), Which::Loose(_)) {
        app.view.commands.console.wrote_file();
    }
    Ok(())
}

/// Stops recording and adds the recorded steps to the end of the editor. A recording too large for the editor keeps
/// going, so nothing is lost.
fn stop(app: &mut GlyphCraftApp) -> Result<(), String> {
    let Some(recording) = app.session.extensions().recording.as_ref() else {
        return Err("no macro is being recorded".into());
    };
    let lines: Vec<String> = recording.steps.iter().map(line_of).collect();
    let editor = &app.view.commands.console.editor;
    let mut text = editor.clone();
    if !text.is_empty() && !text.ends_with('\n') && !lines.is_empty() {
        text.push('\n');
    }
    text.push_str(&lines.join("\n"));
    if text.len() > MAX_EDITOR_BYTES {
        return Err(format!("the recorded steps do not fit in the editor's {} MiB: the recording goes on", MAX_EDITOR_BYTES >> 20));
    }
    let reply = app.session.execute("script.recordMacro", &json!({"action": "stop"})).map_err(|e| e.to_string())?;
    if let Some(message) = reply.get("message").and_then(Value::as_str) {
        app.status = message.to_string();
    }
    let console = &mut app.view.commands.console;
    let rights = console.rights_of_text();
    console.editor = text;
    // What stood there before is still whose it was.
    rights.run(|| console.lend_text());
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests;
