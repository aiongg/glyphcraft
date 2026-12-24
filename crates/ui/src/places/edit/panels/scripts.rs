//! The panel Scripts (card B3): the scripts of the scripts folder, the text of the one that is chosen, a line that runs one
//! command, and what the scripts and that line did. A script is a macro file; its text, its run and recording are the
//! Macro Panel's (`shell::macro_editor`).

use std::collections::BTreeMap;

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusRequest};
use craft::ui::text::TextField;
use egui::{Align, FontFamily, FontId, Key, Layout, Modifiers, Rect, Role, ScrollArea, Sense, Shape, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_engine::extensions::MacroEntry;
use glyphcraft_engine::log::{LogEntry, LogKind};
use glyphcraft_engine::macros::Macro;
use serde_json::{Value, json};

use super::super::Edit;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::app::console::{CONSOLE_COMMAND, MAX_LINE_BYTES, Suggestion, complete};
use crate::app::menus_dynamic::runs_macro;
use crate::app::models::console::ConsoleModel;
use crate::app::notices::notice;
use crate::app::{GlyphCraftApp, Msg};
use crate::panels::command_console::{ConsoleWords, editor_field};
use crate::panels::font_info::code_editor::paint_numbers;
use crate::places::kit::panel::{
    Button, HeadIcon, IconButton, MenuRow, Row, RowTurn, Text, body_and_foot, empty, list, long_list, one, popover, shut,
};
use crate::places::kit::{self, Icon, bare_scroll, lay_line};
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
        unsaved: "glyphcraftScripts.unsaved" = "Not saved";
        none: "glyphcraftScripts.none" = "No scripts";
        /// What a script did, after its name.
        changed: template "glyphcraftScripts.changed" = "{script}: changed";
        same: template "glyphcraftScripts.same" = "{script}: nothing changed";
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
    /// The script whose text is in the editor, by its path in the folder; empty for a text that is no script there.
    on: String,
    /// The text as its file has it, and what else the file says.
    saved: String,
    header: Macro,
    /// Texts one left without saving them, by their scripts.
    drafts: BTreeMap<String, (String, Macro)>,
    /// The script that was made and is chosen as soon as the folder lists it.
    made: Option<String>,
    /// The name in the popover of a new script.
    name: String,
    /// What the menu says, which is asked for without the session at hand.
    recording: bool,
    unsaved: bool,
    steps: bool,
    /// What the scripts did, oldest first, and the state of the window's log it was read from.
    log: Vec<String>,
    read: Option<(u64, u64)>,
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
    Choose(String),
    Run(String),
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
        MenuRow::new(SAVE, words.save.as_str()).off(state.on.is_empty() || !state.unsaved || !state.steps),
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
                cx.say(why);
            }
        }
        SAVE_AS => cx.edit(CommandRef::new("macroPanel.save")),
        OPEN => {
            // The file takes the place of the text that is no script of the folder.
            if let Err(why) = state.choose("", cx.old_window()) {
                cx.say(why);
            }
            cx.edit(CommandRef::new("macroPanel.open"));
        }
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
    /// Puts the script at `path` into the editor; an empty path is the text that is no script. The text that was there is
    /// kept while it is not saved.
    fn choose(&mut self, path: &str, app: &mut GlyphCraftApp) -> Result<(), String> {
        if self.on == path {
            return Ok(());
        }
        let (saved, header) = if path.is_empty() { Default::default() } else { read(path, app)? };
        let (text, over) = self.drafts.remove(path).unwrap_or_else(|| (saved.clone(), header));
        let console = &mut app.view.commands.console;
        let left = (std::mem::replace(&mut console.editor, text), std::mem::replace(&mut console.editor_macro, over.clone()));
        let on = std::mem::replace(&mut self.on, path.to_string());
        if left.0 != self.saved {
            self.drafts.insert(on, left);
        }
        self.saved = saved;
        self.header = over;
        Ok(())
    }

    /// Goes along with what happened outside of the panel: a file was opened, a script went from the folder or came to it.
    fn follow(&mut self, app: &mut GlyphCraftApp) -> Result<(), String> {
        if app.view.commands.console.editor_macro != self.header {
            self.header = app.view.commands.console.editor_macro.clone();
            self.on.clear();
            self.saved.clear();
        }
        if !self.on.is_empty() && !lists(app, &self.on) {
            if app.view.commands.console.editor == self.saved {
                self.drop_text(app);
            }
            self.on.clear();
            self.saved.clear();
        }
        match self.made.take() {
            Some(path) if lists(app, &path) => {
                if self.on.is_empty() {
                    // The script was made of this text.
                    self.drop_text(app);
                }
                self.choose(&path, app)
            }
            made => {
                self.made = made;
                Ok(())
            }
        }
    }

    /// Reads the log again once something ran or it was cleared.
    fn read_log(&mut self, app: &GlyphCraftApp, words: &ScriptWords) {
        let (log, console) = (&app.session.extensions().log, &app.view.commands.console);
        let now = (log.next_seq(), console.shown_from);
        if self.read == Some(now) {
            return;
        }
        self.read = Some(now);
        self.log = log.from_seq(console.shown_from).filter_map(|entry| did(entry, console.typed.contains(&entry.seq), words)).collect();
        let over = self.log.len().saturating_sub(KEPT);
        self.log.drain(..over);
    }

    /// Empties the editor, which is then on no script.
    fn drop_text(&mut self, app: &mut GlyphCraftApp) {
        let console = &mut app.view.commands.console;
        console.editor.clear();
        console.editor_macro = Macro::default();
        self.header = Macro::default();
        self.on.clear();
        self.saved.clear();
    }

    /// Writes the text to the file of its script.
    fn save(&mut self, app: &mut GlyphCraftApp) -> Result<(), String> {
        let folder = app.session.extensions().macros_dir.clone().ok_or("There is no script folder")?;
        let file = folder.join(&self.on);
        macro_editor::save(app, file.to_str().ok_or("The name of the script folder can't be read")?)?;
        self.saved = app.view.commands.console.editor.clone();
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
        let steps = if self.on.is_empty() && line_count(&console.editor) > 0 {
            macro_editor::steps(&console.editor, &console.editor_macro)?
        } else {
            Vec::new()
        };
        let path = format!("{name}.{EXTENSION}");
        // One that is there already stays: the command says so.
        self.made = (!lists(app, &path)).then_some(path);
        cx.run("script.saveActionSet", json!({ "name": name, "steps": steps }));
        Ok(())
    }

    fn run(&mut self, path: &str, cx: &mut PlaceCx<'_>) -> Result<(), String> {
        let app = cx.old_window();
        self.choose(path, app)?;
        if path.is_empty() || app.view.commands.console.editor != self.saved {
            cx.edit(CommandRef::new("macroPanel.runAll"));
        } else {
            cx.fire(CommandRef::with_params("script.run", json!({ "macro": path })));
        }
        Ok(())
    }
}

