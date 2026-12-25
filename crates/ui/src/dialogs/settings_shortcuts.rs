//! Settings › Shortcuts and the Keyboard Shortcuts dialog it opens (`settings.editShortcuts`).
//!
//! The dialog is craft's `ShortcutsDialog` over a keymap of the catalog: it lists the commands by menu and area, finds
//! them by text, records, removes and resets shortcuts and asks about conflicts. Its Show list holds one entry per menu,
//! Tools, All Menus and Commands (what the open document and the selection allowed when the dialog opened); its filter
//! holds Changed, the reference's Customized. The dialog edits its own keymap; after each edit, and after a Cancel that
//! took edits back, the whole set goes through `settings.importShortcuts`, so the engine's rules apply and the settings
//! stay the one record. What the engine left out is taken out of the dialog's keymap again.
//!
//! In the window with places the group Tools has the keys of the rail and, under a heading for each tool, what one holds
//! while it works, and each screen has a group with its plain keys (`places::held_keys`). Opened while such a tool is in hand, the dialog stands at its keys.
//!
//! The tools' letters, the keys of one area and the numbered keys are listed as fixed rows. Rows: `settings.shortcuts`,
//! `shortcuts.scopeFilters`, `shortcuts.sections`, `shortcuts.search`, `settings.recordShortcut`,
//! `settings.cancelShortcutRecording`.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Arc;

use craft::keymap::keymap::Overrides;
use craft::keymap::{Binding, CommandDef, Keymap, Scopes};
use craft::menu::shortcuts::{Area, BindingEdit, DialogState, FixedRow, Options, Outcome, ShortcutsDialog, ShortcutsPage};
use craft::ui::buttons::Button;
use craft::ui::contract::{Props as _, Show as _, ShowContainer as _};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::Row;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::style::TypeRole;
use egui::Ui;
use glyphcraft_engine::shortcuts::{Chord, system};
use serde_json::{Value, json};

use super::prefs::PrefsDialog;
use super::prefs::table::Page;
use super::settings::SettingsDialog;
use crate::app::catalog::{Kind, definitions, kind};
use crate::app::notices::counted;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg, shortcuts};
use crate::places::edit::kern::caret;
use crate::places::frame::Places;
use crate::places::held_keys;
use crate::shell::commands::{Module, UiCommand};
use crate::shell::{getters, params};

/// The command that opens the dialog, or the section of the open Settings.
pub const EDIT: &str = "settings.editShortcuts";
/// The command the dialog's edits go through.
const IMPORT: &str = "settings.importShortcuts";

const COMMANDS: &[UiCommand] = &[UiCommand {
    id: EDIT,
    label: "Keyboard Shortcuts…",
    menu: &["Help"],
    shortcut: None,
    params: "{open?: bool (default true), command?: id} open or close the Keyboard Shortcuts dialog, on a command when one is named; while the Settings of the window with places are open, open shows their section Keyboard Shortcuts instead. ui.inspect reports it as settings.shortcutsOpen",
}];

pub const MODULE: Module = Module { commands: COMMANDS, run: run_command };

/// What the window keeps of the dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShortcutsState {
    pub open: bool,
    /// The command the dialog opens on.
    pub command: Option<String>,
    /// The dialog waits for the keys of a new shortcut, so every key is its own.
    pub recording: bool,
}

craft::ui::words! {
    /// The words of the Shortcuts section.
    pub struct ShortcutSettingsWords {
        edit: "glyphcraftShortcuts.edit" = "Edit Shortcuts…";
        reset: "glyphcraftShortcuts.reset" = "Reset All";
        import: "glyphcraftShortcuts.import" = "Import…";
        export: "glyphcraftShortcuts.export" = "Export…";
        none: "glyphcraftShortcuts.none" = "No custom shortcuts";
        one: "glyphcraftShortcuts.one" = "1 custom shortcut";
        own: count "glyphcraftShortcuts.own" = "{n} custom shortcut" | "{n} custom shortcuts";
        note: "glyphcraftShortcuts.note" = "Click a command's shortcut in the list, or select a command without one, and press the keys. A shortcut needs Command, Control, Option or Shift.";
        note_pc: "glyphcraftShortcuts.notePc" = "Click a command's shortcut in the list, or select a command without one, and press the keys. A shortcut needs Ctrl, Alt or Shift.";
        /// Why a key cannot be given to a command.
        fixed: "glyphcraftShortcuts.fixed" = "This key cannot be changed.";
    }
}

