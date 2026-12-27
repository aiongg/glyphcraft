//! The app: the fonts, the window and the loop. A frame draws the window from what is there; what its parts asked for is
//! carried out after it, in order, so nothing changes while something is drawn.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use craft::behavior::placement::Defaults;
use craft::theme::ModeChoice;
use craft::ui::runtime::commands::{AppCatalog, Binding, CommandDef, CommandInput, CommandRef, Fired, Scope};
use craft::ui::runtime::env::RootEnv;
use craft::ui::runtime::frame::{FrameInput, FrameOutput};
use craft::ui::shell::app::{AppSpec, ShellApp};
use craft::ui::shell::embed::CloseDecision;
use craft_ext::ui::shell::app::WindowApp;
use egui::Ui;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::part::Live;
use glyphcraft_kit::{Ask, Cx, Registry, json, list};
use glyphcraft_state::{Desk, Stand, Tool};

use crate::asking::Asking;
use crate::closing::{Closing, Then};
use crate::control::Control;
use crate::files::Files;
use crate::window::Window;
use crate::{menus, native, rows, surfaces, tools, window};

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
}

/// Opens the window and runs until it closes.
pub fn run(options: Options, registry: Registry) -> Result<(), String> {
    const WINDOW: [f32; 2] = [1440.0, 900.0];
    const WINDOW_MIN: [f32; 2] = [800.0, 520.0];
    let _ = craft::platform::logs::install(craft::platform::logs::LogNames::new("glyphcraft"));
    let mut spec = AppSpec::new(APP_ID, "GlyphCraft", Defaults::new(options.size.unwrap_or(WINDOW), WINDOW_MIN));
    if cfg!(target_os = "macos") {
        use craft::window::policy::{TitleBarPref, decide_for};
        let backend = spec.shell_info.backend;
        spec = spec.frame(decide_for(craft::window::Prefix::new("GLYPHCRAFT"), backend, TitleBarPref::Integrated));
    }
    craft_ext::ui::shell::app::run(spec, None, move |ctx, _| App::open(ctx, options, registry)).map_err(|e| e.to_string())
}

pub struct App {
    pub(crate) session: Session,
    pub(crate) registry: Registry,
    pub(crate) letters: Letters,
    /// The tabs of each open font, by the font's id.
    pub(crate) desks: HashMap<u64, Desk>,
    pub(crate) window: Window,
    pub(crate) root: RootEnv,
    input: CommandInput,
    control: Option<Control>,
    /// The menu bar of a Mac, and the context whose keys it hands back.
    pub(crate) native: Option<craft::menu::NativeMenu>,
    pub(crate) ctx: egui::Context,
    pub(crate) files: Files,
    /// The question about a file that is being opened or saved.
    pub(crate) asking: Option<Asking>,
    /// The questions about unsaved changes, while they are asked.
    pub(crate) closing: Option<Closing>,
    /// Every question is answered: the window may close.
    pub(crate) gone: bool,
}

impl App {
    fn open(ctx: &egui::Context, options: Options, registry: Registry) -> App {
        let mut root = RootEnv::default();
        if let Some(dark) = options.dark {
            root.mode = if dark { ModeChoice::Dark } else { ModeChoice::Light };
        }
        let mut app = App {
            session: Session::new(),
            window: Window::new(&registry),
            registry,
            letters: Letters::default(),
            desks: HashMap::new(),
            root,
            input: keys(),
            control: None,
            native: None,
            ctx: ctx.clone(),
            files: Files::new(ctx),
            asking: None,
            closing: None,
            gone: false,
        };
        app.control = options.control.and_then(|(port, token)| Control::listen(port, token, ctx));
        match options.file {
            Some(file) => app.open_file(&file),
            None => {
                if let Err(e) = app.session.execute("file.new", &json!({})) {
                    app.window.say = e.to_string();
                }
            }
        }
        menus::refresh(&mut app);
        app.native = native::install(&app.window.menu, ctx);
        app
    }

    /// The tabs of the font in front.
    pub(crate) fn desk(&mut self) -> &mut Desk {
        let id = self.session.active().map_or(0, |doc| doc.id);
        self.desks.entry(id).or_default()
    }

    pub(crate) fn desk_now(&self) -> Option<&Desk> {
        self.desks.get(&self.session.active().map_or(0, |doc| doc.id))
    }

