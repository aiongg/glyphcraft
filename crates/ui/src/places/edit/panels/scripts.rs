//! The panel Scripts (card B3): the scripts of the scripts folder, the text of the one that is chosen, a line that runs one
//! command, and what the scripts and that line did. A script is a macro file; its text, its run and recording are the
//! Macro Panel's (`shell::macro_editor`).
//!
//! The editor is one for the window, and so is what it says of its text (`app::script_texts`): a text that the folder
//! lacks stands in the list until one saves or deletes it, also after a restart.

use std::sync::Arc;

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use craft::ui::runtime::focus::{self, FocusRequest};
use craft::ui::text::TextField;
use egui::{Align, FontFamily, FontId, Key, Layout, Modifiers, Rect, Role, ScrollArea, Sense, Shape, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_engine::extensions::MacroEntry;
use glyphcraft_engine::file_access;
use glyphcraft_engine::log::{LogEntry, LogKind};
use glyphcraft_engine::macros::{Macro, file_stem};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::super::frame::panels::{Body, PanelDef, Stands};
use super::super::{Edit, refused};
use crate::app::console::{CONSOLE_COMMAND, ConsoleState, MAX_LINE_BYTES, Suggestion, complete};
use crate::app::menus_dynamic::runs_macro;
use crate::app::models::console::ConsoleModel;
use crate::app::notices::written;
use crate::app::plain_text;
use crate::app::script_texts::Which;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg};
use crate::panels::command_console::{ConsoleWords, editor_field};
use crate::panels::font_info::code_editor::paint_numbers;
use crate::places::kit::panel::{
    Button, HeadIcon, IconButton, MenuRow, Row, RowTurn, Text, body_and_foot, empty, list, long_list, one, popover, shut,
};
use crate::places::kit::{self, Icon, Way, bare_scroll, lay_line, way};
use crate::places::tokens::{Look, font, part, size};
use crate::places::{PlaceCx, inset};
use crate::shell::dock::PanelId;
use crate::shell::macro_editor::{self, EXTENSION, line_count};

pub const DEF: PanelDef =
    PanelDef::new("edit.scripts", |w| &w.edit_scripts, |w| &w.edit_scripts_for, "script", Stands::Window(Some("window.macroPanel")), Body::Own(show))
        .reads(&[PanelId::CommandConsole])
        .menu(rows, picked);

craft::ui::words! {
    /// The words of the panel Scripts, beside those of the Command Console.
    pub struct ScriptWords {
        new: "glyphcraftScripts.new" = "New Script";
        name: "glyphcraftScripts.name" = "Script Name";
        add: "glyphcraftScripts.add" = "Add";
        run: "glyphcraftScripts.run" = "Run Script";
        delete: "glyphcraftScripts.delete" = "Delete Script";
        record: "glyphcraftScripts.record" = "Record Script";
        folder: "glyphcraftScripts.folder" = "Open Script Folder";
        save: "glyphcraftScripts.save" = "Save Script";
        save_as: "glyphcraftScripts.saveAs" = "Save Script As…";
        open: "glyphcraftScripts.open" = "Open Script…";
        run_lines: "glyphcraftScripts.runLines" = "Run Selected Lines";
        clear: "glyphcraftScripts.clear" = "Clear Log";
        copy: "glyphcraftScripts.copy" = "Copy Log";
        /// A text that is no script of the folder.
        untitled: "glyphcraftScripts.untitled" = "Untitled Script";
        /// The second such text and those after it.
        untitled_more: template "glyphcraftScripts.untitledMore" = "Untitled Script {n}";
        unsaved: "glyphcraftScripts.unsaved" = "Not saved";
        none: "glyphcraftScripts.none" = "No scripts";
        /// What a script did, after its name.
        changed: template "glyphcraftScripts.changed" = "{script}: changed";
        same: template "glyphcraftScripts.same" = "{script}: nothing changed";
        /// After Delete Script took only the text away.
        file_stays: "glyphcraftScripts.fileStays" = "The script file can’t be read and stays in the folder";
        /// Why the text was not saved.
        no_script: "glyphcraftScripts.noScript" = "The text is no script of the folder";
        no_folder: "glyphcraftScripts.noFolder" = "There is no script folder";
        folder_name: "glyphcraftScripts.folderName" = "The name of the script folder can’t be read";
    }
}

/// The rows of the panel's menu.
const RECORD: &str = "scripts.record";
const FOLDER: &str = "scripts.folder";
const SAVE: &str = "scripts.save";
const SAVE_AS: &str = "scripts.saveAs";
const OPEN: &str = "scripts.open";
const RUN_LINES: &str = "scripts.runLines";
const CLEAR: &str = "scripts.clear";
const COPY: &str = "scripts.copy";
/// The icon of a row.
const RUN: &str = "run";

/// Rows of the list, lines of the text and lines of the log that show at once; more of them scroll.
const LISTED: usize = 8;
const LINES: std::ops::RangeInclusive<usize> = 3..=14;
const LOGGED: std::ops::RangeInclusive<usize> = 1..=8;
/// The height of a line of the log, how many lines are kept, and how much of one is drawn.
const LINE: f32 = 20.0;
const KEPT: usize = 500;
const DRAWN: usize = 400;
/// Most suggestions under the command line, and how many passes the line waits for the keyboard after one was taken.
const SUGGESTED: usize = 6;
const WAITS: u8 = 6;

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {
    /// The script that was made and is chosen as soon as the folder lists it.
    made: Option<String>,
    /// The name in the popover of a new script.
    name: String,
    /// What the menu says, which is asked for without the session at hand.
    recording: bool,
    script: bool,
    unsaved: bool,
    steps: bool,
    /// What the scripts did, oldest first, the state of the window's log it was read from, and the language it is in.
    log: Vec<String>,
    read: Option<(u64, u64, Option<u64>)>,
    /// The lines the last selection in the text touches.
    lines: Option<(usize, usize)>,
    line: CommandLine,
}