/// What an entry of the window's log says here: that a script ran, a line a script wrote, or a command that was `typed` in
/// this panel, with its answer. `None` for the commands of the window.
fn did(entry: &LogEntry, typed: bool, words: &ScriptWords) -> Option<String> {
    let LogKind::Command { command, result, error, .. } = &entry.kind else { return Some(entry.to_line()) };
    if !runs_macro(command) {
        return typed.then(|| entry.to_line());
    }
    if let Some(error) = error {
        return Some(error.replace(['\n', '\r'], " "));
    }
    let reply = result.as_ref()?;
    notice(command, reply).or_else(|| {
        let title = reply.get("title").and_then(Value::as_str)?;
        let said = if reply.get("changed").and_then(Value::as_bool) == Some(false) { &words.same } else { &words.changed };
        Some(said.fill(&[("script", title)]))
    })
}

/// Whether the folder has the script at `path`.
fn lists(app: &GlyphCraftApp, path: &str) -> bool {
    app.session.extensions().macros.iter().any(|entry| entry.path == path)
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
        cx.say(why);
    }
    let app = cx.old_window();
    state.read_log(app, &words);
    let model: &ConsoleModel = &app.models.console;
    let text = &app.view.commands.console.editor;
    state.recording = model.recording;
    state.unsaved = *text != state.saved;
    state.steps = !text.trim().is_empty();

    let mut sent = Vec::new();
    let mut lines = None;
    let entries = &app.session.extensions().macros;
    let mut name = std::mem::take(&mut state.name);
    let mut line = std::mem::take(&mut state.line);
    let body = |ui: &mut Ui| {
        let act = inset(ui, part::SIDE, |ui| scripts(ui, &words, state, entries));
        lines = code(ui, &console, model, &state.on, &mut sent);
        inset(ui, part::SIDE, |ui| {
            ui.add_space(part::M);
            line.show(ui, &console, model, &mut sent);
            ui.add_space(part::M);
        });
        log(ui, &state.log);
        act
    };
    let (act, pressed) = body_and_foot(ui, "edit.scripts", body, |ui| below(ui, &words, state, &mut name));
    state.name = name;
    state.line = line;
    state.lines = lines;
    app.sent.extend(sent);

    let done = match act.or(pressed) {
        Some(Act::Choose(path)) => state.choose(&path, app),
        Some(Act::Run(path)) => state.run(&path, cx),
        Some(Act::New) => state.make(cx),
        Some(Act::Delete) => {
            let path = state.on.clone();
            state.drop_text(app);
            if !path.is_empty() {
                cx.run("pluginManager.remove", json!({ "id": path }));
            }
            Ok(())
        }
        None => return,
    };
    if let Err(why) = done {
        cx.say(why);
    }
    // The text that shows comes with the next pass.
    ui.ctx().request_repaint();
}

