//! The app: the fonts, the window and the loop. A frame draws the window from what is there; what its parts asked for is
//! carried out after it, in order, so nothing changes while something is drawn.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use craft::behavior::placement::Defaults;
use craft::theme::ModeChoice;
use craft::ui::runtime::commands::{
    AppCatalog, Binding, CommandDef, CommandInput, CommandRef, CommandSet as _, EditCommands, Fired, ModalRule, Scope,
};
use craft::ui::runtime::env::RootEnv;
use craft::ui::runtime::frame::{FrameInput, FrameOutput};
use craft::ui::shell::RecentView;
use craft::ui::shell::app::{AppSpec, ShellApp};
use craft::ui::shell::embed::CloseDecision;
use craft_ext::ui::shell::app::WindowApp;
use egui::Ui;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::font_changes::ChangeKind;
use glyphcraft_kit::engine::settings::MAX_RECENT_DOCUMENTS;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::part::Live;
use glyphcraft_kit::{Ask, Cx, Registry, RowDef, Value, json, list, theme};
use glyphcraft_state::{Desk, Refused, Stand, Tool};

use crate::asking::Asking;
use crate::closing::{Closing, Then};
use crate::commanded::held_rows;
use crate::control::Control;
use crate::files::Files;
use crate::kept::Kept;
use crate::recent::Recent;
use crate::services::Services;
use crate::window::{Help, Window};
use crate::windows::Windows;
use crate::workspaces::{MAX_OWN, Workspaces};
use crate::{folder, menus, native, rows, surfaces, tools, windows};

/// The application id, which a Linux desktop matches with the installed `.desktop` file.
const APP_ID: &str = "ai.storyteller.glyphcraft";

/// How the app starts.
#[derive(Default)]
pub struct Options {
    /// The font to open.
    pub file: Option<PathBuf>,
    /// The port of the control channel on this computer, and the token its clients sign in with.
    pub control: Option<(u16, String)>,
    /// Light or dark whatever the system says.
    pub dark: Option<bool>,
    pub size: Option<[f32; 2]>,
    /// The folder for settings, recent fonts and copies of unsaved work in place of the app's own; empty keeps nothing.
    pub settings: Option<OsString>,
}

/// Opens the window and runs until it closes.
pub fn run(options: Options, registry: Registry) -> Result<(), String> {
    const WINDOW: [f32; 2] = [1440.0, 900.0];
    const WINDOW_MIN: [f32; 2] = [800.0, 520.0];
    let _ = craft::platform::logs::install(craft::platform::logs::LogNames::new("glyphcraft"));
    let size = options.size.unwrap_or(WINDOW);
    let mut spec = AppSpec::new(APP_ID, "GlyphCraft", Defaults::new(size, WINDOW_MIN));
    if cfg!(target_os = "macos") {
        use craft::window::policy::{TitleBarPref, decide_for};
        let backend = spec.shell_info.backend;
        spec = spec.frame(decide_for(craft::window::Prefix::new("GLYPHCRAFT"), backend, TitleBarPref::Integrated));
    }
    let rootless = windows::rootless(spec.shell_info.backend);
    if rootless {
        spec = spec.windowless_root();
    }
    let folder = folder::find(options.settings.clone());
    let (kept, workspaces, view) = Kept::open(folder.as_deref());
    spec = spec.placement(kept.places());
    let kept = Before { folder, kept, workspaces, view };
    craft_ext::ui::shell::app::run(spec, None, move |ctx, _| App::open(ctx, options, registry, Windows::new(rootless, size.into()), kept))
        .map_err(|e| e.to_string())
}

/// What an earlier run left.
struct Before {
    folder: Option<PathBuf>,
    kept: Kept,
    workspaces: Workspaces,
    view: RecentView,
}