/// The line that runs one command. What it can go on with stands under it in the panel: a list in a window of its own would
/// take the keyboard from it.
#[derive(Default)]
struct CommandLine {
    /// It had the keyboard in the last pass.
    held: bool,
    /// The suggestions show: it has the keyboard, or one of them is being pressed.
    open: bool,
    /// The one the arrows went to.
    at: Option<usize>,
    /// The text it gets, with the caret after it, once it has the keyboard, and for how many passes it waits.
    put: Option<(String, u8)>,
}

/// What was done in the panel.
enum Act {
    Choose(Which),
    Run(Which),
    New,
    Delete,
}

fn rows(edit: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let state = &edit.panels.scripts;
    let words = Env::of(ui).words::<ScriptWords>();
    vec![
        MenuRow::new(RECORD, words.record.as_str()).on(state.recording),
        MenuRow::new(FOLDER, words.folder.as_str()).key("Ctrl Shift Y"),
        MenuRow::Line,
        MenuRow::new(SAVE, words.save.as_str()).off(!state.script || !state.unsaved || !state.steps),
        MenuRow::new(SAVE_AS, words.save_as.as_str()).off(!state.steps),
        MenuRow::new(OPEN, words.open.as_str()),
        MenuRow::Line,
        MenuRow::new(RUN_LINES, words.run_lines.as_str()).off(state.lines.is_none()),
        MenuRow::new(CLEAR, words.clear.as_str()).off(state.log.is_empty()),
        MenuRow::new(COPY, words.copy.as_str()).off(state.log.is_empty()),
    ]
}

fn picked(edit: &mut Edit, id: &'static str, cx: &mut PlaceCx<'_>) {
    let state = &mut edit.panels.scripts;
    match id {
        RECORD => cx.edit(CommandRef::with_params("macroPanel.record", json!({ "on": !state.recording }))),
        FOLDER => cx.fire(CommandRef::new("script.openScriptsFolder")),
        SAVE => {
            if let Err(why) = state.save(cx.old_window()) {
                let why = refused(cx, &why);
                cx.say(why);
            }
        }
        SAVE_AS => cx.edit(CommandRef::new("macroPanel.save")),
        OPEN => cx.edit(CommandRef::new("macroPanel.open")),
        RUN_LINES => {
            if let Some((first, last)) = state.lines {
                cx.edit(CommandRef::with_params("macroPanel.runSelection", json!({ "first": first, "last": last })));
            }
        }
        CLEAR => cx.edit(CommandRef::with_params("window.macroPanel", json!({ "clear": true }))),
        COPY => {
            if let Some(ctx) = &cx.old_window().window {
                ctx.copy_text(state.log.join("\n"));
            }
        }
        _ => {}
    }
}

impl State {
    /// Goes along with what happened outside of the panel: a script went from the folder or came to it.
    fn follow(&mut self, app: &mut GlyphCraftApp) -> Result<(), String> {
        if matches!(app.view.commands.console.scripts.on(), Which::Script(path) if !lists(app, path)) {
            app.view.commands.console.lost_file();
        }
        match self.made.take() {
            Some(path) if lists(app, &path) => {
                let on = script(&app.session.extensions().macros, app.view.commands.console.scripts.on());
                if on.is_none_or(|on| on == path) && has_text(&path, app) {
                    // The script was made of this text.
                    app.view.commands.console.drop_text();
                }
                choose(&Which::Script(path), app)
            }
            made => {
                self.made = made;
                Ok(())
            }
        }
    }

    /// Reads the log again once something ran, it was cleared or the window has another language.
    fn read_log(&mut self, app: &GlyphCraftApp, words: &ScriptWords, t: &Tongue) {
        let (log, console) = (&app.session.extensions().log, &app.view.commands.console);
        let now = (log.next_seq(), console.shown_from, t.generation());
        if self.read == Some(now) {
            return;
        }
        self.read = Some(now);
        let font = app.session.active().map(|doc| Arc::clone(&doc.font));
        let did = |entry: &LogEntry| did(entry, console.typed.contains(&entry.seq), font.as_deref(), words, t);
        self.log = log.from_seq(console.shown_from).filter_map(did).collect();
        let over = self.log.len().saturating_sub(KEPT);
        self.log.drain(..over);
    }

    /// Writes the text to the file of its script.
    fn save(&mut self, app: &mut GlyphCraftApp) -> Result<(), String> {
        let (extensions, english) = (app.session.extensions(), ScriptWords::english());
        let path = script(&extensions.macros, app.view.commands.console.scripts.on()).ok_or(english.no_script.as_str())?;
        let file = extensions.macros_dir.as_ref().ok_or(english.no_folder.as_str())?.join(path);
        macro_editor::save(app, file.to_str().ok_or(english.folder_name.as_str())?)?;
        app.view.commands.console.wrote_file();
        // What runs is what was read from the folder.
        app.session.execute("script.reloadScripts", &json!({})).map(drop).map_err(|e| e.to_string())
    }

