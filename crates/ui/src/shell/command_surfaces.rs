//! The command surfaces' shell commands: the Command Console, the command palette and About.

use craft::behavior::dock::PanelState;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::file_access::{self, Reader};
use serde_json::Value;

use super::commands::{Module, UiCommand};
use super::dock::{self, PanelId};
use crate::app::GlyphCraftApp;
use crate::app::console::{self, About, CONSOLE_COMMAND, MAX_LINE_BYTES};
use crate::control::for_reader;
use crate::dialogs::lent::because;

pub const MODULE: Module = Module { commands: COMMANDS, run };

const COMMANDS: &[UiCommand] = &[
    UiCommand {
        id: CONSOLE_COMMAND,
        label: "Macro Panel",
        menu: &["Window"],
        shortcut: Some("Cmd+Alt+M"),
        params: "{open?: bool, line?: string, input?: string, clear?: bool, copy?: bool} show or hide the Command Console (with no parameters: show it). line: run it as Return in the console does: a command id then JSON parameters (`glyph.newGlyph {\"name\": \"a.alt\"}`), or a run-style line (`run --cmd ID --params JSON`, the pair repeated for several engine commands, which run as one step: if one fails, none takes effect); at most 1 MiB. The line joins the history, and each command it runs, with its result or error, joins the log. input: put this text in the input line. clear: empty the log pane (the session's command log keeps its entries). copy: put the log pane's text on the clipboard",
    },
    UiCommand {
        id: "app.commandPalette",
        label: "Commands…",
        menu: &["Help"],
        shortcut: Some("Cmd+Shift+P"),
        params: "{} open the search over the commands in the menus, in the window with places over everything; Return runs the one picked",
    },
    UiCommand {
        id: "app.about",
        label: "About GlyphCraft",
        menu: &["Help"],
        shortcut: None,
        params: "{} show the version, the graphics backend and the licenses of GlyphCraft and of what it ships",
    },
];

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    match command.id.as_str() {
        CONSOLE_COMMAND => console_command(app, &command.params),
        "app.commandPalette" if app.places.is_some() => crate::places::commands::search(app),
        "app.commandPalette" => {
            if app.view.commands.palette.is_empty() {
                app.view.commands.palette = console::palette_entries();
            }
            app.view.commands.palette_open = true;
            Ok(())
        }
        "app.about" => {
            if app.view.commands.about == About::Closed {
                app.view.commands.about = About::Open;
            }
            Ok(())
        }
        other => Err(format!("no command-surface command `{other}`")),
    }
}

fn flag(params: &Value, key: &str) -> Result<Option<bool>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(on)) => Ok(Some(*on)),
        Some(_) => Err(format!("`{key}` must be true or false")),
    }
}

fn text<'a>(params: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.len() <= MAX_LINE_BYTES => Ok(Some(s)),
        Some(Value::String(_)) => Err(format!("`{key}` has at most {MAX_LINE_BYTES} bytes")),
        Some(_) => Err(format!("`{key}` must be a string")),
    }
}

/// Why a line was refused to the person who pressed Enter.
const LINE_LENT: &str = "An agent wrote this line, so it reaches only the agent's folders: write it yourself to use yours";

fn console_command(app: &mut GlyphCraftApp, params: &Value) -> Result<(), String> {
    let open = flag(params, "open")?;
    let line = text(params, "line")?;
    let input = text(params, "input")?;
    let clear = flag(params, "clear")?.unwrap_or(false);
    let copy = flag(params, "copy")?.unwrap_or(false);
    let only_open = line.is_none() && input.is_none() && !clear && !copy;
    if let Some(open) = open.or(only_open.then_some(true)) {
        let shown = app.view.workspace.layout().panel_state(&PanelId::CommandConsole) != PanelState::Hidden;
        if shown != open {
            dock::toggle(&mut app.view.workspace, PanelId::CommandConsole);
        }
    }
    if let Some(input) = input {
        let console = &mut app.view.commands.console;
        // The same text stays whose it is.
        if console.input != input {
            console.input_by = Reader::here();
        }
        console.input = input.to_string();
    }
    if clear {
        app.view.commands.console.shown_from = app.session.extensions().log.next_seq();
    }
    if let Some(line) = line {
        let console = &mut app.view.commands.console;
        let lent = !console.input_by.is_free() && console.input == line && Reader::here().is_free();
        let rights = if lent { console.input_by.scope() } else { file_access::scope() };
        console.input.clear();
        // The outcome is in the log the pane shows; the status line gets the error too.
        for_reader(app, &rights, |app| console::run_line(app, line)).map_err(|e| because(e, &rights, LINE_LENT))?;
    }
    if copy {
        let from = app.view.commands.console.shown_from;
        app.view.commands.console.copy_out = Some(console::pane_text(&app.session.extensions().log, from));
    }
    Ok(())
}