    /// What a part may read, for a look only: what `with` asks for is not carried out.
    pub(crate) fn read<R>(&self, with: impl FnOnce(&Cx<'_>) -> R) -> R {
        let none = Desk::default();
        with(&Cx::new(&self.session, self.desk_now().unwrap_or(&none), &self.window.stand, &self.letters, &std::cell::RefCell::default()))
    }

    /// Runs `with` on what a part may read, then carries out what it asked for.
    pub(crate) fn with_cx<R>(&mut self, with: impl FnOnce(&Cx<'_>) -> R) -> R {
        let id = self.session.active().map_or(0, |doc| doc.id);
        let desk = self.desks.entry(id).or_default();
        let asks = std::cell::RefCell::default();
        let result = with(&Cx::new(&self.session, desk, &self.window.stand, &self.letters, &asks));
        self.carry_out(asks.into_inner());
        result
    }

    /// Carries out what the parts asked for, in order.
    fn carry_out(&mut self, asks: Vec<Ask>) {
        for ask in asks {
            match ask {
                Ask::Run(command, params) => {
                    if let Err(e) = self.session.execute(command, &params) {
                        self.window.say = e.to_string();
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
                    let id = self.session.active().map_or(0, |doc| doc.id);
                    let desk = self.desks.entry(id).or_default();
                    if let Some(words) = work(&mut self.session, desk, &mut self.window.stand) {
                        self.window.say = words;
                    }
                }
                Ask::Open(id) => self.window.open(id),
                Ask::Close(id) => self.window.close(id),
                Ask::Say(words) => self.window.say = words,
            }
        }
    }

    /// Runs a menu row: what the app registered for it, else what the shell does itself, else the panel, window or dialog
    /// it is named after.
    pub(crate) fn run_row(&mut self, id: &str) {
        if let Some(surface) = id.strip_prefix(rows::OPEN_PART).and_then(list::surface) {
            self.window.open(surface.id);
        } else if let Some(def) = self.registry.rows.iter().find(|def| def.row == id).copied() {
            self.with_cx(|cx| {
                if (def.state)(cx).enabled {
                    (def.run)(cx);
                }
            });
        } else if let Some(def) = rows::find(id) {
            if (def.state)(self).enabled {
                (def.run)(self);
            }
        } else if let Some(surface) = list::rows().get(id).and_then(|row| surfaces::opened_by(row)) {
            self.window.open(surface.id);
        }
    }

    fn take_fired(&mut self, fired: Vec<Fired>) {
        for fired in fired {
            self.run_row(&fired.command.id);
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
        defs.push(def);
    }
    for tool in Tool::ALL {
        let name = format!("{tool:?}");
        defs.push(CommandDef::new(CommandRef::new(format!("tool.{}", name.to_lowercase())), name, Scope::app()));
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
        FrameInput::new(self.root.clone()).commands(self.input.clone().states(tools::states(self)))
    }

    fn output(&mut self, output: FrameOutput) {
        self.take_fired(output.fired);
    }

    fn logic(&mut self, ctx: &egui::Context) {
        self.take_picked();
        if let Some(mut control) = self.control.take() {
            control.answer(self, ctx);
            self.control = Some(control);
        }
        native::update(self, ctx);
    }

    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        window::show(ui, self);
        if let Some(control) = &mut self.control {
            control.after_ui(&ctx);
        }
    }

    fn close_requested(&mut self) -> CloseDecision {
        if !self.gone {
            self.leave(Then::Quit);
        }
        if self.gone { CloseDecision::Close } else { CloseDecision::Hold }
    }

    fn opened(&mut self, _: &egui::Context, requests: Vec<craft::platform::open::Intake>) {
        for path in requests.iter().flat_map(menus::files_of) {
            self.file_command("file.open", json!({ "path": path }));
        }
    }
}

impl WindowApp for App {
    fn frame_ended(&mut self, window: &eframe::Frame) {
        self.files.panels.pump(Some(window));
    }
}

/// The state of a window's parts borrowed apart from what they read.
pub(crate) struct Split<'a> {
    pub window: &'a mut Window,
    pub registry: &'a Registry,
    pub cx: Cx<'a>,
}

impl App {
    /// Draws with the window's own parts at hand, then carries out what they asked for.
    pub(crate) fn draw(&mut self, draw: impl FnOnce(Split<'_>)) {
        let id = self.session.active().map_or(0, |doc| doc.id);
        let desk = self.desks.entry(id).or_default();
        let asks = std::cell::RefCell::default();
        let stand: Arc<Stand> = Arc::new(self.window.stand.clone());
        let cx = Cx::new(&self.session, desk, &stand, &self.letters, &asks);
        draw(Split { window: &mut self.window, registry: &self.registry, cx });
        self.carry_out(asks.into_inner());
    }
}