    /// Makes a script called as the popover says: of the text that is no script, else an empty one.
    fn make(&mut self, cx: &mut PlaceCx<'_>) -> Result<(), String> {
        let name = std::mem::take(&mut self.name).trim().to_string();
        if name.is_empty() {
            return Ok(());
        }
        let app = cx.old_window();
        let console = &app.view.commands.console;
        let loose = script(&app.session.extensions().macros, console.scripts.on()).is_none() && line_count(&console.editor) > 0;
        let steps = if loose { macro_editor::steps(&console.editor, &console.editor_macro)? } else { Vec::new() };
        if loose && console.rights_of_text() != file_access::scope() {
            return Err(macro_editor::TEXT_LENT.into());
        }
        let path = format!("{name}.{EXTENSION}");
        // One that is there already stays: the command says so.
        self.made = (!lists(app, &path)).then_some(path);
        cx.run("script.saveActionSet", json!({ "name": name, "steps": steps }));
        Ok(())
    }
}

/// What an entry of the window's log says here: that a script ran, a line a script wrote, or a command that was `typed` in
/// this panel, with its answer. `None` for the commands of the window.
fn did(entry: &LogEntry, typed: bool, font: Option<&Font>, words: &ScriptWords, t: &Tongue) -> Option<String> {
    let LogKind::Command { command, result, error, .. } = &entry.kind else { return Some(entry.to_line()) };
    if !runs_macro(command) {
        return typed.then(|| entry.to_line());
    }
    if let Some(error) = error {
        // It begins with the id of the command that ran the script, which says nothing about the script.
        let why = error.strip_prefix(command.as_str()).and_then(|rest| rest.strip_prefix(": ")).unwrap_or(error);
        return Some(plain_text::refusal(t, &why.replace(['\n', '\r'], " "), None));
    }
    let reply = result.as_ref()?;
    written(t, font, command, reply).map(|said| plain_text::notice(t, &said, font)).or_else(|| {
        let title = reply.get("title").and_then(Value::as_str)?;
        let said = if reply.get("changed").and_then(Value::as_bool) == Some(false) { &words.same } else { &words.changed };
        Some(said.fill(&[("script", title)]))
    })
}

/// Whether the folder has the script at `path`.
fn lists(app: &GlyphCraftApp, path: &str) -> bool {
    app.session.extensions().macros.iter().any(|entry| entry.path == path)
}

/// The path of the script `which`, when it is one of `entries` that can be read. Any other text is loose.
fn script<'a>(entries: &[MacroEntry], which: &'a Which) -> Option<&'a str> {
    let Which::Script(path) = which else { return None };
    entries.iter().any(|entry| entry.path == *path && entry.error.is_none()).then_some(path.as_str())
}

/// Puts the text of `which` into the editor. The text that was there waits while it is not saved.
fn choose(which: &Which, app: &mut GlyphCraftApp) -> Result<(), String> {
    if app.view.commands.console.scripts.on() == which {
        return Ok(());
    }
    let file = match which {
        Which::Script(path) if lists(app, path) => match read(path, app) {
            // The text one left is there without its file.
            Err(_) if app.view.commands.console.scripts.waits(which) => Default::default(),
            read => read?,
        },
        _ => Default::default(),
    };
    app.view.commands.console.choose(which, file)
}

/// Runs `which` as its text says, saved or not.
fn run(which: &Which, cx: &mut PlaceCx<'_>) -> Result<(), String> {
    let app = cx.old_window();
    choose(which, app)?;
    let unsaved = app.view.commands.console.unsaved();
    match script(&app.session.extensions().macros, which).filter(|_| !unsaved) {
        Some(path) => cx.fire(CommandRef::with_params("script.run", json!({ "macro": path }))),
        None => cx.edit(CommandRef::new("macroPanel.runAll")),
    }
    Ok(())
}

/// Whether the script at `path` does what the text in the editor says.
fn has_text(path: &str, app: &mut GlyphCraftApp) -> bool {
    let console = &app.view.commands.console;
    let Ok(steps) = macro_editor::steps(&console.editor, &console.editor_macro) else { return false };
    let lines: Vec<String> = steps.iter().map(macro_editor::line_of).collect();
    read(path, app).is_ok_and(|(text, _)| text == lines.join("\n"))
}

/// What was typed in this pass goes into the text it was typed in, before another one takes its place.
fn settle(app: &mut GlyphCraftApp) {
    let mut typed = None;
    app.sent.retain(|msg| match msg {
        Msg::Shell(command) if command.id.as_str() == "macroPanel.setText" => {
            typed = command.params.get("text").and_then(Value::as_str).map(str::to_string);
            false
        }
        _ => true,
    });
    if let Some(typed) = typed {
        app.view.commands.console.editor = typed;
        app.view.commands.console.lend_text();
    }
}

/// The texts that stand over the scripts of the folder, each with what its file said.
fn loose<'a>(texts: &'a ConsoleState, entries: &[MacroEntry]) -> Vec<(&'a Which, &'a Macro)> {
    let on = (!texts.editor.trim().is_empty()).then_some((texts.scripts.on(), &texts.editor_macro));
    let waiting = texts.scripts.waiting().iter().map(|text| (&text.which, &text.header));
    let mut all: Vec<_> = waiting.chain(on).filter(|(which, _)| script(entries, which).is_none()).collect();
    all.sort_by(|one, other| one.0.cmp(other.0));
    all
}

