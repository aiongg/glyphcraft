//! The app: the fonts, the window and the loop. A frame draws the window from what is there; what its parts asked for is
//! carried out after it, in order, so nothing changes while something is drawn.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use craft::behavior::placement::Defaults;
use craft::i18n::{Direction, I18n, Lang};
use craft::theme::{ContrastChoice, ModeChoice, MotionChoice, Size};
use craft::ui::runtime::commands::{CommandInput, FireSource, Fired};
use craft::ui::runtime::env::{RootEnv, Scale};
use craft::ui::runtime::frame::{FrameInput, FrameOutput};
use craft::ui::shell::RecentView;
use craft::ui::shell::app::{AppSpec, ShellApp};
use craft::ui::shell::embed::CloseDecision;
use craft_ext::ui::shell::app::WindowApp;
use egui::{Color32, Ui};
use glyphcraft_kit::cx::{Again, Then as Next};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::font_changes::ChangeKind;
use glyphcraft_kit::engine::settings::UserSettings;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::look::{DARK, Drawn, LIGHT, Page, set_density};
use glyphcraft_kit::part::Live;
use glyphcraft_kit::times::{self, computed, note, timed};
use glyphcraft_kit::tongue::{self, Extra, Tongue};
use glyphcraft_kit::{Ask, Cx, Registry, RowDef, Value, engine, json, list, plain, scrub, theme, way};
use glyphcraft_state::{Desk, Front, Refused, Stand, Tool};

use glyphcraft_widgets::files_in;

use crate::agents::Agents;
use crate::asking::Asking;
use crate::closing::{Closing, Then};
use crate::commanded::not_behind;
use crate::control::Control;
use crate::files::Files;
use crate::kept::Kept;
use crate::recent::Recent;
use crate::services::Services;
use crate::themes::ThemeChoice;
use crate::window::{Help, Window};
use crate::windows::Windows;
use crate::working::edits;
use crate::workspaces::Workspaces;
use crate::{dialog, dock};
use crate::{folder, keys, menus, native, pastes, presses, rows, surfaces, watching, windows};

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
    /// The log says after each drag how long its frames took.
    pub times: bool,
    /// With `control`: no font stands in the root window, also where the app must have one (X11). The windows then belong
    /// to each other as on a Mac, whose app has no root window.
    pub bare_root: bool,
    /// With `control`: a person watches what an agent does (`watching`).
    pub watch: bool,
    /// Catalogs beside those of the build, to look at a translation.
    pub catalogs: Vec<Extra>,
    /// The icon of the windows and, for an app outside a bundle, of the Dock. An empty one leaves the system's.
    pub icon: Option<egui::IconData>,
}

/// Opens the window and runs until it closes.
pub fn run(mut options: Options, registry: Registry) -> Result<(), String> {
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
    let rootless = rootless || options.bare_root && options.control.is_some();
    let folder = folder::find(options.settings.clone());
    let (kept, workspaces, view) = Kept::open(folder.as_deref());
    spec = spec.placement(kept.places());
    let kept = Before { folder, kept, workspaces, view };
    let watched = options.watch && options.control.is_some();
    let first = move |ctx: &egui::Context| {
        glyphcraft_kit::faces::begin(ctx);
        pastes::install(ctx);
        presses::install(ctx);
        if watched {
            watching::install(ctx);
        }
    };
    let faces = crate::faces::faces();
    let others = glyphcraft_kit::faces::provider(faces.as_ref().map(|[regular, _]| regular.bytes()));
    craft_ext::ui::shell::app::run_after(spec, options.icon.take(), faces, Some(others), first, move |ctx, _| {
        App::open(ctx, options, registry, Windows::new(rootless, size.into()), kept)
    })
    .map_err(|e| e.to_string())
}

/// How many frames every window is drawn anew after its sizes or its language changed (`theme::settle`).
const RESIZED: u8 = 4;

/// A font that has other glyphs than before, or other names for them.
struct Others {
    font: Arc<engine::model::Font>,
    /// A step was taken back.
    undone: bool,
    /// Steps were taken back or made again: a glyph that is new now may be one that was there before.
    back: bool,
    /// The new names of renamed glyphs.
    renamed: std::collections::HashSet<String>,
}

