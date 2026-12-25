//! The app with floating panels in OS windows of their own, over a stand-in for the window system.
//!
//! [`NativeApp`] runs the real app as [`TestApp`](super::TestApp) does, on a context that opens OS viewports (not
//! embedded). The main window reports its place on the desktop, as under X11, so the dock opens floating panels as
//! OS windows. A renderer like eframe's runs each window's pass nested inside the main window's, at the place its
//! builder asks for, and keeps what the window was told: its level, its commands, its cursor and its AccessKit tree.
//! A focus command moves the keyboard focus to its window, which the next passes report.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use craft::behavior::{Monitor, MonitorKey};
use craft::ui::runtime::frame::{set_input, take_output};
use craft::ui::shell::app::ShellApp;
use craft::ui::testing::access::{AccessTree, tree_of};
use craft::ui::testing::{Frames, install_spec};
use craft::ui::{InstallSpec, install};
use craft::window::restore::Store;
use craft::window::system::ListingWindows;
use egui::{Context, CursorIcon, Event, Pos2, Rect, Shape, ViewportCommand, ViewportId, ViewportInfo, WindowLevel};
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use crate::app::{APP, GlyphCraftApp};

/// The main window, at the desktop's origin.
const MAIN: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1280.0, 800.0));
/// Seconds between two frames.
const FRAME_SECONDS: f64 = 1.0 / 60.0;

/// An OS window other than the main one, as the stand-in keeps it.
pub struct Window {
    pub id: ViewportId,
    /// Where the window is on the desktop.
    pub place: Rect,
    /// The level its builder asked for last.
    pub level: Option<WindowLevel>,
    /// The cursor its last pass asked for.
    pub cursor: CursorIcon,
    /// The AccessKit tree of its last pass.
    pub tree: Option<AccessTree>,
    /// What egui painted over the window about ids used twice in a pass, since the window opened.
    pub clashes: Vec<String>,
    /// The events its next pass gets.
    events: Vec<Event>,
    /// The system was told to close it: its next pass hears of it.
    closing: bool,
    /// Whether it ran a pass in the running frame; a window that ran none has closed.
    ran: bool,
}

#[derive(Default)]
struct System {
    windows: Vec<Window>,
    /// The events the main window's next pass gets.
    main: Vec<Event>,
    /// The commands every pass sent to a window since the last [`NativeApp::take_commands`].
    commands: Vec<(ViewportId, ViewportCommand)>,
    /// The window other than the main one that has the keyboard focus; `None`: the main window has it.
    focused: Option<ViewportId>,
    /// Another app has the keyboard, and no window of this one ([`NativeApp::leave`]).
    away: bool,
    time: f64,
    /// Windows move and take sizes as they are told ([`NativeApp::on_a_screen`]).
    moves: bool,
    /// The keyboard goes only where [`NativeApp::focus`] sends it, and to no window by a command.
    slow: bool,
}

thread_local! {
    static SYSTEM: RefCell<System> = RefCell::new(System::default());
}

/// Every window the system knows, with its facts, as an integration lists them in each pass's input.
fn viewports() -> egui::ViewportIdMap<ViewportInfo> {
    let mut all = egui::ViewportIdMap::default();
    let (focused, away) = SYSTEM.with(|system| (system.borrow().focused, system.borrow().away));
    let main = ViewportInfo {
        inner_rect: Some(MAIN),
        outer_rect: Some(MAIN),
        focused: Some(focused.is_none() && !away),
        native_pixels_per_point: Some(1.0),
        ..ViewportInfo::default()
    };
    all.insert(ViewportId::ROOT, main);
    SYSTEM.with(|system| {
        for window in &system.borrow().windows {
            let info = ViewportInfo {
                parent: Some(ViewportId::ROOT),
                inner_rect: Some(window.place),
                outer_rect: Some(window.place),
                focused: Some(focused == Some(window.id) && !away),
                native_pixels_per_point: Some(1.0),
                events: if window.closing { vec![egui::ViewportEvent::Close] } else { Vec::new() },
                ..ViewportInfo::default()
            };
            all.insert(window.id, info);
        }
    });
    all
}

fn keep_commands(output: &egui::FullOutput) {
    SYSTEM.with(|system| {
        let mut system = system.borrow_mut();
        for (id, viewport) in &output.viewport_output {
            if !system.slow && viewport.commands.iter().any(|command| matches!(command, ViewportCommand::Focus)) {
                system.focused = (*id != ViewportId::ROOT).then_some(*id);
            }
            if viewport.commands.iter().any(|command| matches!(command, ViewportCommand::Close))
                && let Some(window) = system.windows.iter_mut().find(|window| window.id == *id)
            {
                window.closing = true;
            }
            if system.moves
                && let Some(window) = system.windows.iter_mut().find(|window| window.id == *id)
            {
                for command in &viewport.commands {
                    match command {
                        ViewportCommand::OuterPosition(at) => window.place = Rect::from_min_size(*at, window.place.size()),
                        ViewportCommand::InnerSize(size) => window.place = Rect::from_min_size(window.place.min, *size),
                        _ => {}
                    }
                }
            }
            system.commands.extend(viewport.commands.iter().map(|command| (*id, command.clone())));
        }
    });
}