/// The section: how many shortcuts are customized, and the buttons.
pub fn section(ui: &mut Ui, customized: usize, sent: &mut Vec<Msg>) {
    let (words, t) = (Env::of(ui).words::<ShortcutSettingsWords>(), Tongue::of(ui));
    let count = match customized {
        0 => words.none.as_str().to_string(),
        1 => words.one.as_str().to_string(),
        n => counted(&t, &words.own, n),
    };
    Text::new(count).show(ui);
    let _ = Row::new().show(ui, |ui, _| {
        if Button::new(words.edit.clone()).show(ui).clicked() {
            sent.push(Msg::Shell(CommandRef::new(EDIT)));
        }
        if Button::new(words.reset.clone()).enabled(customized > 0).show(ui).clicked() {
            sent.push(Msg::run("settings.resetShortcut", json!({})));
        }
        if Button::new(words.import.clone()).show(ui).clicked() {
            sent.push(Msg::run(IMPORT, json!({})));
        }
        if Button::new(words.export.clone()).enabled(customized > 0).show(ui).clicked() {
            sent.push(Msg::run("settings.exportShortcuts", json!({})));
        }
    });
    let note = if cfg!(target_os = "macos") { &words.note } else { &words.note_pc };
    Text::new(note.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
}

fn run_command(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let p = &command.params;
    let open = params::flag(p, "open")?.unwrap_or(true);
    let named = params::string(p, "command")?.map(str::to_string);
    if let Some(id) = &named
        && !definitions().iter().any(|d| d.command.id == *id)
    {
        return Err(format!("there is no command `{}`", params::quoted(id)));
    }
    app.view.settings.shortcuts = ShortcutsState { open, command: named, recording: false };
    Ok(())
}

thread_local! {
    /// The commands the Commands entry lists; craft asks by a plain function.
    static ALLOWED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

/// Whether the dialog lists `def`: a command of the engine that does something, or one of the window's, and no tool or
/// numbered key.
fn listed(def: &CommandDef) -> bool {
    let id = def.command.id.as_str();
    match kind(id) {
        Kind::Tool(_) => false,
        Kind::Shell => getters::find(id).is_none(),
        Kind::Engine => glyphcraft_engine::find_command(id).is_some_and(|spec| spec.journal),
    }
}

fn in_menus(def: &CommandDef) -> bool {
    def.paths.iter().any(|path| !path.is_empty())
}

fn allowed(def: &CommandDef) -> bool {
    ALLOWED.with(|ids| ids.try_borrow().is_ok_and(|ids| ids.contains(&def.command.id)))
}

/// Whether the engine would take `binding` for `def`; the message says why not.
fn accepts(t: &Tongue, def: &CommandDef, binding: &Binding) -> Result<(), String> {
    if !listed(def) {
        return Err(t.words::<ShortcutSettingsWords>().fixed.as_str().to_string());
    }
    let chord = Chord::custom(&binding.trigger.to_string()).map_err(|why| plain_text::refusal(t, &why, None))?;
    match system(&chord) {
        Some(found) if found.blocked => Err(plain_text::refusal(t, found.reason, None)),
        _ => Ok(()),
    }
}

/// The commands as the dialog lists them, in the language of the window; the search finds the English name too. One that
/// kerns at the caret says wider or closer after its name, which its arrow does not tell.
fn named(ui: &Ui) -> Vec<CommandDef> {
    let (words, t) = (Env::of(ui).words::<caret::KernKeyWords>(), Tongue::of(ui));
    let mut defs = definitions();
    for def in &mut defs {
        let named = t.command(&def.command.id, &def.label).into_owned();
        let shown = caret::named(&words, &def.command.id, &named).unwrap_or_else(|| named.clone());
        let english = std::mem::replace(&mut def.label, shown);
        if english != named {
            def.aliases.push(english);
        }
    }
    defs
}

/// The dialog's rows for keys that stay where they are.
/// `rail`: the tools' letters are those of the rail, which has rows of its own.
fn fixed_rows(t: &Tongue, rail: bool) -> Vec<FixedRow> {
    let fixed = shortcuts::window_commands().into_iter().filter(|c| c.fixed && !(rail && c.section == shortcuts::TOOLS_SECTION));
    fixed
        .map(|c| {
            let keys = c.shortcut.unwrap_or_default();
            let row = FixedRow::new(t.name(&c.section), t.command(&c.id, &c.label), keys.clone());
            match Binding::parse(&keys) {
                Ok(binding) => row.chord(binding.trigger),
                Err(_) => row,
            }
        })
        .collect()
}

/// `tools`: the rows of the rail's tools, in the window that has it.
fn options(t: &Arc<Tongue>, tools: Option<Vec<FixedRow>>) -> Options {
    let own = Arc::clone(t);
    Options::default().with(|o| {
        o.allow_keep = false;
        o.summary = false;
        o.areas = vec![Area::new("menus", "All Menus", in_menus), Area::new("commands", "Commands", allowed)];
        o.visible = Some(listed);
        let others = fixed_rows(t, tools.is_some());
        o.fixed = tools.unwrap_or_default();
        o.fixed.extend(others);
        o.accept = Some(Box::new(move |def: &CommandDef, binding: &Binding| accepts(&own, def, binding)));
    })
}

/// The overrides as `settings.importShortcuts` takes them: one shortcut per command, the one added last.
fn as_list(overrides: &Overrides) -> Value {
    let entry = |(command, keys): (&str, &[String])| json!({"command": command, "shortcut": keys.last().map_or("", String::as_str)});
    Value::Array(overrides.iter().map(entry).collect())
}

/// The table of shortcuts as a page inside Settings. It writes nothing itself: each edit goes to the engine, and the
/// table is made again from what the settings then hold.
pub struct ShortcutsInPage {
    /// The overrides and the language ([`Tongue::generation`]) the keymap was made with, and the keymap.
    keymap: Option<((Value, Option<u64>), Keymap)>,
    state: DialogState,
    stored: Overrides,
}

impl Default for ShortcutsInPage {
    fn default() -> ShortcutsInPage {
        ShortcutsInPage { keymap: None, state: DialogState::new(), stored: Overrides::new() }
    }
}

impl ShortcutsInPage {
    /// Before a pass: what the settings hold, what can be used now, and whether a shortcut is being recorded.
    pub fn sync(&mut self, app: &mut GlyphCraftApp) {
        allow(app);
        self.stored = shortcuts::overrides(app.catalog.custom());
        app.view.settings.shortcuts.recording = self.state.is_recording();
    }

    /// Shows the command `id` selected.
    fn select(&mut self, id: &str) {
        self.state.select(&CommandRef::new(id));
    }

    /// Draws the page and gives the commands for what was done on it. `rail`: the window with places shows, whose
    /// fixed keys the dialog lists too.
    pub fn show(&mut self, ui: &mut Ui, rail: bool) -> Vec<Msg> {
        let now = (as_list(&self.stored), Tongue::of(ui).generation());
        if self.keymap.as_ref().is_none_or(|(of, _)| *of != now) {
            let platform = craft::keymap::egui::platform(ui.ctx());
            let keymap = Keymap::new(named(ui), Scopes::new(), platform).with_overrides(self.stored.clone());
            self.keymap = Some((now, keymap));
        }
        let Some((_, keymap)) = self.keymap.as_mut() else { return Vec::new() };
        let tools = rail.then(|| held_keys::rows(ui, None));
        let options = options(&Tongue::of(ui), tools);
        let shown = ShortcutsPage::new(keymap).options(&options).automation_key("glyphcraft.prefs.shortcuts").show(ui, &mut self.state);
        let mut sent: Vec<Msg> = shown.edits.iter().filter_map(|made| edit(&made.command, &made.to)).collect();
        if shown.reset_all {
            sent.push(Msg::run("settings.resetShortcut", json!({})));
        }
        sent
    }
}

/// Keeps the names of the commands that lost a shortcut to the one just set or reset, until the next change of a shortcut.
pub fn after_run(app: &mut GlyphCraftApp, id: &str, reply: &Value) {
    if !["settings.setShortcut", "settings.removeShortcut", "settings.resetShortcut", IMPORT].contains(&id) {
        return;
    }
    // A command that was not asked to take the key names the holders too, and changes nothing.
    let done = reply.get("set") == Some(&Value::Bool(true)) || reply.get("reset").and_then(Value::as_array).is_some_and(|reset| !reset.is_empty());
    let holders = reply.get("conflicts").and_then(Value::as_array).into_iter().flatten();
    let lost = holders.filter_map(|holder| holder.get("label")?.as_str()).map(str::to_string);
    app.view.settings.lost_shortcut = if done { lost.collect() } else { Vec::new() };
}

/// The command for what the table did to the shortcut of `of`.
fn edit(of: &CommandRef, to: &BindingEdit) -> Option<Msg> {
    let mut params = serde_json::Map::new();
    params.insert("command".into(), json!(of.id.as_str()));
    if !of.params.is_null() {
        params.insert("params".into(), of.params.clone());
    }
    let command = match to {
        BindingEdit::Set { to, .. } => {
            params.insert("shortcut".into(), json!(to.trigger.to_string()));
            params.insert("replace".into(), json!(true));
            "settings.setShortcut"
        }
        BindingEdit::Remove(_) | BindingEdit::Clear => "settings.removeShortcut",
        // The default may be another command's by now, and one asked for it back.
        BindingEdit::Default => {
            params.insert("replace".into(), json!(true));
            "settings.resetShortcut"
        }
        _ => return None,
    };
    Some(Msg::run(command, Value::Object(params)))
}

/// Keeps what can be used now for the list of commands that asks by a plain function.
fn allow(app: &GlyphCraftApp) {
    let ids = app.catalog.allowed();
    ALLOWED.with(|kept| {
        if let Ok(mut kept) = kept.try_borrow_mut() {
            *kept = ids;
        }
    });
}

/// The Keyboard Shortcuts dialog on the dialog host.
pub struct ShortcutsEditor {
    id: DialogId,
    /// What the settings hold, as the app copied it last.
    pub stored: Overrides,
    /// Built on the first pass, when the platform is known, and again for another language: some rows are named as it is
    /// built. With the language it was built in ([`Tongue::generation`]).
    keymap: Option<(Option<u64>, Keymap)>,
    state: DialogState,
    outbox: Vec<Msg>,
    /// The set posted last, while the settings have not answered it.
    posted: Option<Value>,
    close: bool,
    /// The window has the rail with the tools.
    rail: bool,
    /// The tool in hand, whose keys the dialog opens at.
    tool: Option<&'static str>,
    /// The dialog showed once, so the list is the person's to choose.
    shown: bool,
}

impl ShortcutsEditor {
    fn new(stored: Overrides, command: Option<&str>) -> ShortcutsEditor {
        let mut state = DialogState::new();
        if let Some(id) = command {
            state.select(&CommandRef::new(id));
        }
        ShortcutsEditor {
            id: dialog_id("glyphcraft.shortcuts"),
            stored,
            keymap: None,
            state,
            outbox: Vec::new(),
            posted: None,
            close: false,
            rail: false,
            tool: None,
            shown: false,
        }
    }

    /// Takes what the settings hold. An edit the engine changed or refused shows as the settings have it.
    fn take_stored(&mut self, stored: Overrides) {
        let answered = self.posted.take().is_some();
        if !answered && stored == self.stored {
            return;
        }
        if let Some((_, keymap)) = &mut self.keymap
            && as_list(keymap.overrides()) != as_list(&stored)
        {
            keymap.set_overrides(stored.clone());
        }
        self.stored = stored;
    }

    /// Closed by the person or by the app.
    fn is_done(&self) -> bool {
        self.close || !self.state.is_open()
    }

    /// Once a pass: hands the edits to the app and takes what the settings hold. `open`: the app wants the dialog open.
    fn follow(&mut self, app: &mut GlyphCraftApp, open: bool) {
        self.close = !open;
        app.view.settings.shortcuts.recording = self.state.is_recording();
        if !self.outbox.is_empty() {
            app.sent.append(&mut self.outbox);
        } else if !app.sent.iter().any(|msg| msg.command_id() == Some(IMPORT)) {
            // An edit still waiting for `drain` is not in the settings yet.
            self.take_stored(shortcuts::overrides(app.catalog.custom()));
        }
    }

    /// Shows the dialog in `ui` and keeps the edits for the app.
    pub fn pass(&mut self, ui: &mut Ui) {
        let platform = craft::keymap::egui::platform(ui.ctx());
        let language = Tongue::of(ui).generation();
        let held = match self.keymap.take() {
            Some(held) if held.0 == language => held,
            other => {
                let overrides = other.map_or_else(|| self.stored.clone(), |(_, keymap)| keymap.overrides().clone());
                (language, Keymap::new(named(ui), Scopes::new(), platform).with_overrides(overrides))
            }
        };
        let (_, keymap) = self.keymap.insert(held);
        // Made per pass: the host's dialogs are `Send`, and the options hold a closure that is not.
        let tools = self.rail.then(|| held_keys::rows(ui, self.tool));
        let options = options(&Tongue::of(ui), tools);
        if !std::mem::replace(&mut self.shown, true) && self.tool.is_some() {
            // The list of the fixed keys, in which the tool stands first.
            let at = ShortcutsDialog::new(keymap).options(&options).set_json_field(ui, &mut self.state, "area", &json!("fixed"));
            if let Err(e) = at {
                log::warn!("the keys of the tool do not show: {e}");
            }
        }
        let shown = ShortcutsDialog::new(keymap).options(&options).show(ui, &mut self.state);
        // A Cancel reports Changed on the pass after it, when it put edits back.
        if matches!(shown.outcome, Some(Outcome::Changed | Outcome::Ok)) {
            let list = as_list(keymap.overrides());
            if list != self.posted.clone().unwrap_or_else(|| as_list(&self.stored)) {
                self.outbox.push(Msg::run(IMPORT, json!({ "shortcuts": list, "keepParams": true })));
                self.posted = Some(list);
            }
        }
    }
}

impl StackDialog for ShortcutsEditor {
    /// The edits not handed to the app yet: the pass that closes the dialog may have made one, and so does Cancel.
    type Result = Vec<Msg>;

    fn id(&self) -> DialogId {
        self.id
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Vec<Msg>>> {
        if !self.close {
            self.pass(ui);
        }
        self.is_done().then(|| DialogResult::Ok(std::mem::take(&mut self.outbox)))
    }
}

/// Opens the dialog while the app asks for it, posts its edits, and closes it when the app closed it. With Settings open
/// it stands in the window of Settings; the one of the window with places has the shortcuts as a section, which shows instead.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    if let Some(result) = host.take::<ShortcutsEditor>() {
        if let DialogResult::Ok(mut edits) = result {
            app.sent.append(&mut edits);
        }
        app.view.settings.shortcuts = ShortcutsState::default();
        return;
    }
    let wanted = app.view.settings.shortcuts.clone();
    if let Some(dialog) = host.get_mut::<ShortcutsEditor>() {
        dialog.follow(app, wanted.open);
        return;
    }
    if app.places.is_some() && app.view.settings.open {
        // Where the window opens only now, the section waits for it.
        if wanted.open
            && let Some(prefs) = host.get_mut::<PrefsDialog>()
        {
            app.view.settings.section = Page::Keys.id().to_string();
            app.view.settings.shortcuts = ShortcutsState::default();
            prefs.local.find.clear();
            if let Some(id) = &wanted.command {
                prefs.local.shortcuts.select(id);
            }
        }
        return;
    }
    if let Some(settings) = host.get_mut::<SettingsDialog>() {
        if let Some(dialog) = &mut settings.shortcuts {
            dialog.follow(app, wanted.open);
            if dialog.is_done() {
                app.sent.append(&mut dialog.outbox);
                settings.shortcuts = None;
                app.view.settings.shortcuts = ShortcutsState::default();
            }
        } else if wanted.open {
            settings.shortcuts = Some(editor(app, &wanted));
        }
    } else if wanted.open {
        host.open(editor(app, &wanted));
    }
}

fn editor(app: &GlyphCraftApp, wanted: &ShortcutsState) -> ShortcutsEditor {
    allow(app);
    let mut editor = ShortcutsEditor::new(shortcuts::overrides(app.catalog.custom()), wanted.command.as_deref());
    editor.rail = app.places.is_some();
    // Settings asks for the commands, and so does whoever names one.
    let asked = wanted.command.is_some() || app.view.settings.open;
    editor.tool = app.places.as_ref().map(Places::held_tool).filter(|tool| !asked && held_keys::has(tool));
    editor
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::keymap::CommandDef;
    use craft::ui::testing::Fixture;

    use super::*;
    use crate::testing::TestApp;

    fn def(id: &str) -> CommandDef {
        definitions().into_iter().find(|d| d.command.id == id).unwrap_or_else(|| panic!("{id}"))
    }

    /// The page of Settings gives a command its default back, also when another command has it by now.
    #[test]
    fn a_default_is_taken_back_from_another_command() {
        let mut t = TestApp::new();
        let shortcut = |t: &mut TestApp, id: &str| {
            let list = t.ok("engine.execute", json!({"command": "settings.listShortcuts", "params": {}}));
            let all = list["shortcuts"].as_array().or_else(|| list["result"]["shortcuts"].as_array()).unwrap().clone();
            all.iter().find(|r| r["command"] == id && r["fixed"] != true).unwrap()["shortcut"].clone()
        };
        let default = shortcut(&mut t, "edit.undo");
        t.ok("engine.execute", json!({"command": "settings.setShortcut", "params": {"command": "edit.redo", "shortcut": default, "replace": true}}));
        assert_ne!(shortcut(&mut t, "edit.undo"), default);
        t.app.sent.push(edit(&CommandRef::new("edit.undo"), &BindingEdit::Default).unwrap());
        t.frames(3);
        assert_eq!(shortcut(&mut t, "edit.undo"), default);
        assert_ne!(shortcut(&mut t, "edit.redo"), default);
    }

    #[test]
    fn the_section_opens_the_dialog_and_resets() {
        let posted = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            section(ui, 2, &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        for label in ["Edit Shortcuts…", "Reset All"] {
            let button = fixture.by_label(label).expect(label);
            fixture.click(&button).settle();
        }
        assert_eq!(*posted.borrow(), vec![Msg::Shell(CommandRef::new(EDIT)), Msg::run("settings.resetShortcut", json!({}))]);
    }

    /// The dialog opens over the Settings window and lists the commands; a shortcut set meanwhile shows in it; it closes
    /// when the app closes it.
    #[test]
    fn the_dialog_opens_and_closes_with_the_window_state() {
        let mut t = TestApp::new();
        t.ok("engine.execute", json!({"command": EDIT, "params": {}}));
        t.frames(3);
        assert!(t.frames.texts().iter().any(|x| x.text == "Keyboard Shortcuts"), "the dialog shows");
        t.ok("engine.execute", json!({"command": "settings.setShortcut", "params": {"command": "view.newTab", "shortcut": "Cmd+Alt+Shift+E"}}));
        t.frames(3);
        t.ok("engine.execute", json!({"command": EDIT, "params": {"open": false}}));
        t.frames(3);
        assert!(!t.frames.texts().iter().any(|x| x.text == "Keyboard Shortcuts"));
        assert!(!t.app.view.settings.shortcuts.open);
        let custom = t.app.catalog.custom();
        assert_eq!(custom.shortcut("view.newTab", None).as_deref(), Some("Cmd+Alt+Shift+E"), "closing it from outside undoes nothing");
        assert!(t.error("engine.execute", json!({"command": EDIT, "params": {"command": "no.such"}})).contains("no.such"));
    }

    /// From the Help menu the dialog stands at the keys of the tool in hand; without one, and from Settings, at the commands.
    #[test]
    fn the_dialog_opens_at_the_keys_of_the_tool_in_hand() {
        for (tool, settings, stands) in [("rapid", false, true), ("select", false, false), ("rapid", true, false)] {
            let mut t = TestApp::new();
            t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
            t.frames(2);
            t.ok("engine.execute", json!({"command": "places.go", "params": {"place": "edit", "glyph": "n", "tool": tool}}));
            t.frames(4);
            if settings {
                t.ok("engine.execute", json!({"command": "app.settings", "params": {}}));
                t.frames(3);
            }
            t.ok("engine.execute", json!({"command": EDIT, "params": {}}));
            t.frames(4);
            let shows = |text: &str| t.frames.texts().iter().any(|run| run.text == text);
            assert_eq!(shows("Delete the last node"), stands, "{tool}, from Settings: {settings}");
            assert_eq!(shows("Tools \u{203a} Rapid Pen"), stands, "{tool}, from Settings: {settings}");
        }
    }

    /// The fixed keys have a group for each screen with keys of its own, once, and no row without a name.
    #[test]
    fn each_screen_has_a_group_with_its_keys() {
        let rows = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&rows);
        let mut fixture = Fixture::new(move |ui: &mut egui::Ui| *seen.borrow_mut() = held_keys::rows(ui, None));
        fixture.settle();
        let rows = rows.borrow();
        let mut groups: Vec<&str> = rows.iter().map(|row| row.group.as_str()).filter(|group| !group.starts_with("Tools")).collect();
        groups.dedup();
        assert_eq!(groups, ["Edit", "Glyphs", "Start", "Kerning", "Spacing", "Masters", "Features", "Proof", "Export", "Compare"]);
        assert!(rows.iter().all(|row| !row.label.is_empty() && !row.keys.is_empty()));
        assert!(rows.iter().any(|row| row.group == "Kerning" && row.keys == "G" && row.label == "All groups"));
        let does = |group: &str, keys: &str| rows.iter().find(|row| row.group == group && row.keys == keys).map(|row| row.label.as_str());
        assert_eq!((does("Kerning", "Tab"), does("Spacing", "Tab")), (Some("Next group member, second glyph"), Some("Next glyph")));
    }

    /// Ctrl Alt Left and Alt Left do the opposite of each other at the caret, and their rows say so.
    #[test]
    fn the_rows_of_the_kerning_keys_say_wider_or_closer() {
        let seen = Rc::new(RefCell::new((Vec::new(), Vec::new())));
        let out = Rc::clone(&seen);
        let mut fixture = Fixture::new(move |ui: &mut egui::Ui| *out.borrow_mut() = (named(ui), held_keys::rows(ui, None)));
        fixture.settle();
        let (defs, rows) = seen.take();
        for (id, does) in [
            ("kerning.increaseLeft", ": wider"),
            ("kerning.increaseLeftBy10", ": wider"),
            ("kerning.decreaseLeft", ": closer"),
            ("kerning.decreaseLeftBy10", ": closer"),
            ("kerning.increaseRight", ": wider"),
            ("kerning.increaseRightBy10", ": wider"),
            ("kerning.decreaseRight", ": closer"),
            ("kerning.decreaseRightBy10", ": closer"),
            ("spacing.increaseLeftSidebearing", ""),
        ] {
            let row = defs.iter().find(|def| def.command.id == id).unwrap();
            assert_eq!(row.label, format!("{}{does}", def(id).label));
        }
        let key = |label: &str| rows.iter().find(|row| row.label == label).unwrap_or_else(|| panic!("{label}")).keys.clone();
        assert!(key("Kerning: closer").ends_with('\u{2190}') && key("Kerning: wider").ends_with('\u{2192}'));
    }

    /// Cancel puts the set back as it was when the dialog opened, in the settings too: the edits went there as they were
    /// made.
    #[test]
    fn cancel_restores_the_settings() {
        let mut t = TestApp::new();
        t.ok("engine.execute", json!({"command": EDIT, "params": {}}));
        t.frames(3);
        // The dialog takes over what the settings hold, as it does for an edit of its own.
        t.ok("engine.execute", json!({"command": "settings.setShortcut", "params": {"command": "view.newTab", "shortcut": "Cmd+Alt+Shift+E"}}));
        t.frames(3);
        let shortcut = |t: &TestApp| t.app.catalog.custom().shortcut("view.newTab", None);
        assert_eq!(shortcut(&t).as_deref(), Some("Cmd+Alt+Shift+E"));
        // The search field may take the first Escape.
        for _ in 0..3 {
            if t.app.view.settings.shortcuts.open {
                t.call("ui.key", json!({"key": "Escape"}));
                t.frames(3);
            }
        }
        assert!(!t.app.view.settings.shortcuts.open);
        assert_eq!(shortcut(&t), None, "what was cancelled is not kept");
    }

    /// Tools, numbered keys and queries are not listed; a key without a modifier and the system's are refused; the set
    /// goes to the engine with one shortcut per command.
    #[test]
    fn the_dialog_follows_the_engines_rules() {
        let binding = |text: &str| Binding::parse(text).unwrap();
        assert!(listed(&def("edit.undo")) && listed(&def("view.newTab")) && !listed(&def("tool.draw")) && !listed(&def("settings.get")));
        let t = Tongue::default();
        assert!(accepts(&t, &def("edit.undo"), &binding("Cmd+Alt+Shift+U")).is_ok());
        assert!(accepts(&t, &def("edit.undo"), &binding("U")).is_err());
        assert!(accepts(&t, &def("tool.draw"), &binding("Cmd+Alt+D")).is_err());
        assert!(in_menus(&def("edit.undo")) && !fixed_rows(&t, false).is_empty());
        let mut overrides = Overrides::new();
        overrides.insert("edit.undo", vec!["Cmd+Alt+U".into(), "Cmd+Alt+I".into()]);
        overrides.insert("edit.redo", Vec::new());
        assert_eq!(as_list(&overrides), json!([{"command": "edit.redo", "shortcut": ""}, {"command": "edit.undo", "shortcut": "Cmd+Alt+I"}]));
    }
}