impl Others {
    fn of(font: &Arc<engine::model::Font>) -> Others {
        Others { font: Arc::clone(font), undone: false, back: false, renamed: std::collections::HashSet::default() }
    }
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
    /// 12.2.12: the theme the window is drawn in.
    pub(crate) themes: ThemeChoice,
    /// What craft's own parts work with: the language, and the files a theme is added from.
    host: Arc<craft::host::Host>,
    /// The languages the app has.
    catalogs: Arc<I18n>,
    /// The one that shows, and the state of the settings it was read from.
    language: Option<Lang>,
    language_at: Option<u64>,
    pub(crate) input: CommandInput,
    /// Which tools have something to do, as craft was told last.
    pub(crate) tools_work: Option<[bool; Tool::ALL.len()]>,
    pub(crate) own_keys: keys::Own,
    /// What the keys of this frame ran, until craft's own output comes, and the keys that are still down after it.
    pub(crate) key_rows: Vec<Fired>,
    pub(crate) keys_down: Vec<egui::Key>,
    control: Option<Control>,
    /// Agents the person lets into the window; `None` in tests.
    pub(crate) agents: Option<Agents>,
    /// The menu bar of a Mac, and the context whose keys it hands back.
    pub(crate) native: Option<craft::menu::NativeMenu>,
    /// With `bare_root` on another system than a Mac: what presses the keys of its menu bar.
    pub(crate) stand_in: Option<native::StandIn>,
    pub(crate) ctx: egui::Context,
    pub(crate) files: Files,
    /// The questions about files that are being opened or saved; the first one shows.
    pub(crate) asking: Vec<Asking>,
    /// The questions about unsaved changes, while they are asked.
    pub(crate) closing: Option<Closing>,
    /// The question before a window closes over work that is in no font.
    pub(crate) losing: Option<crate::closing::Losing>,
    /// The fonts being saved beside the window.
    pub(crate) saves: crate::saving::Saves,
    /// The commands that run beside the window.
    pub(crate) works: crate::working::Works,
    /// The export under way.
    pub(crate) aside: Option<crate::asides::Running>,
    pub(crate) openings: crate::opening::Openings,
    /// Every question is answered: the app may end.
    pub(crate) gone: bool,
    /// What waits until the typed fields have given their text (`finishing`), and whether it is being done.
    pub(crate) finishing: Option<crate::finishing::Finishing>,
    pub(crate) finished: bool,
    /// What failed and stays on the screen until it is closed.
    pub(crate) notices: Vec<crate::asking::Notice>,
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
    /// How many of these frames are left.
    resized: u8,
    /// The state of the settings whose label names the window has.
    labels_at: Option<u64>,
    /// What the look at the start found, once it is there: the dialog to open.
    found: Option<std::sync::mpsc::Receiver<&'static str>>,
    /// The font a drag on the icon of a number field changes, while the change is shown and not kept yet.
    scrubbed: Option<u64>,
    /// The font a drag changes by work of its own, such as a number in Font Info, and its undo steps before it.
    pub(crate) held: Option<(u64, usize)>,
    /// With `--times`: whether a drag is going on.
    dragged: Option<bool>,
    pub(crate) trials: crate::faults::Trials,
    /// What the thread had computed at the end of the last frame.
    computed: Option<std::time::Duration>,
}

impl App {
    fn open(ctx: &egui::Context, options: Options, registry: Registry, mut windows: Windows, kept: Before) -> App {
        let Before { folder, kept, workspaces, view } = kept;
        let shared = folder.is_some();
        theme::egui_style(ctx);
        let mut root = theme::dress(RootEnv::default());
        if let Some(dark) = options.dark {
            root.mode = if dark { ModeChoice::Dark } else { ModeChoice::Light };
        }
        let fixed_mode = options.dark.is_some();
        let first = Window::new(windows.number(), None, &registry, &workspaces);
        windows.order.push(first.id);
        let mut session = Session::new();
        session.report_font_changes();
        session.open_no_dialogs();
        let (services, problem) = Services::open(&mut session, folder.as_deref(), ctx);
        let agents_folder = folder.clone();
        session.always_keep_versions();
        session.set_all_window_commands(keys::all());
        registry.begin.iter().for_each(|begin| begin(&session));
        let wake = ctx.clone();
        let found = registry.look_out.and_then(|look| look(&mut session, Box::new(move || wake.request_repaint())));
        let files = Files::new(ctx);
        let catalogs = Arc::new(tongue::catalogs(options.catalogs));
        tongue::offer(tongue::languages(&catalogs));
        let mut app = App {
            session,
            window: first,
            beside: Vec::new(),
            windows,
            registry,
            letters: Letters::default(),
            desks: HashMap::new(),
            root,
            input: keys::input(),
            tools_work: None,
            own_keys: keys::Own::default(),
            key_rows: Vec::new(),
            keys_down: Vec::new(),
            control: None,
            agents: None,
            native: None,
            stand_in: None,
            ctx: ctx.clone(),
            tried: options.control.is_some(),
            themes: ThemeChoice::open(ctx, shared),
            host: files.host(Arc::clone(&catalogs)),
            catalogs,
            language: None,
            language_at: None,
            files,
            asking: Vec::new(),
            closing: None,
            losing: None,
            saves: crate::saving::Saves::default(),
            works: crate::working::Works::default(),
            aside: None,
            openings: crate::opening::Openings::default(),
            gone: false,
            finishing: None,
            finished: false,
            notices: Vec::new(),
            recent: Recent::new(folder.as_deref(), view),
            services,
            workspaces,
            kept,
            changes: 0,
            fixed_mode,
            resized: 0,
            labels_at: None,
            scrubbed: None,
            held: None,
            dragged: options.times.then_some(false),
            trials: crate::faults::Trials::default(),
            computed: None,
            found,
        };
        app.window.say = problem;
        app.take_language();
        app.agents = Some(Agents::new(agents_folder, ctx));
        app.control = options.control.and_then(|(port, token)| Control::listen(port, token, ctx));
        if let Some(file) = options.file {
            app.open_file(&file);
            app.asked_for_font();
        } else if app.session.settings().get_bool(glyphcraft_host::launch::SHOW_AT_LAUNCH) == Some(false) && app.session.documents().is_empty() {
            // Without the Start Window a new font stands there.
            app.open_with("file.new", &json!({}));
        }
        app.settle();
        menus::refresh(&mut app);
        app.native = native::install(&app.window.menu_shown, ctx);
        if options.bare_root && app.control.is_some() && app.native.is_none() {
            let bar = native::StandIn::default();
            app.native = Some(craft::menu::NativeMenu::new(Box::new(bar.clone())));
            app.stand_in = Some(bar);
        }
        app
    }