/// The warnings of egui in `shape` that an id was used twice (`Context::check_for_id_clash`).
fn note_clashes(shape: &Shape, into: &mut Vec<String>) {
    match shape {
        Shape::Text(text) if text.galley.text().contains(" use of ") && text.galley.text().contains(" ID ") => {
            into.push(text.galley.text().to_string());
        }
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| note_clashes(shape, into)),
        _ => {}
    }
}

/// A renderer like eframe's: the window opens at its builder's place, and its pass runs nested in its parent's.
fn render_window(ctx: &Context, viewport: egui::ImmediateViewport<'_>) {
    let id = viewport.ids.this;
    let builder = viewport.builder;
    let (place, events, time, focused) = SYSTEM.with(|system| {
        let mut system = system.borrow_mut();
        let time = system.time;
        let index = match system.windows.iter().position(|window| window.id == id) {
            Some(index) => index,
            None => {
                let place = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 300.0));
                let window = Window {
                    id,
                    place,
                    level: None,
                    cursor: CursorIcon::Default,
                    tree: None,
                    clashes: Vec::new(),
                    events: Vec::new(),
                    closing: false,
                    ran: false,
                };
                system.windows.push(window);
                system.windows.len() - 1
            }
        };
        let window = &mut system.windows[index];
        if let Some(at) = builder.position {
            window.place = Rect::from_min_size(at, window.place.size());
        }
        if let Some(size) = builder.inner_size {
            window.place = Rect::from_min_size(window.place.min, size);
        }
        window.level = builder.window_level.or(window.level);
        window.ran = true;
        let place = window.place;
        let events = std::mem::take(&mut window.events);
        (place, events, time, system.focused == Some(id) && !system.away)
    });
    let input = egui::RawInput {
        viewport_id: id,
        viewports: viewports(),
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, place.size())),
        time: Some(time),
        focused,
        events,
        ..egui::RawInput::default()
    };
    SYSTEM.with(|system| {
        if let Some(window) = system.borrow_mut().windows.iter_mut().find(|window| window.id == id) {
            window.closing = false;
        }
    });
    let mut show = viewport.viewport_ui_cb;
    let mut output = ctx.run_ui(input, |ui| show(ui));
    output.textures_delta.clear();
    keep_commands(&output);
    let mut clashes = Vec::new();
    for clipped in &output.shapes {
        note_clashes(&clipped.shape, &mut clashes);
    }
    let tree = tree_of(&mut output);
    SYSTEM.with(|system| {
        if let Some(window) = system.borrow_mut().windows.iter_mut().find(|window| window.id == id) {
            window.cursor = output.platform_output.cursor_icon;
            window.tree = Some(tree);
            window.clashes.append(&mut clashes);
        }
    });
}

/// The app and the context its frames run on.
pub struct NativeApp {
    pub app: GlyphCraftApp,
    pub ctx: Context,
}

impl Default for NativeApp {
    fn default() -> Self {
        NativeApp::new()
    }
}

impl NativeApp {
    /// The app over a new font with one Edit View tab showing, after its first frames.
    pub fn new() -> NativeApp {
        NativeApp::with(install_spec(), false, false)
    }

    /// As [`Self::new`], on a screen the main window fills, whose size the app is told. Windows go where commands send them.
    pub fn on_a_screen() -> NativeApp {
        let mut spec = install_spec();
        spec.window_system = Arc::new(ListingWindows::new(|| {
            let size = [MAIN.width() as u32, MAIN.height() as u32];
            Some(vec![Monitor::new(MonitorKey::new("screen", size), [0, 0], size, 1.0)])
        }));
        NativeApp::with(spec, true, false)
    }

    /// As [`Self::places`], with the gate that keeps typed keys for the field they are meant for before the input of every
    /// window, as in the desktop app. A new window has no keyboard until [`Self::focus`] gives it.
    pub fn gated() -> NativeApp {
        NativeApp::with(install_spec(), false, true).with_places()
    }