pub struct App {
    pub(crate) session: Session,
    pub(crate) registry: Registry,
    pub(crate) letters: Letters,
    /// The tabs of each open font, by the font's id.
    pub(crate) desks: HashMap<u64, Desk>,
    /// The window in hand, and the others (`windows`).
    pub(crate) window: Window,
    pub(crate) beside: Vec<Window>,
    pub(crate) windows: Windows,
    pub(crate) root: RootEnv,
    input: CommandInput,
    control: Option<Control>,
    /// The menu bar of a Mac, and the context whose keys it hands back.
    pub(crate) native: Option<craft::menu::NativeMenu>,
    pub(crate) ctx: egui::Context,
    pub(crate) files: Files,
    /// The questions about files that are being opened or saved; the first one shows.
    pub(crate) asking: Vec<Asking>,
    /// The questions about unsaved changes, while they are asked.
    pub(crate) closing: Option<Closing>,
    /// Every question is answered: the app may end.
    pub(crate) gone: bool,
    /// The app was started with a control channel.
    pub(crate) tried: bool,
    /// The fonts opened last.
    pub(crate) recent: Recent,
    pub(crate) services: Services,
    pub(crate) workspaces: Workspaces,
    pub(crate) kept: Kept,
    /// How often a font was changed.
    pub(crate) changes: u64,
    /// The app was started light or dark: the setting doesn't count.
    fixed_mode: bool,
}

impl App {
    fn open(ctx: &egui::Context, options: Options, registry: Registry, mut windows: Windows, kept: Before) -> App {
        let Before { folder, kept, workspaces, view } = kept;
        theme::scroll_bars(ctx);
        let mut root = theme::dress(RootEnv::default());
        if let Some(dark) = options.dark {
            root.mode = if dark { ModeChoice::Dark } else { ModeChoice::Light };
        }
        let fixed_mode = options.dark.is_some();
        let first = Window::new(windows.number(), None, &registry, &workspaces);
        windows.order.push(first.id);
        let mut session = Session::new();
        session.report_font_changes();
        let (services, problem) = Services::open(&mut session, folder.as_deref(), ctx);
        session.always_keep_versions();
        let mut app = App {
            session,
            window: first,
            beside: Vec::new(),
            windows,
            registry,
            letters: Letters::default(),
            desks: HashMap::new(),
            root,
            input: keys(),
            control: None,
            native: None,
            ctx: ctx.clone(),
            tried: options.control.is_some(),
            files: Files::new(ctx),
            asking: Vec::new(),
            closing: None,
            gone: false,
            recent: Recent::new(folder.as_deref(), view),
            services,
            workspaces,
            kept,
            changes: 0,
            fixed_mode,
        };
        app.window.say = problem;
        app.control = options.control.and_then(|(port, token)| Control::listen(port, token, ctx));
        if let Some(file) = options.file {
            app.open_file(&file);
            app.asked_for_font();
        }
        app.settle();
        menus::refresh(&mut app);
        app.native = native::install(&app.window.menu, ctx);
        app
    }

    /// The tabs of the font of the window in hand.
    pub(crate) fn desk(&mut self) -> &mut Desk {
        self.desks.entry(self.window.font.unwrap_or(0)).or_default()
    }

    pub(crate) fn desk_now(&self) -> Option<&Desk> {
        self.desks.get(&self.window.font?)
    }