    /// An app with nothing in it and nothing drawn, which keeps nothing.
    #[cfg(test)]
    pub(crate) fn for_test() -> App {
        let (kept, workspaces, view) = Kept::open(None);
        let windows = Windows::new(false, egui::vec2(1440.0, 900.0));
        App::open(&egui::Context::default(), Options::default(), Registry::default(), windows, Before { folder: None, kept, workspaces, view })
    }

    /// The tabs of the font of the window in hand.
    pub(crate) fn desk(&mut self) -> &mut Desk {
        let step = self.font_step();
        let first = self.doc().and_then(|doc| doc.font.masters.first()).map(|master| master.id.clone());
        let desk = self.desks.entry(self.window.font.unwrap_or(0)).or_default();
        desk.stamp(step);
        if desk.hidden != self.session.hidden_shapes {
            desk.hidden.clone_from(&self.session.hidden_shapes);
        }
        desk.first_master = first;
        desk
    }

    /// What shows a person the work of an agent; `None` in an app nobody watches.
    pub(crate) fn watch(&self) -> Option<&watching::Watch> {
        self.control.as_ref()?.watch.as_ref()
    }

    pub(crate) fn desk_now(&self) -> Option<&Desk> {
        self.desks.get(&self.window.font?)
    }

    /// What a part may read, for a look only: what `with` asks for is not carried out.
    pub(crate) fn read<R>(&self, with: impl FnOnce(&Cx<'_>) -> R) -> R {
        let none = Desk::default();
        with(&Cx::new(self.doc(), self.desk_now().unwrap_or(&none), &self.window.stand, &self.letters, &std::cell::RefCell::default(), dialog::given))
    }

    /// Runs `with` on what a part may read, then carries out what it asked for.
    pub(crate) fn with_cx<R>(&mut self, with: impl FnOnce(&Cx<'_>) -> R) -> R {
        let asks = std::cell::RefCell::default();
        self.desk();
        let none = Desk::default();
        let result = with(&Cx::new(self.doc(), self.desk_now().unwrap_or(&none), &self.window.stand, &self.letters, &asks, dialog::given));
        self.carry_out(asks.into_inner());
        result
    }

    /// What the engine made of the fonts since the last call: tabs and selections follow renamed glyphs, and let go of those
    /// that left the font.
    pub(crate) fn follow_changes(&mut self) {
        let mut others: HashMap<u64, Others> = HashMap::new();
        for change in self.session.take_font_changes() {
            if matches!(change.kind, ChangeKind::Preview | ChangeKind::Cancel) {
                continue;
            }
            self.changes = self.changes.wrapping_add(1);
            self.window.stand.refused = None;
            if !Arc::ptr_eq(change.before.glyphs.names(), change.after.glyphs.names()) {
                if let Some(desk) = self.desks.get_mut(&change.document) {
                    desk.note_there(|name| change.before.glyph(name).is_some());
                }
                let other = others.entry(change.document).or_insert_with(|| Others::of(&change.after));
                other.font = Arc::clone(&change.after);
                other.undone |= change.kind == ChangeKind::Undo;
                other.back |= matches!(change.kind, ChangeKind::Undo | ChangeKind::Redo);
                other.renamed.extend(change.renames.iter().map(|renamed| renamed.to.to_string()));
            }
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
        // Only after every change: a glyph that one takes away can come back with the next.
        for (font, other) in others {
            self.let_go(font, &other);
        }
        self.look_at_open();
    }

    /// Closes the tabs of `font` whose glyphs are all gone, and lets every window of it select only glyphs the font has.
    fn let_go(&mut self, font: u64, other: &Others) {
        let has = |name: &str| other.font.glyph(name).is_some();
        // A glyph that got the name of one that is gone is not that one.
        let back = |name: &str| other.back && has(name) && !other.renamed.contains(name);
        let closed = self.desks.get_mut(&font).map(|desk| desk.let_go(has, other.undone)).unwrap_or_default();
        if let Some(desk) = self.desks.get_mut(&font) {
            desk.look(has);
        }
        for window in std::iter::once(&mut self.window).chain(&mut self.beside).filter(|window| window.font == Some(font)) {
            for (id, next) in &closed {
                if window.stand.front == Front::Tab(*id) {
                    window.stand.front = *next;
                }
            }
            window.stand.picked.keep(has, back);
        }
        if !closed.is_empty() {
            self.ctx.request_repaint();
        }
    }

    /// Another letter can be open, and other glyphs selected, without a change of the font.
    fn look_at_open(&mut self) {
        let Some(doc) = self.session.documents().iter().find(|doc| Some(doc.id) == self.window.font) else { return };
        let has = |name: &str| doc.font.glyph(name).is_some();
        if let Some(desk) = self.desks.get_mut(&doc.id) {
            desk.look(has);
        }
        if !self.window.stand.picked.is_checked() {
            self.window.stand.picked.keep(has, |_| false);
        }
    }

    /// 12.2.3: the language of every window as the setting says, else that of the computer. What is kept is English, so nothing but
    /// the drawing changes.
    fn take_language(&mut self) {
        let now = self.session.settings().revision();
        if self.language_at.replace(now) == Some(now) {
            return;
        }
        let lang = tongue::chosen(&self.catalogs, self.session.settings());
        if self.language.replace(lang) == Some(lang) {
            return;
        }
        tongue::write_numbers(&self.catalogs, lang);
        let speaks = Tongue::of(Arc::clone(&self.catalogs), lang);
        let direction = if speaks.from_right() { Direction::Rtl } else { Direction::Ltr };
        tongue::set(speaks);
        way::set(direction);
        self.root.direction = direction;
        self.host = Arc::new(self.host.with_lang(lang));
        self.resized = RESIZED;
    }

    /// 12.2.10 and 12.2.13: contrast, size, motion and density of the window as the settings say, else as the computer does.
    fn take_ease(&mut self) {
        let on = |id: &str| self.session.settings().get_bool(id) == Some(true);
        let contrast = if on("appearance.highContrast") { ContrastChoice::High } else { ContrastChoice::System };
        let motion = if on("appearance.lessMotion") { MotionChoice::Reduced } else { MotionChoice::System };
        let scale = match self.session.settings().get("appearance.textSize").ok().as_ref().and_then(Value::as_str) {
            Some("large") => Scale::new(1.15),
            Some("larger") => Scale::new(1.3),
            _ => Scale::new(1.0),
        };
        let density = match self.session.settings().get("appearance.density").ok().as_ref().and_then(Value::as_str) {
            Some("comfortable") => Size::Comfortable,
            _ => Size::Compact,
        };
        set_density(density);
        if self.root.density != density {
            self.panels_follow_density();
        }
        if (self.root.contrast, self.root.motion, self.root.scale, self.root.density) != (contrast, motion, scale, density) {
            (self.root.contrast, self.root.motion, self.root.scale, self.root.density) = (contrast, motion, scale, density);
            self.resized = RESIZED;
        }
        if let Some(left) = self.resized.checked_sub(1) {
            self.resized = left;
            theme::settle(&mut self.root, left);
            self.ctx.request_repaint();
            for window in self.ctx.input(|input| input.raw.viewports.keys().copied().collect::<Vec<_>>()) {
                self.ctx.request_repaint_of(window);
            }
        }
    }

    /// What the color labels of glyphs are called, for the menus and filters.
    fn take_labels(&mut self) {
        let now = self.session.settings().revision();
        if self.labels_at != Some(now) {
            self.labels_at = Some(now);
            glyphcraft_kit::labels::set(&self.ctx, self.session.settings().label_names());
            self.ctx.request_repaint();
        }
    }

    /// 12.2.11: the accent the person chose; without one the theme's counts.
    fn accent(&self) -> Option<Color32> {
        let chosen = self.session.settings().stored().get("appearance.accent")?.as_str()?;
        Color32::from_hex(chosen).ok().map(|color| color.to_opaque())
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

    /// Does one thing, `name` in the report of a fault. What the window said before goes once the thing changes a font or has something to say itself.
    pub(crate) fn act(&mut self, name: &str, act: impl FnOnce(&mut App)) {
        let (said, changes, refused) = (std::mem::take(&mut self.window.say), self.changes, self.session.refused_away());
        let running = self.works.count() + self.saves.fonts().len();
        self.work_in_letter();
        self.step(name, act);
        self.follow_changes();
        self.note_steps();
        // A command works on the font: its message says so, and nothing else does.
        if self.session.refused_away() != refused {
            self.window.stand.refused = None;
            self.window.say = said;
            return self.show_work(self.window.font);
        }
        // What was said before a command or a save that runs on is not about that.
        if self.window.say.is_empty() && self.changes == changes && self.works.count() + self.saves.fonts().len() <= running {
            self.window.say = said;
        }
    }

    /// Carries out what was asked for while the icon of a number field is dragged: the changes of the font are shown as previews,
    /// each in place of the one before, and are one step of Undo at the end. A number that is back at its start changes nothing.
    pub(crate) fn carry_out_drag(&mut self, step: scrub::Step, asks: Vec<Ask>) {
        // What was typed is entered by the press that begins a drag, and comes before that gives a number: it is no part of the drag.
        if !step.gave && self.scrubbed.is_none() && self.held.is_none() {
            self.carry_out(asks);
        } else {
            self.carry_out_dragged(step, asks);
        }
        if step.back || step.over {
            self.end_held(step.back);
        }
        if (step.back || step.over) && self.scrubbed.take().is_some() && self.session.interaction().is_some() {
            self.act("the end of a drag on a number", |app| {
                let done = if step.back { app.session.cancel() } else { app.session.commit().map(|_| ()) };
                if let Err(e) = done {
                    app.window.say = plain(&e);
                }
            });
        }
    }

    fn carry_out_dragged(&mut self, step: scrub::Step, asks: Vec<Ask>) {
        let mut others = Vec::new();
        for ask in asks {
            let (field, command, params) = match ask {
                Ask::Run(command, params) if edits(command) => (None, command, params),
                Ask::Enter(field, command, params) if edits(command) => (Some(field), command, params),
                other => {
                    others.push(other);
                    continue;
                }
            };
            if !step.back {
                self.act(command, |app| app.show_dragged(field, command, &params));
            }
        }
        // Work changes the font at once, a step of Undo each time: they become one at the end.
        let changes = others.iter().any(|ask| matches!(ask, Ask::Work(_)));
        let busy = self.is_busy(self.window.font);
        if self.held.is_none() && changes && !busy && self.work_here() {
            self.held = self.window.font.map(|font| (font, self.session.undo_len()));
        }
        if !busy {
            return self.carry_out(others);
        }
        // A drag is no typing: what it asks of a font a command works on is refused.
        for ask in others {
            if matches!(ask, Ask::Typed(..)) {
                self.carry_out(vec![ask]);
            } else {
                self.act("a step of a drag", |app| app.carry_out_one(ask));
            }
        }
    }

    /// Makes one step of Undo of what a drag changed by work of its own, or none when it was given up.
    pub(crate) fn end_held(&mut self, back: bool) {
        let Some((font, before)) = self.held.take() else { return };
        if !self.in_front(font) {
            return;
        }
        let made = self.session.undo_len().saturating_sub(before);
        self.act("the end of a drag on a number", |app| {
            let done = match made {
                0 => Ok(()),
                _ if back => app.session.withdraw_newest_undo_steps(made),
                _ => app.session.fold_newest_undo_steps(made - 1),
            };
            if let Err(e) = done {
                app.window.say = plain(&e);
            }
        });
    }

    fn show_dragged(&mut self, field: Option<String>, command: &str, params: &Value) {
        if !self.work_here() {
            return;
        }
        let begun = match self.scrubbed {
            Some(_) => Ok(()),
            None => self.session.begin(engine::find_command(command).map_or(command, |spec| spec.label)),
        };
        let shown = begun.and_then(|()| {
            self.scrubbed = self.window.font;
            timed("engine: the change", || self.session.preview(command, params))
        });
        match (shown, field) {
            (Ok(answer), field) => {
                self.say_after(&answer);
                if field.is_some() {
                    self.window.stand.refused = None;
                }
            }
            (Err(e), Some(field)) => self.window.stand.refused = Some(Refused { field, words: plain(&e) }),
            (Err(e), None) => self.window.say = plain(&e),
        }
    }

    pub(crate) fn carry_out_one(&mut self, ask: Ask) {
        if matches!(ask, Ask::Live(_)) && self.is_busy(self.window.font) {
            return self.show_work(self.window.font);
        }
        // While a drag runs in the window of another font, a command would change that font.
        if matches!(ask, Ask::Live(_) | Ask::Work(_) | Ask::Typed(..) | Ask::Look(_) | Ask::Hand(_) | Ask::WorkThen(_)) && !self.work_here() {
            log::debug!("dropped a change: another font is being changed");
            return;
        }
        match ask {
            Ask::Run(command, params) => {
                let then = |app: &mut App, done: Result<Value, engine::EngineError>| match done {
                    Ok(answer) => app.say_after(&answer),
                    Err(e) => app.window.say = plain(&e),
                };
                if self.begin_many(command, &params, then) {
                    return;
                }
                match self.execute(command, &params) {
                    Ok(answer) => {
                        self.pick_made(&answer);
                        self.say_after(&answer);
                    }
                    Err(e) => self.window.say = e,
                }
            }
            Ask::Live(live) => {
                let done = match live {
                    Live::Begin(label) => self.session.begin(&label),
                    Live::Preview(command, params) => timed("engine: the change", || self.session.preview(&command, &params).map(|_| ())),
                    Live::Commit => self.session.commit().map(|_| ()),
                    Live::Cancel => self.session.cancel(),
                };
                if let Err(e) = done {
                    self.window.say = plain(&e);
                }
            }
            Ask::Heard => self.window.stand.refused = None,
            Ask::Row(row) => self.run_row(&row),
            Ask::Desk(change) => {
                let mut stand = self.window.stand.clone();
                change(self.desk(), &mut stand);
                self.window.stand = stand;
            }
            Ask::DeskOf(font, change) => {
                let mut windows = std::iter::once(&mut self.window).chain(&mut self.beside);
                if let Some(window) = windows.find(|window| window.font == Some(font)) {
                    change(self.desks.entry(font).or_default(), &mut window.stand);
                }
            }
            Ask::Work(work) | Ask::Typed(_, work) => self.work(|session, desk, stand| work.run(session, desk, stand)),
            Ask::Look(work) | Ask::Hand(work) => self.work(work),
            Ask::Pick(pick, then) => self.pick_for_part(pick, then),
            Ask::PickFiles(pick, then) => self.pick_files_for_part(pick, then),
            Ask::PickFolder(title, then) => self.pick_folder_for_part(title, then),
            Ask::Slow(slow) => self.begin_slow(slow),
            Ask::Aside(aside) => self.begin_aside(aside),
            Ask::Open(id) if self.keeps_shut(id) => self.show_work(self.window.font),
            Ask::Open(id) => {
                // A window that is open already comes forward.
                if let Some(at) = self.window.viewports.get(id).filter(|_| self.window.open.contains(&id)) {
                    self.ctx.send_viewport_cmd_to(*at, egui::ViewportCommand::Focus);
                }
                self.window.open(id);
            }
            Ask::Close(id) => self.close_part(id),
            Ask::Say(words) => self.window.say = words,
            Ask::SayWith(words, label, then) => {
                self.window.say.clone_from(&words);
                self.window.help = Some(Help { words, label, then });
            }
            Ask::Enter(field, command, params) => {
                self.window.stand.refused = match self.execute(command, &params) {
                    Ok(answer) => {
                        self.say_after(&answer);
                        None
                    }
                    Err(words) => Some(Refused { field, words }),
                };
            }
            Ask::WorkThen(work) => {
                self.work_then(work);
            }
            Ask::PickFolderThen(title, then) => self.pick_folder_then(title, then),
            Ask::OpenPage(address) => self.ctx.open_url(egui::OpenUrl::new_tab(address)),
            Ask::OpenFile(path) => {
                if let Err(e) = craft::platform::open::open_file(&path) {
                    self.window.say = e;
                }
            }
            Ask::ShowInFolder(path) => {
                if let Err(e) = craft::platform::open::reveal(&path) {
                    self.window.say = e;
                }
            }
        }
    }

    /// Does `work`, then what it gives. `false` when the engine refused a part of it because of a command that works on the font, or
    /// work that is done again later because of a drag or a preview: nothing follows then.
    pub(crate) fn work_then(&mut self, work: Box<dyn Again<Next>>) -> bool {
        let (refused, held) = (self.session.refused_away(), self.session.refused_held());
        let desk = self.desks.entry(self.window.font.unwrap_or(0)).or_default();
        let then = work.run(&mut self.session, desk, &mut self.window.stand);
        self.note_opened(self.window.font);
        self.follow_changes();
        let held = self.window.stand.comes_again && self.session.refused_held() != held;
        let done = self.session.refused_away() == refused && !held;
        if done {
            self.with_cx(then);
        }
        done
    }

    fn work(&mut self, work: impl FnOnce(&mut Session, &mut Desk, &mut Stand) -> Option<String>) {
        let desk = self.desks.entry(self.window.font.unwrap_or(0)).or_default();
        if let Some(words) = work(&mut self.session, desk, &mut self.window.stand) {
            self.window.say = words;
        }
        self.note_opened(self.window.font);
    }

    /// The canvas selects the width point that a command made or moved to another segment.
    fn pick_made(&mut self, answer: &glyphcraft_kit::Value) {
        let at = |k: usize| answer.get("widthPoint")?.get(k)?.as_u64().and_then(|n| usize::try_from(n).ok());
        if let (Some(shape), Some(node), Some(index)) = (at(0), at(1), at(2)) {
            self.window.stand.width_point_made = Some((shape, node, index));
        }
    }

    /// Says at the foot of the window what a command left out or did beside what one sees.
    pub(crate) fn say_after(&mut self, answer: &glyphcraft_kit::Value) {
        let font = self.session.font().ok();
        if let Some(words) = glyphcraft_kit::message::after(answer, font) {
            self.window.say = words;
        }
    }

    /// Runs the row `id` that a person chose, in a menu or by its key. A part that asks for a row goes past this: its dialog may
    /// be closing.
    pub(crate) fn choose_row(&mut self, id: &str) {
        if rows::behind_dialog(self, id) {
            rows::BEHIND_DIALOG.clone_into(&mut self.window.say);
            return;
        }
        self.run_row(id);
    }

    /// Runs a menu row: what the app registered for it, else what the shell does itself, else the panel, window or dialog
    /// it is named after.
    pub(crate) fn run_row(&mut self, id: &str) {
        if self.window.font.is_none() && !rows::without_font(id) {
            return;
        }
        // A question is answered before anything else: a window opened over it would cover it.
        if !rows::CLIP.contains(&id) && self.show_question() {
            return;
        }
        if rows::changes_font(self, id) {
            return self.show_work(self.window.font);
        }
        if let Some(words) = self.read(|cx| not_behind(cx, id)) {
            words.clone_into(&mut self.window.say);
            return;
        }
        if let Some(surface) = id.strip_prefix(rows::OPEN_PART).and_then(list::surface) {
            self.window.open(surface.id);
        } else if let Some(at) = id.strip_prefix(rows::OPEN_RECENT).and_then(|at| at.parse::<usize>().ok()) {
            if let Some(path) = self.recent.files.get(at).map(|file| file.path.clone()) {
                self.open_recent(&path);
            }
        } else if let Some(at) = id.strip_prefix(rows::OPEN_FONT).and_then(|at| at.parse::<usize>().ok()) {
            let font = self.session.documents().get(at).map(|doc| doc.id);
            if let Some(window) = font.and_then(|font| self.window_of(font)) {
                self.bring(window);
            }
        } else if let Some(at) = id.strip_prefix(rows::OWN_WORKSPACE).and_then(|at| at.parse().ok()) {
            self.choose_own_workspace(at);
        } else if let Some(at) = id.strip_prefix(rows::DELETE_OWN).and_then(|at| at.parse().ok()) {
            self.ask_delete_workspace(at);
        } else if let Some(at) = id.strip_prefix(rows::MASTER).and_then(|at| at.parse::<usize>().ok()) {
            self.with_cx(|cx| {
                if let Some(master) = cx.doc().and_then(|doc| doc.font.masters.get(at.checked_sub(1)?)) {
                    let id = master.id.clone();
                    cx.desk(move |desk, stand| desk.show_master(stand, &id));
                }
            });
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
            if self.keeps_shut(surface.id) {
                return self.show_work(self.window.font);
            }
            self.window.open(surface.id);
        }
    }

    /// The key of an open Glyph Info puts the cursor into it; its row in the menu closes it. Gives whether it was that key.
    pub(crate) fn cursor_by_key(&mut self, row: &str) -> bool {
        let ours = row == rows::GLYPH_INFO && self.window.shows(dock::GLYPH_INFO);
        if ours {
            self.window.put_cursor(dock::GLYPH_INFO);
            self.ctx.request_repaint();
        }
        ours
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
            let row = keys::row(&fired.command.id);
            let row = if fired.source == FireSource::Key { self.row_of_key(row) } else { Some(row) };
            let Some(row) = row else { continue };
            if matches!(row, rows::CUT | rows::COPY)
                && self.window.list_has_keys
                && let Some(at) = self.window.viewport
            {
                self.clip_to(at, row, None);
                continue;
            }
            // The field has done it already.
            let at = self.apart().or(self.window.viewport);
            if fired.source == FireSource::Key && rows::OF_FIELDS.contains(&row) && at.is_some_and(|at| self.window.fields.contains(&at)) {
                continue;
            }
            if fired.source == FireSource::Key && self.cursor_by_key(row) {
                continue;
            }
            self.act(row, |app| app.choose_row(row));
        }
    }
}

impl ShellApp for App {
    fn frame_input(&mut self) -> FrameInput {
        if let Some(native) = &mut self.native {
            native.poll(&self.ctx);
        }
        self.take_tools();
        // The name of the field would lie over the numbers while its icon is dragged, and a hint over a message.
        let hints = !scrub::goes_on(&self.ctx) && !glyphcraft_kit::message::shows(&self.ctx);
        let mut input = FrameInput::new(self.root.clone().tooltips(hints));
        input.host = Some(Arc::clone(&self.host));
        let accent = self.accent();
        self.themes.frame(&self.ctx, self.session.settings_mut(), accent, &mut input);
        if glyphcraft_kit::part::all_keys_taken() {
            return input;
        }
        input.commands(self.input.clone())
    }

    fn output(&mut self, mut output: FrameOutput) {
        self.themes.take_dropped(&mut output);
        self.whole("the keys", |app| {
            let mut fired = std::mem::take(&mut app.key_rows);
            fired.extend(output.fired);
            app.take_fired(fired);
        });
    }

    fn logic(&mut self, ctx: &egui::Context) {
        self.whole("the time between two frames", |app| app.between(ctx));
    }

    fn tick(&mut self, _: std::time::Instant) -> Option<std::time::Instant> {
        self.whole("the services", App::serve)
    }

    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.whole("drawing the window", |app| {
            app.fail_whole();
            timed("frame", || app.show_windows(ui));
            app.finish_fields();
        });
        self.log_times(&ctx);
        if let Some(control) = &mut self.control {
            control.after_ui(&ctx);
        }
        if let Some(agents) = &mut self.agents {
            agents.after_ui(&ctx);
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

    fn opened(&mut self, ctx: &egui::Context, requests: Vec<craft::platform::open::Intake>) {
        if requests.iter().any(|request| matches!(request, craft::platform::open::Intake::Quit)) {
            self.leave(Then::Quit);
        }
        // A font dropped on a letter goes behind it, and the canvas takes it.
        let claimed = files_in::claimed(ctx);
        for request in &requests {
            let dropped = matches!(request, craft::platform::open::Intake::Dropped { .. });
            for path in menus::files_of(request).into_iter().filter(|path| !(dropped && claimed && files_in::is_font(path))) {
                self.file_command(self.whose(), "file.open", json!({ "path": path }));
                self.asked_for_font();
            }
        }
    }
}

impl App {
    /// What is done while nothing is drawn.
    fn between(&mut self, ctx: &egui::Context) {
        if self.gone {
            self.end();
        }
        self.take_mode();
        self.take_language();
        self.take_ease();
        self.take_labels();
        self.themes.take_asked(ctx, self.session.settings_mut());
        self.take_keys();
        self.take_picked();
        self.take_found();
        self.end_asides();
        self.end_openings();
        self.end_works();
        self.end_saves();
        self.reopen_next();
        self.settle();
        if let Some(mut control) = self.control.take() {
            control.answer(self, ctx);
            self.control = Some(control);
        }
        if let Some(mut agents) = self.agents.take() {
            agents.serve(self, ctx);
            self.agents = Some(agents);
        }
        timed("menu bar of a Mac", || native::update(self, ctx));
    }

    /// Opens the dialog of what was looked for at the start, once it is found.
    fn take_found(&mut self) {
        let Some(found) = &self.found else { return };
        match found.try_recv() {
            Ok(id) => {
                self.window.open(id);
                self.found = None;
                self.ctx.request_repaint();
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.found = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    /// With `--times`: after a drag, how long its frames took.
    fn log_times(&mut self, ctx: &egui::Context) {
        let Some(before) = self.dragged else { return };
        let now = ctx.input(|input| input.pointer.is_decidedly_dragging());
        self.dragged = Some(now);
        if before == now {
            return;
        }
        let ms = |runs: &[std::time::Duration]| times::spread(runs).map(|took| format!("{:.1}", took.as_secs_f64() * 1000.0)).join(" / ");
        // At the start of a drag this only forgets what came before it.
        for (name, runs) in times::take().into_iter().filter(|(name, _)| before && name.starts_with("frame")) {
            log::info!(
                "{name}: {} times, ms in the middle / 5 % longer / longest: {}, computing {}",
                runs.clock.len(),
                ms(&runs.clock),
                ms(&runs.own)
            );
        }
    }
}

impl WindowApp for App {
    fn raw_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        glyphcraft_kit::field::tab(ctx, raw);
    }

    fn frame_ended(&mut self, window: &eframe::Frame) {
        // The thread's own time from the end of one frame to the end of the next: everything the app does for a frame.
        let now = computed();
        let own = now.zip(self.computed).map(|(now, before)| now.saturating_sub(before));
        self.computed = now;
        if let Some(all) = window.info().cpu_usage {
            note("frame with its drawing", std::time::Duration::from_secs_f32(all.max(0.0)), own);
        }
        // Without a root window there is no window to hand over.
        self.files.panels.pump(Some(window).filter(|_| !self.windows.rootless));
    }
}

/// What the parts asked for while they were drawn, and the step of a drag on a number.
#[must_use]
pub(crate) struct Drawing {
    asks: Vec<Ask>,
    step: Option<scrub::Step>,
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

/// What stays light while the app is dark, and the colors of the drawing area, light and dark.
#[derive(Clone, Copy)]
pub(crate) struct Lit {
    pub letter: bool,
    pub glyphs: bool,
    pub page: [Page; 2],
}

/// 12.2.4: the colors and the size of nodes that a person chose.
fn page_colors(settings: &UserSettings) -> [Page; 2] {
    let nodes = match settings.get("appearance.handleSize").ok().as_ref().and_then(Value::as_str) {
        Some("small") => 0.8,
        Some("large") => 1.35,
        _ => 1.0,
    };
    [("light", LIGHT), ("dark", DARK)].map(|(mode, own)| {
        let color = |item: &str, own: Color32| {
            let value = settings.get(&format!("appearance.color.{item}.{mode}")).ok();
            value.as_ref().and_then(Value::as_str).and_then(|hex| Color32::from_hex(hex).ok()).unwrap_or(own)
        };
        Page {
            paper: color("canvas", own.paper),
            closer: color("kerningNegative", own.side),
            wider: color("kerningPositive", own.wider),
            drawn: Drawn {
                corner: color("cornerNodes", own.drawn.corner),
                smooth: color("smoothNodes", own.drawn.smooth),
                outline: color("foregroundStroke", own.drawn.outline),
                height: color("metricLines", own.drawn.height),
                zone: color("alignmentZones", own.drawn.zone),
                background: color("backgroundStroke", own.drawn.background),
                layers: color("otherLayersStroke", own.drawn.layers),
                fill: color("letterFill", own.drawn.fill),
                grid: color("grid", own.drawn.grid),
                square: color("characterSquare", own.drawn.square),
                guide: color("localGuides", own.drawn.guide),
                font_guide: color("globalGuides", own.drawn.font_guide),
                nodes,
            },
        }
    })
}

impl App {
    /// Draws with the window's own parts at hand, then carries out what they asked for.
    pub(crate) fn draw(&mut self, draw: impl FnOnce(Split<'_>)) {
        let drawn = self.only_draw(draw);
        self.after_draw(drawn);
    }

    /// The first half of [`App::draw`], for what is drawn inside something else that has to be finished first.
    pub(crate) fn only_draw(&mut self, draw: impl FnOnce(Split<'_>)) -> Drawing {
        let asks = std::cell::RefCell::default();
        scrub::wait_for_typed(self.window.typing.lately > 0 || !self.window.typing.at.is_empty());
        let mut stand = self.window.stand.clone();
        stand.preview_out = self.window.open.contains(&surfaces::PREVIEW);
        stand.panels = [dock::DIMENSIONS].into_iter().filter(|panel| self.window.shows(*panel)).map(|panel| panel.0).collect();
        let stand: Arc<Stand> = Arc::new(stand);
        let font = self.window.font;
        let desk = self.desks.entry(font.unwrap_or(0)).or_default();
        let doc = self.session.documents().iter().find(|doc| Some(doc.id) == font);
        let light = |id: &str| self.session.settings().get_bool(id) == Some(true);
        let lit = Lit {
            letter: light("appearance.alwaysLightModeEditView"),
            glyphs: light("appearance.alwaysLightModeFontView"),
            page: page_colors(self.session.settings()),
        };
        let cx = Cx::new(doc, desk, &stand, &self.letters, &asks, dialog::given);
        let live = self.session.interaction().is_some();
        draw(Split { window: &mut self.window, registry: &self.registry, cx, lit, live });
        let asks = asks.into_inner();
        // A field that went away while it was dragged leaves its change: it is kept.
        let left = || self.scrubbed.is_some() && self.scrubbed == font && scrub::lost(&self.ctx);
        if self.scrubbed.is_some() {
            self.ctx.request_repaint();
        }
        let step = scrub::take().or_else(|| left().then_some(scrub::Step { back: false, over: true, gave: false }));
        Drawing { asks, step }
    }

    pub(crate) fn after_draw(&mut self, Drawing { asks, step }: Drawing) {
        match step {
            Some(step) => self.carry_out_drag(step, asks),
            None => {
                self.carry_out(asks);
                // The field went away with its window.
                if self.held.is_some() && scrub::lost(&self.ctx) {
                    self.end_held(false);
                }
                // A number on the canvas that is dragged shows its change by itself. If the canvas goes away, the change is kept as
                // that of a field is.
                if self.session.interaction().is_none() {
                    self.scrubbed = None;
                } else if scrub::goes_on(&self.ctx) {
                    self.scrubbed = self.window.font;
                }
            }
        }
        self.follow_up();
        self.after_faults();
    }

    /// [`Registry::follow`], for the window in hand.
    fn follow_up(&mut self) {
        let Some(follow) = self.registry.follow.filter(|_| !self.is_busy(self.window.font)) else { return };
        self.work_in_letter();
        self.step("following up a change", |app| {
            let desk = app.desks.entry(app.window.font.unwrap_or(0)).or_default();
            if let Some(words) = follow(&mut app.session, desk, &mut app.window.stand) {
                app.window.say = words;
            }
            app.follow_changes();
        });
    }
}