    fn with(spec: InstallSpec, moves: bool, gate: bool) -> NativeApp {
        SYSTEM.with(|system| *system.borrow_mut() = System { moves, slow: gate, ..System::default() });
        let ctx = Frames::uninstalled().ctx;
        if gate {
            ctx.add_plugin(craft_ext::ui::runtime::keys::gate::KeyGate::default());
        }
        ctx.add_plugin(craft_ext::ui::runtime::hints::WindowHints::default());
        // Where windows were left is kept for the run, as the desktop app keeps it in a file.
        let places = Arc::new(Mutex::new(Store::in_memory()));
        assert!(install(&ctx, spec.placement(Arc::clone(&places))).is_ok());
        crate::dialogs::windows::keep_places(&ctx, places);
        ctx.set_embed_viewports(false);
        Context::set_immediate_viewport_renderer(render_window);
        let app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(craft::host::Host::builder(APP).build()));
        let mut native = NativeApp { app, ctx };
        native.frames(3);
        native
    }

    /// As [`Self::new`], in the window with places.
    pub fn places() -> NativeApp {
        NativeApp::new().with_places()
    }

    fn with_places(self) -> NativeApp {
        let mut native = self;
        native.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
        native.frames(3);
        native
    }

    /// One frame as the desktop app runs it: `logic`, the main window's pass (the other windows' passes run inside
    /// it), and the commands the frame fired into `output`.
    pub fn frame(&mut self) {
        let ctx = self.ctx.clone();
        self.app.logic(&ctx);
        let mut input = self.app.frame_input();
        input.root.sizes = crate::places::theme::sizes(false, true);
        input.root.tooltips = true;
        set_input(&ctx, input);
        let (time, focused, events) = SYSTEM.with(|system| {
            let mut system = system.borrow_mut();
            system.time += FRAME_SECONDS;
            system.windows.iter_mut().for_each(|window| window.ran = false);
            (system.time, system.focused.is_none() && !system.away, std::mem::take(&mut system.main))
        });
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, MAIN.size())),
            time: Some(time),
            focused,
            events,
            viewports: viewports(),
            ..egui::RawInput::default()
        };
        let app = &mut self.app;
        let mut output = ctx.run_ui(input, |ui| app.ui(ui));
        output.textures_delta.clear();
        keep_commands(&output);
        SYSTEM.with(|system| {
            let mut system = system.borrow_mut();
            system.windows.retain(|window| window.ran);
            if system.focused.is_some_and(|id| !system.windows.iter().any(|window| window.id == id)) {
                system.focused = None;
            }
        });
        self.app.output(take_output(&ctx));
    }

    pub fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }

    /// Sends `method` with `params`, runs three frames, and returns the result of a request that must succeed.
    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        loop {
            for _ in 0..crate::control::frames_before(&self.app, method, &params) {
                self.frame();
            }
            let reply = crate::control::handle(&mut self.app, &json!({"id": 1, "method": method, "params": params}));
            assert_eq!(reply["ok"], true, "{method}: {reply}");
            self.frames(3);
            if !crate::control::unfinished(&self.app) {
                return reply["result"].clone();
            }
            // The input of a round runs, a step a frame, before the next one looks at what it did.
            self.frames(9);
        }
    }

    /// The window that has the keyboard focus.
    pub fn focused(&self) -> ViewportId {
        SYSTEM.with(|system| system.borrow().focused).unwrap_or(ViewportId::ROOT)
    }

    /// Gives the keyboard to the window `id`, as a click on its title does.
    pub fn focus(&mut self, id: ViewportId) {
        SYSTEM.with(|system| {
            let mut system = system.borrow_mut();
            (system.focused, system.away) = ((id != ViewportId::ROOT).then_some(id), false);
        });
        self.frames(2);
    }

    /// Goes to another app: no window has the keyboard until [`Self::focus`] gives it to one.
    pub fn leave(&mut self) {
        SYSTEM.with(|system| system.borrow_mut().away = true);
        self.frames(2);
    }

    /// Presses and lets go of `key` in the OS window `id`, which gets the keyboard for it.
    pub fn press(&mut self, id: ViewportId, key: egui::Key, modifiers: egui::Modifiers) {
        self.focus(id);
        for pressed in [true, false] {
            self.window_frame(id, vec![Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }]);
        }
        self.frames(3);
    }

    /// Moves and sizes the OS window `id`, as a person does by its frame.
    pub fn put(&mut self, id: ViewportId, place: Rect) {
        SYSTEM.with(|system| {
            if let Some(window) = system.borrow_mut().windows.iter_mut().find(|window| window.id == id) {
                window.place = place;
            }
        });
        self.frames(3);
    }

    /// Where the OS window `id` is on the desktop, whose origin is the main window's top left.
    pub fn place(&self, id: ViewportId) -> Rect {
        self.window(id, |window| window.place)
    }

    /// The OS windows open besides the main one.
    pub fn windows(&self) -> Vec<ViewportId> {
        SYSTEM.with(|system| system.borrow().windows.iter().map(|window| window.id).collect())
    }

    /// What `read` reads of the OS window `id`.
    pub fn window<R>(&self, id: ViewportId, read: impl FnOnce(&Window) -> R) -> R {
        SYSTEM.with(|system| read(system.borrow().windows.iter().find(|window| window.id == id).expect("the window is open")))
    }

    /// Gives `events`, in the window's own points, to the next pass of the window `id`, and runs that frame.
    pub fn window_frame(&mut self, id: ViewportId, events: Vec<Event>) {
        SYSTEM.with(|system| {
            let mut system = system.borrow_mut();
            if id == ViewportId::ROOT {
                system.main.extend(events);
            } else if let Some(window) = system.windows.iter_mut().find(|window| window.id == id) {
                window.events.extend(events);
            }
        });
        self.frame();
    }

    /// The commands every pass sent to a window since the last call.
    pub fn take_commands(&self) -> Vec<(ViewportId, ViewportCommand)> {
        SYSTEM.with(|system| std::mem::take(&mut system.borrow_mut().commands))
    }
}

#[cfg(test)]
mod tests;