    /// What a part may read, for a look only: what `with` asks for is not carried out.
    pub(crate) fn read<R>(&self, with: impl FnOnce(&Cx<'_>) -> R) -> R {
        let none = Desk::default();
        with(&Cx::new(self.doc(), self.desk_now().unwrap_or(&none), &self.window.stand, &self.letters, &std::cell::RefCell::default()))
    }

    /// Runs `with` on what a part may read, then carries out what it asked for.
    pub(crate) fn with_cx<R>(&mut self, with: impl FnOnce(&Cx<'_>) -> R) -> R {
        let asks = std::cell::RefCell::default();
        self.desk();
        let none = Desk::default();
        let result = with(&Cx::new(self.doc(), self.desk_now().unwrap_or(&none), &self.window.stand, &self.letters, &asks));
        self.carry_out(asks.into_inner());
        result
    }

    /// What the engine made of the fonts since the last call: tabs and selections follow renamed glyphs.
    fn follow_changes(&mut self) {
        for change in self.session.take_font_changes() {
            if matches!(change.kind, ChangeKind::Preview | ChangeKind::Cancel) {
                continue;
            }
            self.changes = self.changes.wrapping_add(1);
            self.window.stand.refused = None;
            if change.renames.is_empty() {
                continue;
            }
            let names: HashMap<&str, &str> = change.renames.iter().map(|renamed| (renamed.from.as_str(), renamed.to.as_str())).collect();
            let now = |name: &str| names.get(name).copied();
            if let Some(desk) = self.desks.get_mut(&change.document) {
                desk.follow(now);
            }
            for window in std::iter::once(&mut self.window).chain(&mut self.beside).filter(|window| window.font == Some(change.document)) {
                window.stand.follow(now);
            }
        }
    }

    /// 24.9: light or dark as the setting says, unless the app was started in one of them.
    fn take_mode(&mut self) {
        if self.fixed_mode {
            return;
        }
        let mode = match self.session.settings().get("appearance.mode").ok().as_ref().and_then(Value::as_str) {
            Some("light") => ModeChoice::Light,
            Some("dark") => ModeChoice::Dark,
            _ => ModeChoice::System,
        };
        if self.root.mode != mode {
            self.root.mode = mode;
            self.ctx.request_repaint();
        }
    }

    /// Does one thing. What the window said before goes once the thing changes a font or has something to say itself.
    pub(crate) fn act(&mut self, act: impl FnOnce(&mut App)) {
        let (said, changes) = (std::mem::take(&mut self.window.say), self.changes);
        act(self);
        self.follow_changes();
        if self.window.say.is_empty() && self.changes == changes {
            self.window.say = said;
        }
    }

    /// Carries out what the parts of the window in hand asked for, in order.
    fn carry_out(&mut self, asks: Vec<Ask>) {
        for ask in asks {
            self.act(|app| app.carry_out_one(ask));
        }
    }

    fn carry_out_one(&mut self, ask: Ask) {
        // While a drag runs in the window of another font, a command would change that font.
        if matches!(ask, Ask::Live(_) | Ask::Work(_) | Ask::WorkThen(_)) && !self.work_here() {
            log::debug!("dropped a change: another font is being changed");
            return;
        }
        match ask {
            Ask::Run(command, params) => {
                if let Err(e) = self.execute(command, &params) {
                    self.window.say = e;
                }
            }
            Ask::Live(live) => {
                let done = match live {
                    Live::Begin(label) => self.session.begin(&label),
                    Live::Preview(command, params) => self.session.preview(&command, &params).map(|_| ()),
                    Live::Commit => self.session.commit().map(|_| ()),
                    Live::Cancel => self.session.cancel(),
                };
                if let Err(e) = done {
                    self.window.say = e.to_string();
                }
            }
            Ask::Row(row) => self.run_row(&row),
            Ask::Desk(change) => {
                let mut stand = std::mem::take(&mut self.window.stand);
                change(self.desk(), &mut stand);
                self.window.stand = stand;
            }
            Ask::Work(work) => {
                let desk = self.desks.entry(self.window.font.unwrap_or(0)).or_default();
                if let Some(words) = work(&mut self.session, desk, &mut self.window.stand) {
                    self.window.say = words;
                }
                self.note_opened(self.window.font);
            }
            Ask::Pick(pick, then) => self.pick_for_part(pick, then),
            Ask::PickFiles(pick, then) => self.pick_files_for_part(pick, then),
            Ask::PickFolder(title, then) => self.pick_folder_for_part(title, then),
            Ask::Open(id) => self.window.open(id),
            Ask::Close(id) => self.close_part(id),
            Ask::Say(words) => self.window.say = words,
            Ask::SayWith(words, label, then) => {
                self.window.say.clone_from(&words);
                self.window.help = Some(Help { words, label, then });
            }
            Ask::Enter(field, command, params) => {
                self.window.stand.refused = self.execute(command, &params).err().map(|words| Refused { field, words });
            }
            Ask::WorkThen(work) => {
                let desk = self.desks.entry(self.window.font.unwrap_or(0)).or_default();
                let then = work(&mut self.session, desk, &mut self.window.stand);
                self.note_opened(self.window.font);
                self.follow_changes();
                self.with_cx(then);
            }
            Ask::PickFolderThen(title, then) => self.pick_folder_then(title, then),
            Ask::ShowInFolder(path) => {
                if let Err(e) = craft::platform::open::reveal(&path) {
                    self.window.say = e;
                }
            }
        }
    }

    /// Runs a menu row: what the app registered for it, else what the shell does itself, else the panel, window or dialog
    /// it is named after.
    pub(crate) fn run_row(&mut self, id: &str) {
        if self.window.font.is_none() && !rows::without_font(id) {
            return;
        }
        if let Some(surface) = id.strip_prefix(rows::OPEN_PART).and_then(list::surface) {
            self.window.open(surface.id);
        } else if let Some(at) = id.strip_prefix(rows::OPEN_RECENT).and_then(|at| at.parse::<usize>().ok()) {
            if let Some(path) = self.recent.files.get(at).map(|file| file.path.clone()) {
                self.open_recent(&path);
            }
        } else if let Some(at) = id.strip_prefix(rows::OWN_WORKSPACE).and_then(|at| at.parse().ok()) {
            self.choose_own_workspace(at);
        } else if let Some(at) = id.strip_prefix(rows::DELETE_OWN).and_then(|at| at.parse().ok()) {
            self.ask_delete_workspace(at);
        } else if self.registry.rows.iter().any(|def| def.row == id) {
            // The Glyphs view and a tab may each have a row of the same name: the one that can be used now counts.
            let defs: Vec<RowDef> = self.registry.rows.iter().filter(|def| def.row == id).copied().collect();
            // What a row leaves for a part is carried out when that is drawn next.
            self.ctx.request_repaint();
            self.with_cx(|cx| {
                if let Some(def) = defs.iter().find(|def| (def.state)(cx).enabled) {
                    (def.run)(cx);
                }
            });
        } else if self.run_commanded(id) {
        } else if let Some(def) = rows::find(id) {
            if (def.state)(self).enabled {
                (def.run)(self);
            }
        } else if let Some(surface) = list::rows().get(id).and_then(|row| surfaces::opened_by(row)).filter(|part| self.registry.has(part.id)) {
            self.window.open(surface.id);
        }
    }

    fn take_fired(&mut self, fired: Vec<Fired>) {
        for fired in fired {
            if self.kept_apart(&fired) {
                continue;
            }
            // craft takes the words out of the input for the row Paste. They go back there, where the page reads them: the
            // row would ask the system for them again, which presses the row again.
            if fired.command.id == rows::PASTE
                && let Some(words) = fired.pasted.as_ref().and_then(|pasted| pasted.text.as_deref())
                && let Some(at) = self.window.viewport
            {
                self.clip_to(at, rows::PASTE, Some(words));
                continue;
            }
            // craft has a command of its own for this key, with another id than the row; the others share theirs.
            let id = if fired.command.id == EditCommands::SelectAll.id() { "edit.select-all" } else { &*fired.command.id };
            self.act(|app| app.run_row(id));
        }
    }
}

/// Every key of the menus. A key the keymap cannot read stays without effect; the row still works.
fn keys() -> CommandInput {
    let mut defs: Vec<CommandDef> = Vec::new();
    for (id, row) in list::rows() {
        let mut def = CommandDef::new(CommandRef::new(*id), row.label, Scope::app());
        if let Some(binding) =
            row.key.filter(|_| !row.system || *id == rows::QUIT).and_then(menus::chord).and_then(|chord| Binding::parse(&chord.portable()).ok())
        {
            def = def.with_default(binding);
        }
        if rows::anywhere(id) {
            def = def.with_modal(ModalRule::InDialogs);
        }
        defs.push(def);
    }
    defs.extend(held_rows().map(|(id, row)| {
        let name = list::rows().get(row).map_or(row, |row| row.label);
        CommandDef::new(CommandRef::new(id), name, Scope::app())
    }));
    defs.extend((0..MAX_RECENT_DOCUMENTS).map(|at| {
        CommandDef::new(CommandRef::new(format!("{}{at}", rows::OPEN_RECENT)), "Open Recent", Scope::app()).with_modal(ModalRule::InDialogs)
    }));
    for (start, name) in [(rows::OWN_WORKSPACE, "Workspace"), (rows::DELETE_OWN, "Delete Workspace")] {
        defs.extend(
            (0..MAX_OWN).map(|at| CommandDef::new(CommandRef::new(format!("{start}{at}")), name, Scope::app()).with_modal(ModalRule::InDialogs)),
        );
    }
    for tool in Tool::ALL {
        let name = format!("{tool:?}");
        defs.push(CommandDef::new(tools::command(tool), name, tools::SCOPE.scope().unwrap_or_else(Scope::app)));
    }
    if cfg!(debug_assertions) {
        defs.extend(
            list::surfaces().iter().map(|part| CommandDef::new(CommandRef::new(format!("{}{}", rows::OPEN_PART, part.id)), part.name, Scope::app())),
        );
    }
    defs.sort_by(|a, b| a.command.id.cmp(&b.command.id));
    match AppCatalog::new(defs, 1) {
        Ok(catalog) => CommandInput::new().catalog(catalog),
        Err(e) => {
            log::error!("the keys of the menus: {e:?}");
            CommandInput::new()
        }
    }
}

impl ShellApp for App {
    fn frame_input(&mut self) -> FrameInput {
        if let Some(native) = &mut self.native {
            native.poll(&self.ctx);
        }
        FrameInput::new(self.root.clone()).commands(self.input.clone())
    }

    fn output(&mut self, output: FrameOutput) {
        self.take_fired(output.fired);
    }

    fn logic(&mut self, ctx: &egui::Context) {
        if self.gone {
            self.end();
        }
        self.take_mode();
        self.take_picked();
        self.reopen_next();
        self.settle();
        if let Some(mut control) = self.control.take() {
            control.answer(self, ctx);
            self.control = Some(control);
        }
        native::update(self, ctx);
    }

    fn tick(&mut self, _: std::time::Instant) -> Option<std::time::Instant> {
        self.serve()
    }

    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.show_windows(ui);
        if let Some(control) = &mut self.control {
            control.after_ui(&ctx);
        }
    }

    fn close_requested(&mut self) -> CloseDecision {
        if self.gone {
            self.end_services();
            return CloseDecision::Close;
        }
        // Without a root window craft asks this too when the last window is gone. A Mac app goes on then.
        if self.windows.order.is_empty() {
            if cfg!(target_os = "macos") {
                return CloseDecision::Hold;
            }
            self.end_services();
            return CloseDecision::Close;
        }
        match self.windows.order.first() {
            Some(first) if !self.windows.rootless => self.leave(Then::Close(*first)),
            _ => self.leave(Then::Quit),
        }
        if !self.gone {
            return CloseDecision::Hold;
        }
        self.end_services();
        CloseDecision::Close
    }

    fn opened(&mut self, _: &egui::Context, requests: Vec<craft::platform::open::Intake>) {
        if requests.iter().any(|request| matches!(request, craft::platform::open::Intake::Quit)) {
            self.leave(Then::Quit);
        }
        for path in requests.iter().flat_map(menus::files_of) {
            self.file_command(self.whose(), "file.open", json!({ "path": path }));
            self.asked_for_font();
        }
    }
}

impl WindowApp for App {
    fn frame_ended(&mut self, window: &eframe::Frame) {
        // Without a root window there is no window to hand over.
        self.files.panels.pump(Some(window).filter(|_| !self.windows.rootless));
    }
}

/// The state of a window's parts borrowed apart from what they read.
pub(crate) struct Split<'a> {
    pub window: &'a mut Window,
    pub registry: &'a Registry,
    pub cx: Cx<'a>,
    pub lit: Lit,
    /// A change is being shown that is not in the font yet.
    pub live: bool,
}

/// What stays light while the app is dark.
#[derive(Clone, Copy)]
pub(crate) struct Lit {
    pub letter: bool,
    pub glyphs: bool,
}

impl App {
    /// Draws with the window's own parts at hand, then carries out what they asked for.
    pub(crate) fn draw(&mut self, draw: impl FnOnce(Split<'_>)) {
        let asks = std::cell::RefCell::default();
        let stand: Arc<Stand> = Arc::new(self.window.stand.clone());
        let font = self.window.font;
        let desk = self.desks.entry(font.unwrap_or(0)).or_default();
        let doc = self.session.documents().iter().find(|doc| Some(doc.id) == font);
        let light = |id: &str| self.session.settings().get_bool(id) == Some(true);
        let lit = Lit { letter: light("appearance.alwaysLightModeEditView"), glyphs: light("appearance.alwaysLightModeFontView") };
        let cx = Cx::new(doc, desk, &stand, &self.letters, &asks);
        let live = self.session.interaction().is_some();
        draw(Split { window: &mut self.window, registry: &self.registry, cx, lit, live });
        self.carry_out(asks.into_inner());
    }
}
