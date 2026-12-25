//! The command catalog, the menu bar and the enabled state of every command.
//!
//! Engine commands come from `glyphcraft_engine::command_specs()`: label, menu path, default shortcut and `enabled`.
//! Shell commands come from `shell::commands::MODULES`, tools from `glyphcraft_tools::TOOLS`, the shortcuts that run a
//! command with a number from `shell::numbered_keys`, the user's shortcuts of macros and filter modules from
//! `app::shortcuts::module_keys`. All of them reach the framework as one `AppCatalog`, so keys,
//! menu rows and the tool rail fire them the same way.
//!
//! The order of the menus' rows, the lines between their groups and their submenus are the engine's table
//! `glyphcraft_engine::menu_layout`, which the engine's query `menus.bar` follows too.
//!
//! A menu row is greyed out when its engine command's `enabled` refuses or the selection gives it nothing to act on,
//! and an on/off switch's row shows a check mark while the switch is on (`menu_states`).

use std::collections::HashSet;
use std::sync::Arc;

use craft::keymap::keymap::Overrides;
use craft::menu::{Alternate, ItemKind, MenuBar, Row};
use craft::ui::canvas::ViewCommands;
use craft::ui::contract::{Revision, Tracked};
use craft::ui::runtime::commands::{
    AppCatalog, Binding, CommandDef, CommandInput, CommandKind, CommandRef, CommandSet as _, CommandState, CommandStates, ModalRule, Scope,
};
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::CommandSpec;
use glyphcraft_engine::menu_layout::{Placed, arrange};
use glyphcraft_engine::shortcuts::{Custom, Platform, built_in};
use serde_json::Value;

use super::names;
use super::shortcuts::ModuleKey;
use super::tongue::Tongue;
use crate::places::edit::shows::{IDLE_ROWS, ShowWords, menu_name};
use crate::places::make;
use crate::shell::commands::{self as shell_commands, UiCommand};
use crate::shell::every_master;

/// The menus of the menu bar, in order. A row whose path starts elsewhere is not shown.
pub use glyphcraft_engine::menu_tables::MENU_ORDER;

/// The prefix of a tool's command id: `tool.select` makes the Select tool current.
pub const TOOL_PREFIX: &str = "tool.";

/// The Select tool's command, which also makes current the pointer tool its `tool` parameter names. It is a tool
/// definition in the catalog and a shell command for the command lists; a `tool` that names no tool reaches the shell
/// command, which refuses it.
pub const SELECT_TOOL: &str = "tool.select";

/// Whether the shortcut of the command `id` works while Font View shows (`font_view`) with the tool `tool` current: its
/// engine command's `when` (`CommandSpec::when`) names where. `fontView` works only in Font View; `editView` and
/// `tool:<id>` (that tool current) only in the edit view; `textMode` only while its Text tool is current. A command with no `when`, or one that names a
/// panel or a dialog, works everywhere: the panel or dialog that has the keyboard keeps its own keys.
pub fn shortcut_works(id: &str, font_view: bool, tool: &str) -> bool {
    let when = glyphcraft_engine::cmd::command_specs().iter().find(|spec| spec.id == id).and_then(|spec| spec.when);
    in_view(when, font_view)
        && match when {
            Some("textMode") => tool == crate::canvas::text::TEXT_TOOL,
            Some(when) => when.strip_prefix("tool:").is_none_or(|own| own == tool),
            None => true,
        }
}

/// Whether a key with this `when` can work with Font View shown (`font_view`) or the edit view, in some tool.
fn in_view(when: Option<&str>, font_view: bool) -> bool {
    match when {
        Some("fontView") => font_view,
        Some("editView" | "textMode") => !font_view,
        Some(when) => !(font_view && when.starts_with("tool:")),
        None => true,
    }
}

/// craft's own Select All, which holds Cmd+A for the text field or list that has the keyboard, and the app's. The menu
/// row carries craft's, or its key would show as taken by another command.
const CRAFT_SELECT_ALL: &str = "edit.select_all";
const SELECT_ALL: &str = "edit.selectAll";

/// `command` as the app names it.
pub fn own_command(mut command: CommandRef) -> CommandRef {
    if command.id == CRAFT_SELECT_ALL {
        command.id = SELECT_ALL.into();
    }
    command
}

/// What a fired command is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Engine,
    Shell,
    Tool(&'static str),
}

/// The revision of the menu bar and the language (`Tongue::generation`).
type MenuKey = (Revision, Option<u64>);