/// What a text that is no script of the folder is called.
pub fn title(which: &Which, header: &Macro, words: &ScriptWords) -> String {
    if !header.title.trim().is_empty() {
        return header.title.clone();
    }
    match which {
        Which::Script(path) => file_stem(path).to_string(),
        Which::Loose(0 | 1) => words.untitled.as_str().to_string(),
        Which::Loose(n) => words.untitled_more.fill(&[("n", n.to_string().as_str())]),
    }
}

/// The text of the script at `path`, a line for each step, and what else its file says.
fn read(path: &str, app: &mut GlyphCraftApp) -> Result<(String, Macro), String> {
    let mut read = app.session.query("script.readText", &json!({ "macro": path })).map_err(|e| e.to_string())?;
    let mut header = read.get_mut("header").map(Value::take).unwrap_or_else(|| json!({}));
    if let Some(map) = header.as_object_mut() {
        map.insert("steps".into(), json!([]));
    }
    let header = Macro::from_value(&header).map_err(|e| e.to_string())?;
    Ok((read.get("text").and_then(Value::as_str).unwrap_or_default().to_string(), header))
}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<ScriptWords>();
    let console = Env::of(ui).words::<ConsoleWords>();
    let state = &mut edit.panels.scripts;
    if let Err(why) = state.follow(cx.old_window()) {
        let why = refused(cx, &why);
        cx.say(why);
    }
    let app = cx.old_window();
    state.read_log(app, &words, &Tongue::of(ui));
    let model: &ConsoleModel = &app.models.console;
    let texts = &app.view.commands.console;
    let entries = &app.session.extensions().macros;
    state.recording = model.recording;
    state.script = script(entries, texts.scripts.on()).is_some();
    state.unsaved = texts.unsaved();
    state.steps = !texts.editor.trim().is_empty();

    let mut sent = Vec::new();
    let mut lines = None;
    let mut name = std::mem::take(&mut state.name);
    let mut line = std::mem::take(&mut state.line);
    let body = |ui: &mut Ui| {
        let act = inset(ui, part::SIDE, |ui| scripts(ui, &words, state, texts, entries));
        lines = code(ui, &console, model, texts.scripts.on(), &mut sent);
        inset(ui, part::SIDE, |ui| {
            ui.add_space(part::M);
            line.show(ui, &console, model, &mut sent);
            ui.add_space(part::M);
        });
        log(ui, &state.log);
        act
    };
    let (act, pressed) = body_and_foot(ui, "edit.scripts", body, |ui| below(ui, &words, state, texts.scripts.on(), &mut name));
    state.name = name;
    state.line = line;
    state.lines = lines;
    app.sent.extend(sent);

    let Some(act) = act.or(pressed) else { return };
    settle(app);
    let done = match act {
        Act::Choose(which) => choose(&which, app),
        Act::Run(which) => run(&which, cx),
        Act::New => state.make(cx),
        Act::Delete => {
            let path = script(&app.session.extensions().macros, app.view.commands.console.scripts.on()).map(str::to_string);
            match path {
                // The text goes once the file has gone, as [`State::follow`] sees it; a changed one stays.
                Some(path) => cx.run("pluginManager.remove", json!({ "id": path })),
                None => {
                    let unread = matches!(app.view.commands.console.scripts.on(), Which::Script(path) if lists(app, path));
                    app.view.commands.console.drop_text();
                    if unread {
                        cx.say(words.file_stays.as_str());
                    }
                }
            }
            Ok(())
        }
    };
    if let Err(why) = done {
        let why = refused(cx, &why);
        cx.say(why);
    }
    // The text that shows comes with the next pass.
    ui.ctx().request_repaint();
}

/// The scripts of the folder, under the texts that are none of them.
fn scripts(ui: &mut Ui, words: &ScriptWords, state: &State, texts: &ConsoleState, entries: &[MacroEntry]) -> Option<Act> {
    let loose = loose(texts, entries);
    let count = entries.len() + loose.len();
    if count == 0 {
        empty(ui, words.none.as_str());
        return None;
    }
    let mut act = None;
    long_list(ui, "scripts", part::row() * LISTED as f32, count, |ui, nth| {
        let entry = nth.checked_sub(loose.len()).and_then(|at| entries.get(at));
        let (which, title) = match (entry, loose.get(nth)) {
            (Some(entry), _) => (Which::Script(entry.path.clone()), entry.title.clone()),
            (None, Some((which, header))) => ((*which).clone(), title(which, header, words)),
            (None, None) => return,
        };
        // One that cannot be read is off: a text one has of it stands over the scripts.
        let on = *texts.scripts.on() == which && entry.is_none_or(|entry| entry.error.is_none());
        let id = (entry.is_some(), &which);
        let mut row = Row::new(id, &title).icon(Icon::Script).on(on).icons(vec![HeadIcon::new(RUN, Icon::Play, words.run.as_str())]);
        if let Some((folder, _)) = entry.and_then(|entry| entry.path.rsplit_once('/')) {
            row = row.quiet(folder);
        }
        let why = entry.and_then(|entry| entry.error.as_deref()).map(|why| plain_text::refusal(&Tongue::of(ui), why, None));
        if let Some(why) = &why {
            row = row.off(true).sign(Icon::Fault, Look::of(ui).bad, why);
        } else if (on && state.unsaved) || (!on && texts.scripts.waits(&which)) {
            row = row.sign(Icon::Changed, Look::of(ui).unsaved, words.unsaved.as_str());
        }
        let (response, turn) = row.show(ui);
        if let Some(about) = entry.map(|entry| entry.description.trim()).filter(|about| !about.is_empty()) {
            let _ = response.on_hover_text(about);
        }
        match turn {
            Some(RowTurn::Icon(_)) => act = Some(Act::Run(which)),
            Some(RowTurn::Press(_) | RowTurn::Open) => act = Some(Act::Choose(which)),
            _ => {}
        }
    });
    act
}