/// The scripts of the folder, under the text that is none of them.
fn scripts(ui: &mut Ui, words: &ScriptWords, state: &State, entries: &[MacroEntry]) -> Option<Act> {
    let loose = if state.on.is_empty() { state.steps } else { state.drafts.contains_key("") };
    let count = entries.len() + usize::from(loose);
    if count == 0 {
        empty(ui, words.none.as_str());
        return None;
    }
    let mut act = None;
    long_list(ui, "scripts", part::row() * LISTED as f32, count, |ui, nth| {
        let entry = nth.checked_sub(usize::from(loose)).and_then(|at| entries.get(at));
        let path = entry.map_or("", |entry| entry.path.as_str());
        let title = match entry {
            Some(entry) => entry.title.as_str(),
            None if state.on.is_empty() && !state.header.title.is_empty() => state.header.title.as_str(),
            None => words.untitled.as_str(),
        };
        let on = state.on == path;
        let mut row = Row::new(path, title).icon(Icon::Script).on(on).icons(vec![HeadIcon::new(RUN, Icon::Play, words.run.as_str())]);
        if let Some((folder, _)) = path.rsplit_once('/') {
            row = row.quiet(folder);
        }
        if let Some(why) = entry.and_then(|entry| entry.error.as_deref()) {
            row = row.off(true).sign(Icon::Fault, Look::of(ui).bad, why);
        } else if (on && state.unsaved) || (!on && state.drafts.contains_key(path)) {
            row = row.sign(Icon::Changed, Look::of(ui).unsaved, words.unsaved.as_str());
        }
        let (response, turn) = row.show(ui);
        if let Some(about) = entry.map(|entry| entry.description.trim()).filter(|about| !about.is_empty()) {
            let _ = response.on_hover_text(about);
        }
        match turn {
            Some(RowTurn::Icon(_)) => act = Some(Act::Run(path.to_string())),
            Some(RowTurn::Press(_) | RowTurn::Open) => act = Some(Act::Choose(path.to_string())),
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

/// The text of the script `on` with the numbers of its lines. Gives the lines its last selection touches.
fn code(ui: &mut Ui, words: &ConsoleWords, model: &ConsoleModel, on: &str, sent: &mut Vec<Msg>) -> Option<(usize, usize)> {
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
                lay_line(ui, rect.left_center(), &line, face.clone(), look.quiet, rect.width());
            }
        });
    });
}

/// The bottom row: a new script, running and deleting the one that is chosen.
fn below(ui: &mut Ui, words: &ScriptWords, state: &State, name: &mut String) -> Option<Act> {
    let line = ui.available_rect_before_wrap();
    let side = part::slot();
    let square = |x: f32| Rect::from_min_size(pos2(x, line.center().y - side / 2.0), vec2(side, side));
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
        act = Some(Act::Run(state.on.clone()));
    }
    let nothing = state.on.is_empty() && !state.steps;
    if IconButton::new(Icon::Trash, words.delete.as_str()).off(nothing).show(ui, square(line.right() - part::S - side)).clicked() {
        act = Some(Act::Delete);
    }
    act
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use crate::places::testing::{element, enter, found, go, press, started};
    use crate::testing::TestApp;

    const WIDE: &str = r#"spacing.setWidth {"glyphs":["n"],"value":710}"#;

    /// The panel over a scripts folder of its own with the scripts `Qa Wide` and `Qa Empty`.
    fn panel(name: &str) -> (TestApp, PathBuf) {
        let folder = std::env::temp_dir().join(format!("glyphcraft-ui-scripts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut t = started();
        go(&mut t, json!({"place": "edit", "glyph": "n"}));
        t.app.session.extensions_mut().macros_dir = Some(folder.clone());
        let step = json!({"command": "spacing.setWidth", "params": {"glyphs": ["n"], "value": 710}});
        t.ok("engine.execute", json!({"command": "script.saveActionSet", "params": {"name": "Qa Wide", "steps": [step]}}));
        t.ok("engine.execute", json!({"command": "script.saveActionSet", "params": {"name": "Qa Empty", "steps": []}}));
        t.ok("engine.execute", json!({"command": "window.macroPanel", "params": {}}));
        t.frames(6);
        (t, folder)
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
        assert!(found(&mut t, "line 1").is_some());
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
}