/// The catalog the framework reads every frame, and the menu bar.
pub struct Catalog {
    /// `None` when the definitions were refused (two with one id); the message is in `error`.
    app: Option<AppCatalog>,
    /// The catalog with each command's enabled state, rebuilt when the engine moves.
    input: CommandInput,
    /// The user's own shortcuts, as the settings had them last, and as the keymap takes them.
    custom: Custom,
    overrides: Arc<Overrides>,
    /// The shortcuts of macros and filter modules among them, each a definition of the catalog.
    module_keys: Vec<ModuleKey>,
    /// The settings revision they were read at.
    shortcuts_at: Option<u64>,
    /// The menu bar with each row's enabled state. Its revision moves only when a rebuild changes it.
    pub menu: Tracked<MenuBar>,
    /// [`Self::menu`] as the window draws it, in another language than English, and what it was made for.
    drawn: Option<(MenuKey, Tracked<MenuBar>)>,
    /// Why the catalog could not be built.
    pub error: Option<String>,
    generation: u64,
    /// Font View shows, whose commands come before those of the edit view that have the same key.
    font_view: bool,
    /// Each engine command's enabled state, in `command_specs()` order, as last asked.
    enabled: Vec<bool>,
    /// The rows that come from the extensions (`menus_dynamic`), after the catalog's own, and what they were made for.
    dynamic: Vec<Row>,
    dynamic_key: Option<u64>,
    /// The rows of Window › Panels (`shell::window::refresh_menu`), and what they were made for.
    panels: Vec<Row>,
    panels_key: Option<u64>,
    /// The Window menu's document rows (`document_menu`), after the dynamic rows, and what they were made for.
    documents: Vec<Row>,
    documents_key: Option<u64>,
    /// The rows of File › Open Recent (`document_menu`), after File › Open…, and what they were made for.
    recent: Vec<Row>,
    recent_key: Option<u64>,
    /// The submenus that pick a command's parameter from a list (`menu_lists`), and what they were made for.
    lists: Vec<Row>,
    lists_key: Option<u64>,
    /// Each switch row's state (`menu_states::SWITCHES`), as last read.
    checks: Vec<(&'static str, bool)>,
    /// The rows greyed out beyond `enabled`, with why, and what they were worked out for.
    greyed: Vec<(&'static str, String)>,
    greyed_key: Option<u64>,
    /// The window with places shows, not the one with panels.
    places: bool,
    /// The name of the master in use, where a command can be kept to it.
    master: Option<String>,
    /// The name of the row Make for what is selected.
    make: Option<String>,
    /// The commands that open a dialog when fired without parameters (`dialogs::for_command`), asked once.
    dialogs: Vec<&'static str>,
}

impl Catalog {
    /// The catalog of every engine command, shell command and tool, with every command enabled.
    pub fn build() -> Catalog {
        let generation = 1;
        let (app, error) = match app_catalog(&[], false, generation) {
            Ok(app) => (Some(app), None),
            Err(e) => (None, Some(e)),
        };
        let input = app.clone().map_or_else(CommandInput::new, |app| CommandInput::new().catalog(app));
        let dialogs = crate::dialogs::commands_with_dialogs();
        Catalog {
            app,
            input,
            custom: Custom::default(),
            overrides: Arc::default(),
            module_keys: Vec::new(),
            shortcuts_at: None,
            menu: Tracked::new(menu(|_| true, &MenuStates { dialogs: &dialogs, ..MenuStates::default() }, &[], &[], &[], &[])),
            drawn: None,
            error,
            generation,
            font_view: false,
            enabled: Vec::new(),
            dynamic: Vec::new(),
            dynamic_key: None,
            panels: Vec::new(),
            panels_key: None,
            documents: Vec::new(),
            documents_key: None,
            recent: Vec::new(),
            recent_key: None,
            lists: Vec::new(),
            lists_key: None,
            checks: Vec::new(),
            greyed: Vec::new(),
            greyed_key: None,
            places: false,
            make: None,
            master: None,
            dialogs,
        }
    }

    /// The commands of this frame: the catalog and each command's state.
    pub fn input(&self) -> CommandInput {
        self.input.clone()
    }

    /// Has the menus ready in the language of `t` before they are drawn ([`Self::drawn_menu`]).
    pub fn speak(&mut self, t: &Tongue) {
        let key = (self.menu.revision(), t.generation());
        if self.drawn.as_ref().is_some_and(|(of, _)| *of == key) {
            return;
        }
        if t.is_english() {
            self.drawn = Some((key, Tracked::new(super::menu_drawn::in_english(&self.menu, t))));
            return;
        }
        // The Script menu has the folders of the macros.
        let scripts = self.dynamic.iter().filter(|row| row.path.first().is_some_and(|menu| menu == "Script"));
        let folders: HashSet<&str> = scripts.flat_map(|row| row.path.iter().skip(1)).map(String::as_str).collect();
        let bar = super::menu_drawn::in_language(&self.menu, t, &folders, self.master.as_deref());
        self.drawn = Some((key, Tracked::new(bar)));
    }

    /// The menu bar as the window and the Mac draw it. [`Self::menu`] has the English names, and the
    /// reasons as the engine gives them.
    pub fn drawn_menu(&self) -> &Tracked<MenuBar> {
        self.drawn.as_ref().map_or(&self.menu, |(_, bar)| bar)
    }

    /// Asks every engine command's `enabled` rule again; called when the engine moved.
    pub fn refresh(&mut self, session: &Session) {
        let specs = glyphcraft_engine::cmd::command_specs();
        let enabled: Vec<bool> = specs.iter().map(|spec| (spec.enabled)(session).is_ok()).collect();
        let input = self.app.clone().map_or_else(CommandInput::new, |app| CommandInput::new().catalog(app));
        let mut states = CommandStates::new();
        for (spec, on) in specs.iter().zip(&enabled) {
            states.set(CommandRef::new(spec.id), CommandState::new().enabled(*on));
        }
        self.input = input.overrides(Arc::clone(&self.overrides)).states(&Tracked::new(states));
        self.enabled = enabled;
        self.rebuild_menu();
    }

    /// The commands the open document and the selection allow now.
    pub fn allowed(&self) -> std::collections::BTreeSet<String> {
        let specs = glyphcraft_engine::cmd::command_specs().iter().enumerate();
        let engine = specs.filter(|(at, spec)| self.enabled.get(*at).copied().unwrap_or(true) && !self.greyed.iter().any(|(id, _)| *id == spec.id));
        let shell = shell_commands::MODULES
            .iter()
            .flat_map(|m| m.commands.iter())
            .filter(|c| !self.greyed.iter().any(|(id, _)| *id == c.id))
            .map(|c| c.id.to_string());
        engine.map(|(_, spec)| spec.id.to_string()).chain(shell).collect()
    }

    /// Why the selection greys out the command `id`, if it does.
    pub fn why_greyed(&self, id: &str) -> Option<&str> {
        self.greyed.iter().find(|(greyed, _)| *greyed == id).map(|(_, why)| why.as_str())
    }

    /// What the row of the alternate `id` reads while Alt is held, in the window that shows.
    pub fn alternate_label(&self, id: &str) -> Option<String> {
        let label = super::menu_alternates::alternate_label(id)?;
        Some(if self.in_places() { names::label(id, label).into_owned() } else { label.to_string() })
    }

    /// The user's own shortcuts.
    pub fn custom(&self) -> &Custom {
        &self.custom
    }

    /// The settings revision the shortcuts were read at.
    pub fn shortcuts_at(&self) -> Option<u64> {
        self.shortcuts_at
    }

    /// Has the shortcuts read again: the settings were replaced and may carry the revision of the ones before.
    pub fn reread_shortcuts(&mut self) {
        self.shortcuts_at = None;
    }

    /// Takes the user's own shortcuts, read at the settings revision `at`; the keymap changes only when they did.
    pub fn set_custom(&mut self, at: u64, custom: Custom) {
        self.shortcuts_at = Some(at);
        if self.custom == custom {
            return;
        }
        self.overrides = Arc::new(super::shortcuts::overrides(&custom));
        self.input = self.input.clone().overrides(Arc::clone(&self.overrides));
        let module_keys = super::shortcuts::module_keys(&custom);
        self.custom = custom;
        self.rebuild_menu();
        if self.module_keys == module_keys {
            return;
        }
        self.module_keys = module_keys;
        self.remake();
    }

    /// Says whether Font View shows. A key that a command of Font View and one of the edit view have belongs to the one
    /// that works there, in the menus too.
    pub fn set_font_view(&mut self, shows: bool) {
        if self.font_view != shows {
            self.font_view = shows;
            self.remake();
            self.rebuild_menu();
        }
    }

    /// Makes the definitions again.
    fn remake(&mut self) {
        self.generation += 1;
        match app_catalog(&self.module_keys, self.font_view, self.generation) {
            Ok(app) => {
                self.input = self.input.clone().catalog(app.clone());
                self.app = Some(app);
            }
            Err(e) => {
                log::warn!("{e}");
                self.error = Some(e);
            }
        }
    }

    /// The user's shortcuts of macros and filter modules.
    pub fn module_keys(&self) -> &[ModuleKey] {
        &self.module_keys
    }

    /// The shortcut of the command `id` now, its own or the user's; `default` is the built-in one.
    pub fn shortcut(&self, id: &str, default: Option<&str>) -> Option<String> {
        self.custom.shortcut(id, default)
    }

    /// Puts the extensions' rows at the end of their menus. `key` names what they show; the rows are made and the
    /// menu bar rebuilt only when it changed.
    pub fn set_dynamic(&mut self, key: u64, rows: impl FnOnce() -> Vec<Row>) {
        if self.dynamic_key == Some(key) {
            return;
        }
        self.dynamic_key = Some(key);
        self.dynamic = rows();
        self.rebuild_menu();
    }

    /// Sets the rows of Window › Panels; rebuilt only when `key` changed.
    pub fn set_panel_rows(&mut self, key: u64, rows: impl FnOnce() -> Vec<Row>) {
        if self.panels_key == Some(key) {
            return;
        }
        self.panels_key = Some(key);
        self.panels = rows();
        self.rebuild_menu();
    }

    /// Puts the open documents' rows at the end of the Window menu; rebuilt only when `key` changed.
    pub fn set_document_rows(&mut self, key: u64, rows: impl FnOnce() -> Vec<Row>) {
        if self.documents_key == Some(key) {
            return;
        }
        self.documents_key = Some(key);
        self.documents = rows();
        self.rebuild_menu();
    }

    /// Sets the rows of File › Open Recent; rebuilt only when `key` changed.
    pub fn set_recent_rows(&mut self, key: u64, rows: impl FnOnce() -> Vec<Row>) {
        if self.recent_key == Some(key) {
            return;
        }
        self.recent_key = Some(key);
        self.recent = rows();
        self.rebuild_menu();
    }

    /// Whether the list submenus were last made for `key`.
    pub fn lists_made_for(&self, key: u64) -> bool {
        self.lists_key == Some(key)
    }

    /// Sets the list submenus, made for `key`.
    pub fn set_list_rows(&mut self, key: u64, rows: Vec<Row>) {
        self.lists_key = Some(key);
        self.lists = rows;
        self.rebuild_menu();
    }

    /// Sets the switch rows' check marks; the menu bar is rebuilt only when one changed.
    pub fn set_checks(&mut self, checks: Vec<(&'static str, bool)>) {
        if self.checks == checks {
            return;
        }
        self.checks = checks;
        self.rebuild_menu();
    }

    /// Says which window shows, for the rows only one of them has; the menu bar is rebuilt only when it changed.
    pub fn set_places(&mut self, on: bool) {
        if self.places != on {
            self.places = on;
            self.rebuild_menu();
        }
    }

    /// Says which master is in use, by name, for the submenu of the commands kept to it; `None`: they can't be. The menu bar
    /// is rebuilt only when it changed.
    pub fn set_master(&mut self, master: Option<String>) {
        if self.master != master {
            self.master = master;
            self.rebuild_menu();
        }
    }

    /// Names the row Make after what is selected; `None` where that makes no part.
    pub fn set_make(&mut self, make: Option<String>) {
        if self.make != make {
            self.make = make;
            self.rebuild_menu();
        }
    }

    /// The name of the master in use, where a command can be kept to it.
    pub fn master(&self) -> Option<&str> {
        self.master.as_deref()
    }

    /// Whether the window with places shows, which calls things by its own names ([`names`]).
    pub fn in_places(&self) -> bool {
        self.places
    }

    /// Whether the command `id` opens a dialog when fired without parameters.
    pub fn has_dialog(&self, id: &str) -> bool {
        self.dialogs.contains(&id)
    }

    /// Whether the rows the selection greys out were last worked out for `key`.
    pub fn greyed_for(&self, key: u64) -> bool {
        self.greyed_key == Some(key)
    }

    /// Sets the engine rows the selection greys out, with why, worked out for `key`; the menu bar is rebuilt only when
    /// they changed.
    pub fn set_greyed(&mut self, key: u64, greyed: Vec<(&'static str, String)>) {
        self.greyed_key = Some(key);
        if self.greyed == greyed {
            return;
        }
        self.greyed = greyed;
        self.rebuild_menu();
    }

    fn rebuild_menu(&mut self) {
        let enabled = &self.enabled;
        let extra: Vec<Row> = self.dynamic.iter().chain(&self.documents).cloned().map(own_name).collect();
        let recent: Vec<Row> = self.recent.iter().cloned().map(own_name).collect();
        let states = MenuStates {
            checks: &self.checks,
            greyed: &self.greyed,
            dialogs: &self.dialogs,
            places: self.places,
            font_view: self.font_view,
            own_select_all: self.custom.iter().any(|(id, _)| id == SELECT_ALL),
            master: self.master.as_deref(),
            make: self.make.as_deref(),
        };
        let rebuilt = menu(|at| enabled.get(at).copied().unwrap_or(true), &states, &self.lists, &recent, &self.panels, &extra);
        if *self.menu != rebuilt {
            *self.menu = rebuilt;
        }
    }

    /// The catalog's generation: it changes only when the definitions do.
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// `row`; where its label is the name of a macro, a font or a file, it is the same in every language, which the English name
/// beside it says (`menu_drawn::in_language`).
pub fn own_name(mut row: Row) -> Row {
    let id = row.command.id.as_str();
    // A row that stands for an empty list has no parameters; `clear` empties the recent files.
    let ours = row.command.params.is_null()
        || row.command.params.get("clear").is_some()
        || [super::menus_dynamic::SHOW_REPORTER, crate::shell::font_view::SET_STRIKE].contains(&id);
    if !ours {
        row.english = Some(row.label.clone());
    }
    row
}

/// What the command `id` is.
pub fn kind(id: &str) -> Kind {
    if let Some(tool) = id.strip_prefix(TOOL_PREFIX).and_then(|name| glyphcraft_tools::tool::TOOLS.iter().find(|t| t.id == name)) {
        return Kind::Tool(tool.id);
    }
    if shell_commands::find(id).is_some() || shell_commands::own(id).is_some() { Kind::Shell } else { Kind::Engine }
}

/// The tool the tool command `command` makes current: its own tool `own`, or for [`SELECT_TOOL`] the pointer tool its
/// `tool` parameter names. Err says why `tool` names none.
pub fn chosen_tool(own: &'static str, command: &CommandRef) -> Result<&'static str, String> {
    if command.id != SELECT_TOOL {
        return Ok(own);
    }
    match command.params.get("tool") {
        None | Some(Value::Null) => Ok(own),
        Some(Value::String(id)) => glyphcraft_tools::tool::TOOLS.iter().find(|t| t.id == id.as_str()).map(|t| t.id).ok_or_else(|| {
            let known: Vec<&str> = glyphcraft_tools::tool::TOOLS.iter().map(|t| t.id).collect();
            format!("no tool `{id}`; the tools are {}", known.join(", "))
        }),
        Some(_) => Err("`tool` must be a tool id (tool.list names them)".into()),
    }
}

/// The catalog of `module_keys` and [`definitions`]. Of two definitions with one combination the keymap runs and shows the
/// first: the user's own shortcut comes before a built-in one, and the commands whose keys can't work in the view that
/// shows (`font_view`) come last. craft's canvas has zoom keys of its own, which it would take
/// while it has the keyboard; they are dropped, so that they run the View menu's commands and the master keys.
/// The keys of [`foreign`] commands are dropped too.
fn app_catalog(module_keys: &[ModuleKey], font_view: bool, generation: u64) -> Result<AppCatalog, String> {
    let specs = glyphcraft_engine::cmd::command_specs().iter();
    let idle: std::collections::BTreeSet<&str> = specs.filter(|spec| !in_view(spec.when, font_view)).map(|spec| spec.id).collect();
    let (elsewhere, here): (Vec<CommandDef>, Vec<CommandDef>) = definitions().into_iter().partition(|def| idle.contains(&*def.command.id));
    let defs = module_keys.iter().filter_map(ModuleKey::definition).chain(here).chain(elsewhere).collect();
    let catalog = AppCatalog::new(defs, generation).map_err(|e| format!("command catalog: {e:?}"))?;
    let taken = [ViewCommands::ZoomIn, ViewCommands::ZoomOut, ViewCommands::FitOnScreen, ViewCommands::ActualPixels];
    let taken = taken.into_iter().map(|command| command.id().to_string());
    Ok(taken.chain(foreign()).fold(catalog, |catalog, id| catalog.replace_defaults(id, Vec::new())))
}

/// The command sets of craft whose keys its own parts answer in our windows: the text fields and lists, the windows and
/// the bar that finds text.
const CRAFT_ANSWERS: [&str; 3] = ["edit.", "window.", "find."];

/// The commands craft defines for the whole of an app (the opacity and the blend mode of a painting tool among them)
/// that GlyphCraft has none of. Their keys are signs one types: `&` is Shift and 7.
fn foreign() -> Vec<String> {
    let sets = craft::ui::runtime::commands::sets();
    let defs = sets.into_iter().filter_map(|set| (set.defs)().ok()).flatten();
    let app_wide = defs.filter(|def| def.scope == Scope::app() && !def.defaults.is_empty()).map(|def| def.command.id.to_string());
    app_wide.filter(|id| !known(id) && !CRAFT_ANSWERS.iter().any(|set| id.starts_with(set))).collect()
}

/// Whether the app has a command `id`.
pub fn known(id: &str) -> bool {
    glyphcraft_engine::find_command(id).is_some() || kind(id) != Kind::Engine
}

/// The definitions the keymap knows: commands, numbered keys and tools.
pub(crate) fn definitions() -> Vec<CommandDef> {
    let mut defs = Vec::new();
    for spec in glyphcraft_engine::cmd::command_specs() {
        defs.push(engine_def(spec));
    }
    for module in shell_commands::MODULES {
        // A shell command with a tool's id (`tool.select`) is that tool's definition, made below.
        for command in module.commands.iter().filter(|c| !matches!(kind(c.id), Kind::Tool(_))) {
            defs.push(shell_def(command));
        }
    }
    // One definition per numbered shortcut (Cmd+1 for the first master), its parameters folded into the id.
    for key in crate::shell::numbered_keys::all() {
        if let Ok(binding) = Binding::parse(&key.shortcut) {
            defs.push(craft_ext::ui::runtime::commands::param_def(CommandDef::new(key.command, key.label, Scope::app()).with_default(binding)));
        }
    }
    for tool in glyphcraft_tools::tool::TOOLS {
        let group = (!tool.group.is_empty()).then(|| tool.group.to_string());
        defs.push(
            CommandDef::new(CommandRef::new(format!("{TOOL_PREFIX}{}", tool.id)), tool.label, Scope::app())
                .with_kind(CommandKind::Tool { group })
                .with_icon(crate::icons::for_tool(tool.id)),
        );
    }
    // Close is for the dialog's own window (`dialogs::windows::closes_window`).
    let from_dialogs = |def: &CommandDef| def.command.id.as_str() == crate::dialogs::windows::CLOSE || is_for_the_file(&def.command.id);
    defs.into_iter().map(|def| if from_dialogs(&def) { def.with_modal(ModalRule::InDialogs) } else { def }).collect()
}

/// Whether the command `id` is about the whole file or the app, so that its key works in a window beside the font too, such as
/// Font Info. While a dialog waits for an answer it does nothing (`GlyphCraftApp::take_fired`).
pub(super) fn is_for_the_file(id: &str) -> bool {
    matches!(id, "file.new" | "file.open" | "file.save" | "file.saveAs" | "app.quit")
}

fn engine_def(spec: &CommandSpec) -> CommandDef {
    let mut def = CommandDef::new(CommandRef::new(spec.id), spec.label, Scope::app());
    if !spec.menu.is_empty() {
        def = def.with_path(spec.menu.iter().map(|s| s.to_string()).collect());
    }
    // A shortcut the keymap cannot read stays unbound; the command still runs from its menu row.
    // A key of one area is taken there, not by the keymap.
    let shortcut = spec.shortcut.filter(|_| !shell_commands::is_scoped(spec.id));
    let shortcut = shortcut.map(|text| built_in(spec.id, text, Platform::here()));
    if let Some(binding) = shortcut.and_then(|text| Binding::parse(text).ok()) {
        def = def.with_default(binding);
    }
    def
}

fn shell_def(command: &UiCommand) -> CommandDef {
    let mut def = CommandDef::new(CommandRef::new(command.id), command.label, Scope::app());
    if !command.menu.is_empty() {
        def = def.with_path(command.menu.iter().map(|s| s.to_string()).collect());
    }
    // The plus stands on the key of the equals sign, which zooms without Shift too.
    let second = (command.id == "view.zoomIn").then_some("Cmd+=");
    for binding in command.shortcut.into_iter().chain(second).filter_map(|text| Binding::parse(text).ok()) {
        def = def.with_default(binding);
    }
    def
}

/// What the live state says about the catalog's own rows.
#[derive(Default)]
struct MenuStates<'a> {
    checks: &'a [(&'static str, bool)],
    greyed: &'a [(&'static str, String)],
    /// The commands with a dialog, whose rows end in an ellipsis (`menu_labels`).
    dialogs: &'a [&'static str],
    /// The window with places shows, not the one with panels.
    places: bool,
    /// Glyphs shows, not a drawing.
    font_view: bool,
    /// The user gave Select All a shortcut of their own, which is the app's command's.
    own_select_all: bool,
    /// The name of the master in use, where a command can be kept to it (`shell::every_master`).
    master: Option<&'a str>,
    /// The name of the row Make for what is selected.
    make: Option<&'a str>,
}