/// The text of the command line with `suggestion` in place of what is being typed at its end.
fn with(input: &str, start: usize, suggestion: &Suggestion) -> Option<String> {
    Some(format!("{}{}", input.get(..start)?, suggestion.insert()?))
}

impl CommandLine {
    fn show(&mut self, ui: &mut Ui, words: &ConsoleWords, model: &ConsoleModel, sent: &mut Vec<Msg>) {
        let send = |params: Value| Msg::Shell(CommandRef::with_params(CONSOLE_COMMAND, params));
        let found = complete(&model.docs, &model.glyphs, &model.history, &model.input);
        // What is typed whole has nothing to go on with.
        let new = |item: &&Suggestion| model.input.get(found.start..) != Some(item.text.as_str());
        let items: Vec<&Suggestion> = if self.open { found.items.iter().filter(new).take(SUGGESTED).collect() } else { Vec::new() };
        self.at = self.at.filter(|at| *at < items.len());
        // Before the field, which would keep them.
        let last = items.len().saturating_sub(1);
        let hit = |key: Key, on: bool| on && ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if hit(Key::ArrowDown, !items.is_empty()) {
            self.at = Some(self.at.map_or(0, |at| (at + 1).min(last)));
        }
        if hit(Key::ArrowUp, self.at.is_some()) {
            self.at = self.at.and_then(|at| at.checked_sub(1));
        }
        let mut taken = if hit(Key::Enter, self.at.is_some()) { self.at } else { None };

        let mut field = TextField::new(words.input.clone(), Bind::given(model.input.clone()))
            .placeholder(words.input.clone())
            .mono()
            .sizing(Sizing::FillWidth)
            .limit(MAX_LINE_BYTES)
            .submits();
        if let Some((text, waits)) = self.put.take() {
            if self.held {
                field = field.select_all(true).replace_selection(text);
            } else {
                field = field.request_focus(FocusRequest::Take);
                self.put = waits.checked_sub(1).map(|waits| (text, waits));
            }
            ui.ctx().request_repaint();
        }
        let out = field.show(ui);
        let text = out.events.value().cloned();
        if out.submitted {
            let line = text.unwrap_or_else(|| model.input.clone());
            if !line.trim().is_empty() {
                sent.push(send(json!({ "line": line })));
            }
        } else if let Some(text) = text.filter(|text| *text != model.input) {
            self.at = None;
            sent.push(send(json!({ "input": text })));
        }
        // Tab takes the first one.
        if out.left_by_tab == Some(true) && !items.is_empty() && !model.input.trim().is_empty() {
            taken = Some(self.at.unwrap_or(0));
        }
        self.held = out.response.has_focus() || focus::has(ui.ctx(), out.response.id);
        let pressing = self.open && ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
        if !items.is_empty() {
            ui.add_space(part::XS);
            let face = |item: &Suggestion| item.text.chars().take(DRAWN).collect::<String>();
            list(ui, |ui| {
                for (nth, item) in items.iter().enumerate() {
                    if Row::new(("suggestion", nth), &face(item)).on(self.at == Some(nth)).show(ui).1.is_some() {
                        taken = Some(nth);
                    }
                }
            });
        } else if let Some(doc) = &model.doc {
            // What the command takes, on one line; all of it is in the tooltip.
            let rect = ui.allocate_space(vec2(ui.available_width(), size::line(LINE))).1;
            let response = ui.interact(rect, ui.scope_id().with("command doc"), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, doc.as_str()));
            lay_line(ui, rect.left_center(), doc, font(size::SMALL), Look::of(ui).quiet, rect.width());
            response.on_hover_text(doc.as_str());
        }
        if let Some(text) = taken.and_then(|nth| items.get(nth)).and_then(|item| with(&model.input, found.start, item)) {
            sent.push(send(json!({ "input": text })));
            self.put = Some((text, WAITS));
            self.at = None;
            ui.ctx().request_repaint();
        }
        let open = self.held || pressing;
        if std::mem::replace(&mut self.open, open) != open {
            ui.ctx().request_repaint();
        }
    }
}

/// The face of the text and of the log.
fn mono() -> FontId {
    FontId::new(font(part::TEXT).size, FontFamily::Monospace)
}

/// The text of `on` with the numbers of its lines, which stand at its left in every language, as code does. Gives the lines its
/// last selection touches.
fn code(ui: &mut Ui, words: &ConsoleWords, model: &ConsoleModel, on: &Which, sent: &mut Vec<Msg>) -> Option<(usize, usize)> {
    let look = Look::of(ui);
    let count = line_count(&model.editor).max(1);
    let face = mono();
    let digits = count.ilog10().max(1) + 1;
    let wide = ui.ctx().fonts_mut(|fonts| fonts.glyph_width(&face, '0')) * digits as f32;
    let all = ui.available_rect_before_wrap();
    let end = all.left() + part::SIDE + wide;
    let ground = ui.painter().add(Shape::Noop);
    let room = Rect::from_min_max(pos2(end + part::XS, all.top() + part::M), pos2(all.right() - part::SIDE, all.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(room).layout(Layout::top_down(Align::Min)));
    // Each script has a field of its own, so that undoing in it never brings back the text of another.
    let rows = count.clamp(*LINES.start(), *LINES.end());
    let (field, lines) = child.push_id(("script", on), |ui| editor_field(ui, words, model, rows, sent)).inner;
    paint_numbers(ui, &field, end, &face, look.quiet);
    let rect = Rect::from_min_max(all.min, pos2(all.right(), field.rect.bottom() + part::M));
    ui.painter().set(ground, Shape::rect_filled(rect, 0.0, look.paper));
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, look.rule());
    ui.allocate_space(rect.size());
    lines
}

/// What the scripts did, a line each, the newest in view. Nothing before one ran.
fn log(ui: &mut Ui, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let look = Look::of(ui);
    let tall = size::line(LINE);
    let shown = lines.len().clamp(*LOGGED.start(), *LOGGED.end());
    let rect = ui.allocate_space(vec2(ui.available_width(), tall * shown as f32 + 2.0 * part::M)).1;
    ui.painter().rect_filled(rect, 0.0, look.paper);
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, look.rule());
    let inside = rect.shrink2(vec2(part::SIDE, part::M));
    let face = mono();
    kit::part(ui, inside, "scripts.log", Layout::top_down(Align::Min), |ui| {
        bare_scroll(ui);
        let scroll = ScrollArea::vertical().id_salt("scripts.log").auto_shrink([false, false]).stick_to_bottom(true);
        scroll.show_rows(ui, tall, lines.len(), |ui, seen| {
            for (nth, line) in lines.iter().enumerate().skip(seen.start).take(seen.len()) {
                let rect = ui.allocate_space(vec2(ui.available_width(), tall)).1;
                let response = ui.interact(rect, ui.scope_id().with(nth), Sense::hover());
                let line: String = line.chars().take(DRAWN).collect();
                response.widget_info(|| WidgetInfo::labeled(Role::Label, true, line.as_str()));
                // Lines of code begin at the left.
                way::as_it_is(|| lay_line(ui, rect.left_center(), &line, face.clone(), look.quiet, rect.width()));
            }
        });
    });
}