/// The menus that end in the submenu of the commands for the master in use alone.
const WITH_ONLY: [&str; 3] = [EDIT, "Glyph", "Path"];
const EDIT: &str = "Edit";
/// Those of Edit, while a drawing shows: in Glyphs they are about whole glyphs.
const EDIT_ONLY: [&str; 2] = ["edit.cut", "edit.paste"];

impl MenuStates<'_> {
    /// `row` with its check mark when it is a switch's.
    fn checked(&self, mut row: Row, id: &str) -> Row {
        if let Some((_, on)) = self.checks.iter().find(|(c, _)| *c == id) {
            row.kind = ItemKind::Check(*on);
        }
        row
    }

    /// The name of the row of `id` in the window that shows, whose label is `label`.
    fn named(&self, id: &str, label: &str) -> String {
        if let (make::MAKE, Some(name)) = (id, self.make) {
            return name.to_string();
        }
        if self.places { names::label(id, label).into_owned() } else { label.to_string() }
    }

    /// Whether the window that shows has a row for `id`.
    fn has_row(&self, id: &str) -> bool {
        use crate::places::commands::{PANELS_ROW, ROWS};
        if self.places {
            id != PANELS_ROW && !every_master::left_out(id) && !crate::places::edit::frame::REPLACED_ROWS.contains(&id) && !IDLE_ROWS.contains(&id)
        } else {
            !ROWS.contains(&id)
        }
    }

    /// The command the row of `id` runs while Alt is held.
    fn alternate(&self, id: &str) -> Option<Alternate> {
        super::menu_alternates::menu_alternate(id).filter(|alt| !(self.places && every_master::left_out(&alt.command.id)))
    }

    /// The rows of the submenu for the master in use, each like its own among `rows`, without a key; none where the font
    /// has one master.
    fn only(&self, rows: &[(&'static str, &'static [&'static str], Row)]) -> Vec<Row> {
        let Some(master) = self.master.filter(|_| self.places) else { return Vec::new() };
        let name = every_master::only_name(master);
        let mut out = Vec::new();
        for top in WITH_ONLY {
            let mut own: Vec<Row> = Vec::new();
            let here = |id: &str| top != EDIT || (!self.font_view && EDIT_ONLY.contains(&id));
            for (_, _, row) in rows.iter().filter(|(id, menu, _)| menu.first() == Some(&top) && here(id)) {
                if !every_master::offered(&row.command.id, &row.command.params) {
                    continue;
                }
                let mut params = serde_json::json!({ "command": row.command.id });
                if let (Some(params), false) = (params.as_object_mut(), row.command.params.is_null()) {
                    params.insert("params".into(), row.command.params.clone());
                }
                let mut row = row.clone();
                row.path = vec![top.to_string(), name.clone()];
                row.command = CommandRef::with_params(every_master::ONLY, params);
                (row.alternate, row.shortcut) = (None, None);
                own.push(row);
            }
            if !own.is_empty() {
                out.push(Row::separator(&[top]));
                out.append(&mut own);
            }
        }
        out
    }

    /// Why the selection greys out the row of `id`, if it does.
    fn greyed(&self, id: &str) -> Option<&str> {
        self.greyed.iter().find(|(g, _)| *g == id).map(|(_, why)| why.as_str())
    }
}

/// The menu bar: one row per engine and shell command with a menu path, the `lists` rows at the place of the command they
/// run, the `recent` rows in File › Open Recent and the `panels` rows in Window › Panels, in the order and groups of
/// `menu_layout`, then the `extra` rows. `enabled(at)` answers for the engine command at index `at` of
/// `command_specs()`; a row the selection greys out carries why as its tooltip.
fn menu(enabled: impl Fn(usize) -> bool, states: &MenuStates<'_>, lists: &[Row], recent: &[Row], panels: &[Row], extra: &[Row]) -> MenuBar {
    let mut listed: Vec<(&'static str, &'static [&'static str], Row)> = Vec::new();
    let names = ShowWords::english();
    let specs = glyphcraft_engine::cmd::command_specs().iter().enumerate();
    for (at, spec) in specs.filter(|(_, spec)| has_engine_row(spec) && states.has_row(spec.id)) {
        let label = super::menu_labels::label(spec.id, spec.label, states.dialogs, states.places);
        let label = match menu_name(&names, spec.id).filter(|_| states.places) {
            Some(name) => name,
            None => states.named(spec.id, &label),
        };
        let mut row = states.checked(Row::new(spec.menu, CommandRef::new(spec.id), label), spec.id);
        row.enabled = enabled(at);
        if row.enabled
            && let Some(why) = states.greyed(spec.id)
        {
            row.enabled = false;
            row.tooltip = Some(why.to_string());
        }
        row.alternate = states.alternate(spec.id);
        match super::menu_variants::rows(&row) {
            Some(variants) => listed.extend(variants.into_iter().map(|mut row| {
                if states.places {
                    row.label = names::words(&row.label).into_owned();
                }
                (spec.id, spec.menu, row)
            })),
            None => listed.push((spec.id, spec.menu, row)),
        }
    }
    for command in shell_commands::MODULES.iter().flat_map(|module| module.commands).filter(|c| has_shell_row(c) && states.has_row(c.id)) {
        let label = super::menu_labels::label(command.id, command.label, states.dialogs, states.places);
        let label = states.named(command.id, &label);
        let mut row = states.checked(Row::new(command.menu, CommandRef::new(command.id), label), command.id);
        if command.id == SELECT_ALL && !states.own_select_all {
            row.command = CommandRef::new(CRAFT_SELECT_ALL);
        }
        if let Some(why) = states.greyed(command.id) {
            row.enabled = false;
            row.tooltip = Some(why.to_string());
        }
        row.alternate = states.alternate(command.id);
        listed.push((command.id, command.menu, row));
    }
    for row in lists {
        if let Some((id, menu)) = super::menu_lists::listed(&row.command.id) {
            listed.push((id, menu, if super::menu_lists::names_its_own(id) { own_name(row.clone()) } else { row.clone() }));
        }
    }
    let mut panels = panels.to_vec();
    if states.places {
        for row in &mut panels {
            row.label = names::words(&row.label).into_owned();
        }
    }
    let only = states.only(&listed);
    if states.places {
        // Make stands for it; the one for a single master keeps its row there.
        listed.retain(|(id, ..)| *id != make::COMPONENT);
    }
    let mut rows: Vec<Row> = arrange(listed, recent.to_vec(), panels)
        .into_iter()
        .map(|placed| match placed {
            Placed::Row(row) => row,
            Placed::Line(path) => Row::separator(&path),
        })
        .collect();
    if !states.places {
        rows.extend(extra.iter().cloned());
        return craft::menu::from_items(MENU_ORDER, &rows);
    }
    // The names of macros, of their folders, of masters and of open fonts are their own.
    let own = rows.len();
    rows.extend(extra.iter().cloned());
    rows.extend(only);
    for (at, row) in rows.iter_mut().enumerate() {
        for part in row.path.iter_mut().take(if at < own { usize::MAX } else { 1 }) {
            let ours = names::words(part).into_owned();
            *part = ours;
        }
    }
    let order: Vec<_> = MENU_ORDER.iter().map(|title| names::words(title)).collect();
    let order: Vec<&str> = order.iter().map(|title| title.as_ref()).collect();
    craft::menu::from_items(&order, &rows)
}

/// Whether the engine command `spec` has a row of its own in the menu bar: an Alt alternate rides on its base row, a
/// dialog's row can stand for its command, the recent files' submenu stands for `file.openRecent`, and a submenu of
/// `menu_lists` for the command it runs.
pub(super) fn has_engine_row(spec: &CommandSpec) -> bool {
    !spec.menu.is_empty()
        && spec.id != super::document_menu::OPEN_RECENT
        && super::menu_alternates::alternate_of(spec.id).is_none()
        && !super::menu_alternates::row_taken_by_dialog(spec.id)
        && !super::menu_lists::LISTED.contains(&spec.id)
}

/// Whether the shell command `command` has a row of its own in the menu bar.
pub(super) fn has_shell_row(command: &UiCommand) -> bool {
    !command.menu.is_empty() && super::menu_alternates::alternate_of(command.id).is_none() && !super::menu_lists::LISTED.contains(&command.id)
}