/// The bottom row: a new script, running and deleting the one that is chosen.
fn below(ui: &mut Ui, words: &ScriptWords, state: &State, on: &Which, name: &mut String) -> Option<Act> {
    let line = ui.available_rect_before_wrap();
    let side = part::slot();
    let square = |x: f32| Way::of(line).rect(Rect::from_min_size(pos2(x, line.center().y - side / 2.0), vec2(side, side)));
    let left = line.left() + part::S;
    let mut act = None;
    let plus = IconButton::new(Icon::Plus, words.new.as_str()).show(ui, square(left));
    let mut made = false;
    popover(ui, &plus, words.new.as_str(), part::LEAST - 2.0 * part::SIDE, |ui| {
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let rect = one(ui);
        let entered = Text::new(words.name.as_str(), Some(name.as_str())).placeholder(words.name.as_str()).show(ui, rect);
        let typed = entered.is_some();
        if let Some(entered) = entered {
            *name = entered;
        }
        let rect = one(ui);
        // The name is entered as the field is left, which a press on the button does.
        made |= Button::new(words.add.as_str()).main().show(ui, rect).clicked() || (enter && typed);
    });
    if made && !name.trim().is_empty() {
        shut(ui, &plus);
        act = Some(Act::New);
    }
    if IconButton::new(Icon::Play, words.run.as_str()).off(!state.steps).show(ui, square(left + side)).clicked() {
        act = Some(Act::Run(on.clone()));
    }
    let nothing = matches!(on, Which::Loose(_)) && !state.steps;
    if IconButton::new(Icon::Trash, words.delete.as_str()).off(nothing).show(ui, square(line.right() - part::S - side)).clicked() {
        act = Some(Act::Delete);
    }
    act
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use serde_json::{Value, json};

    use crate::app::Msg;
    use crate::app::user_store::UserStore;
    use crate::places::testing::{element, enter, font, found, go, press, said, started};
    use crate::testing::TestApp;

    const WIDE: &str = r#"spacing.setWidth {"glyphs":["n"],"value":710}"#;
    /// A text that belongs to no script.
    const NOTE: &str = r#"spacing.setWidth {"glyphs":["o"],"value":333}"#;

    /// The panel over a scripts folder of its own with the scripts `Qa Wide` and `Qa Empty`.
    fn panel(name: &str) -> (TestApp, PathBuf) {
        let folder = std::env::temp_dir().join(format!("glyphcraft-ui-scripts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut t = started();
        show(&mut t, &folder);
        (t, folder)
    }

    /// Shows the panel over `folder`, with the two scripts in it.
    fn show(t: &mut TestApp, folder: &Path) {
        go(t, json!({"place": "edit", "glyph": "n"}));
        t.app.session.extensions_mut().macros_dir = Some(folder.to_path_buf());
        if folder.join("Qa Wide.fcmacro").exists() {
            t.ok("engine.execute", json!({"command": "script.reloadScripts", "params": {}}));
        } else {
            let step = json!({"command": "spacing.setWidth", "params": {"glyphs": ["n"], "value": 710}});
            t.ok("engine.execute", json!({"command": "script.saveActionSet", "params": {"name": "Qa Wide", "steps": [step]}}));
            t.ok("engine.execute", json!({"command": "script.saveActionSet", "params": {"name": "Qa Empty", "steps": []}}));
        }
        t.frames(3);
        // The window may have opened with the panel, and the command would close it.
        if found(t, "New Script").is_none() {
            t.ok("engine.execute", json!({"command": "window.macroPanel", "params": {}}));
        }
        t.frames(6);
    }

    /// The layout file of one computer.
    #[derive(Clone, Default)]
    struct Disk(Arc<Mutex<Option<Value>>>);

    impl UserStore for Disk {
        fn load(&mut self, _: &mut Session) -> Vec<String> {
            Vec::new()
        }

        fn load_layout(&mut self) -> (Option<Value>, Vec<String>) {
            (self.0.lock().unwrap().clone(), Vec::new())
        }

        fn keep_layout(&mut self, layout: Value) {
            *self.0.lock().unwrap() = Some(layout);
        }

        fn save_if_changed(&mut self, _: &Session) -> Option<String> {
            None
        }
    }

    /// The app started on `disk`, with the panel over `folder`.
    fn start(disk: &Disk, folder: &Path) -> TestApp {
        let options = crate::Options { new_window: true, user_store: Some(Box::new(disk.clone())), ..crate::Options::default() };
        let mut t = TestApp::window(options);
        t.app.session = font();
        t.frames(2);
        show(&mut t, folder);
        t
    }

    fn text(t: &TestApp) -> String {
        t.app.view.commands.console.editor.clone()
    }

    fn write(t: &mut TestApp, text: &str) {
        t.ok("engine.execute", json!({"command": "macroPanel.setText", "params": {"text": text}}));
        t.frames(3);
    }

    /// A script that is chosen shows its steps. A text that was changed and not saved is there again when one comes back to
    /// it, and is never put into another script.
    #[test]
    fn choosing_a_script_shows_its_steps_and_keeps_what_was_not_saved() {
        let (mut t, folder) = panel("choose");
        press(&mut t, "Qa Wide");
        assert_eq!(text(&t), WIDE);
        let changed = format!("{WIDE}\n{WIDE}");
        write(&mut t, &changed);
        press(&mut t, "Qa Empty");
        assert_eq!(text(&t), "");
        press(&mut t, "Qa Wide");
        assert_eq!(text(&t), changed);
        let file = std::fs::read_to_string(folder.join("Qa Empty.fcmacro")).unwrap();
        assert!(!file.contains("setWidth"), "{file}");
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Run Script runs the text one sees, also before it is saved.
    #[test]
    fn a_script_runs_as_its_text_says() {
        let (mut t, folder) = panel("run");
        let width = |t: &TestApp| t.app.session.font().unwrap().glyph("n").unwrap().layers[0].width;
        press(&mut t, "Qa Wide");
        press(&mut t, "Run Script");
        assert_eq!(width(&t), 710.0);
        write(&mut t, &WIDE.replace("710", "640"));
        press(&mut t, "Run Script");
        assert_eq!(width(&t), 640.0);
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Under the text stands what a script did and what a typed command answered, but nothing of what the window ran.
    #[test]
    fn the_log_has_what_scripts_and_typed_commands_did() {
        let (mut t, folder) = panel("log");
        assert!(found(&mut t, "script.saveActionSet").is_none());
        press(&mut t, "Qa Wide");
        press(&mut t, "Run Script");
        assert!(found(&mut t, "Qa Wide: ").is_some());
        t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["o"], "value": 505}}));
        t.frames(3);
        assert!(found(&mut t, "spacing.setWidth").is_none());
        let line = r#"spacing.setWidth {"glyphs":["o"],"value":515}"#;
        t.ok("engine.execute", json!({"command": "window.macroPanel", "params": {"line": line}}));
        t.frames(3);
        assert!(found(&mut t, line).is_some());
        let _ = std::fs::remove_dir_all(folder);
    }

    /// The command line takes every letter while the panel suggests how to go on, and a press on a suggestion or Tab puts it
    /// in, with the caret after it.
    #[test]
    fn the_command_line_keeps_the_keyboard_while_it_suggests() {
        let (mut t, folder) = panel("line");
        let input = |t: &TestApp| t.app.view.commands.console.input.clone();
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let line = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Command").unwrap()["id"].clone();
        t.ok("ui.click", json!({"element": line}));
        t.frames(3);
        for c in "spacing.setWid".chars() {
            t.ok("ui.text", json!({"text": c.to_string()}));
            t.frames(2);
        }
        assert_eq!(input(&t), "spacing.setWid");
        press(&mut t, "spacing.setWidth");
        t.frames(8);
        assert_eq!(input(&t), "spacing.setWidth ");
        t.ok("ui.text", json!({"text": "{}"}));
        t.frames(3);
        assert_eq!(input(&t), "spacing.setWidth {}");
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Why a script could not run stands under its text.
    #[test]
    fn the_log_says_why_a_script_did_not_run() {
        let (mut t, folder) = panel("error");
        write(&mut t, "no.such {}");
        press(&mut t, "Run Script");
        t.frames(3);
        assert!(found(&mut t, "Line 1: ").is_some());
        let _ = std::fs::remove_dir_all(folder);
    }

    /// A new script is made of the text that is no script yet, and is chosen; Delete Script takes it out of the folder.
    #[test]
    fn a_new_script_takes_the_loose_text_and_can_be_deleted() {
        let (mut t, folder) = panel("new");
        write(&mut t, WIDE);
        press(&mut t, "New Script");
        enter(&mut t, "Script Name", "Qa Third");
        t.frames(6);
        let file = folder.join("Qa Third.fcmacro");
        assert!(std::fs::read_to_string(&file).unwrap().contains("spacing.setWidth"));
        assert_eq!(text(&t), WIDE);
        element(&mut t, "Qa Third");
        press(&mut t, "Delete Script");
        t.frames(3);
        assert!(!file.exists() && text(&t).is_empty());
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Delete Script takes the file, and what was changed in it and not saved stays.
    #[test]
    fn deleting_a_script_keeps_what_was_not_saved() {
        let (mut t, folder) = panel("delete-changed");
        press(&mut t, "Qa Wide");
        let changed = format!("{WIDE}\n{WIDE}");
        write(&mut t, &changed);
        press(&mut t, "Delete Script");
        t.frames(3);
        assert!(!folder.join("Qa Wide.fcmacro").exists());
        assert_eq!(text(&t), changed);
        let _ = std::fs::remove_dir_all(folder);
    }

    /// The text one has of a script whose file cannot be read goes, and Delete Script says that the file does not.
    #[test]
    fn deleting_the_text_of_an_unreadable_script_says_that_its_file_stays() {
        let (mut t, folder) = panel("delete-unread");
        press(&mut t, "Qa Wide");
        write(&mut t, &format!("{WIDE}\n{WIDE}"));
        let file = folder.join("Qa Wide.fcmacro");
        std::fs::write(&file, "nonsense").unwrap();
        t.ok("engine.execute", json!({"command": "script.reloadScripts", "params": {}}));
        t.frames(3);
        press(&mut t, "Delete Script");
        t.frames(3);
        assert!(file.exists() && text(&t).is_empty());
        assert!(said(&mut t).to_string().contains("stays in the folder"));
        let _ = std::fs::remove_dir_all(folder);
    }

    /// What was typed and not saved is there when the app starts again, until one deletes it: a text of no script, and what
    /// one changed in a script. The app may end without closing its window.
    #[test]
    fn what_was_not_saved_outlives_the_window() {
        let (t, folder) = panel("restart");
        drop(t);
        let disk = Disk::default();
        let mut t = start(&disk, &folder);
        write(&mut t, NOTE);
        press(&mut t, "Qa Wide");
        let changed = format!("{WIDE}\n{WIDE}");
        write(&mut t, &changed);
        drop(t);

        let mut t = start(&disk, &folder);
        press(&mut t, "Qa Wide");
        assert_eq!(text(&t), changed);
        press(&mut t, "Untitled Script");
        assert_eq!(text(&t), NOTE);
        drop(t);

        let mut t = start(&disk, &folder);
        assert_eq!(text(&t), NOTE, "it was in the editor");
        press(&mut t, "Delete Script");
        t.frames(3);
        drop(t);

        let mut t = start(&disk, &folder);
        assert!(text(&t).is_empty() && found(&mut t, "Untitled Script").is_none());
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Open Macro puts what no file has aside, and the list has it: a text of no script, and what one changed in a script.
    #[test]
    fn opening_a_file_leaves_the_text_that_was_there() {
        let (mut t, folder) = panel("open");
        let path = folder.join("Qa Wide.fcmacro");
        let open = |t: &mut TestApp| {
            let command = CommandRef::with_params("macroPanel.open", json!({ "path": path }));
            t.app.run_now(Msg::Shell(command), false).unwrap();
            t.frames(3);
            assert_eq!(text(t), WIDE);
        };
        write(&mut t, NOTE);
        open(&mut t);
        press(&mut t, "Qa Empty");
        let changed = NOTE.replace("333", "444");
        write(&mut t, &changed);
        open(&mut t);
        press(&mut t, "Untitled Script");
        assert_eq!(text(&t), NOTE);
        press(&mut t, "Qa Empty");
        assert_eq!(text(&t), changed);
        let _ = std::fs::remove_dir_all(folder);
    }

    /// A script that goes from the folder leaves what one changed in it, beside the text of no script that waits.
    #[test]
    fn a_changed_script_that_goes_from_the_folder_takes_no_text_with_it() {
        let (mut t, folder) = panel("gone");
        write(&mut t, NOTE);
        press(&mut t, "Qa Wide");
        let changed = format!("{WIDE}\n{WIDE}");
        write(&mut t, &changed);
        std::fs::remove_file(folder.join("Qa Wide.fcmacro")).unwrap();
        t.ok("engine.execute", json!({"command": "script.reloadScripts", "params": {}}));
        t.frames(3);
        assert_eq!(text(&t), changed);
        press(&mut t, "Qa Empty");
        press(&mut t, "Untitled Script");
        assert_eq!(text(&t), NOTE);
        press(&mut t, "Qa Wide");
        assert_eq!(text(&t), changed);
        let _ = std::fs::remove_dir_all(folder);
    }
}
