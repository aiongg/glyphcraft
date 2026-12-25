//! A headless app for tests that drive GlyphCraft through the control channel.
//!
//! [`TestApp`] runs the real app (`ShellApp`'s `logic`, `ui` and `output`) frame by frame on a context with the
//! craft runtime installed, at 1280 × 800 points, with no window. [`TestApp::call`] sends one control request
//! through [`control::handle`](crate::control::handle) and, when it queued window input, runs frames until the
//! input has been carried.
//!
//! ```ignore
//! let mut t = TestApp::new();
//! t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "agent"}}));
//! assert_eq!(t.ok("document.inspect", json!({}))["documents"][0]["undo"], json!(["New Glyph"]));
//! t.ok("ui.click", json!({"x": 640, "y": 400}));
//! ```

use std::sync::Arc;

use craft::host::Host;
use craft::ui::runtime::frame::take_output;
use craft::ui::runtime::windows::WindowHost;
use craft::ui::shell::app::ShellApp;
use craft::ui::testing::Frames;
use craft_ext::ui::runtime::keys::drafts::{self, Hold};
use craft_ext::ui::runtime::keys::gate::{self, Gate, Now};
use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::AutomationRoots;
use serde_json::{Value, json};

use crate::app::{APP, GlyphCraftApp};
use crate::control::agents::Agents;

#[cfg(test)]
pub mod native;

/// The window size the frames run at, in points.
pub const SCREEN: [f32; 2] = [1280.0, 800.0];
/// The port [`TestApp::confine`] says the control channel was given; nothing listens on it.
const CONTROL_PORT: u16 = 7985;
/// Most frames [`TestApp::call`] runs for one request's window input.
const MAX_INPUT_FRAMES: usize = 64;

/// The app and the frames it runs on.
pub struct TestApp {
    pub app: GlyphCraftApp,
    pub frames: Frames,
    /// Stands before the window's input as in the desktop app, whose runner adds it before craft's runtime.
    gate: Gate,
    hold: Hold,
    /// The interface runs from the right, as in Arabic.
    pub right_to_left: bool,
}

impl Default for TestApp {
    fn default() -> Self {
        TestApp::new()
    }
}

impl TestApp {
    /// The app over a new font with one Edit View tab showing (`GlyphCraftApp::with_edit_tab`), after its first frame.
    pub fn new() -> TestApp {
        TestApp::with(Session::with_document())
    }

    /// The app over `session` with one Edit View tab showing, after its first frame.
    pub fn with(session: Session) -> TestApp {
        let i18n = crate::app::tongue::only(Vec::new());
        let host = Arc::new(Host::builder(APP).i18n(Arc::new(i18n)).lang(craft::i18n::Lang::EN).build());
        let mut app = GlyphCraftApp::with_edit_tab(session, host);
        app.line_work.at_once = true;
        TestApp::over(Frames::new(), app)
    }

    /// The app the desktop window sets up from `options` (`crate::open_window`), after its first frame.
    pub fn window(options: crate::Options) -> TestApp {
        let frames = Frames::new();
        let app = crate::open_window(&frames.ctx.clone(), options);
        TestApp::over(frames, app)
    }

    /// `app` on `frames`, after its first frame.
    pub(crate) fn over(mut frames: Frames, app: GlyphCraftApp) -> TestApp {
        frames.screen(egui::vec2(SCREEN[0], SCREEN[1]));
        frames.host(Arc::clone(&app.host));
        let mut test = TestApp { app, frames, gate: Gate::default(), hold: Hold::default(), right_to_left: false };
        test.frame();
        test
    }

    /// One frame as the desktop app runs it: `logic` (control requests, then `drain`), the passes of `ui`, and the
    /// commands the frame fired into `output`.
    pub fn frame(&mut self) -> &mut Self {
        self.frame_with(Vec::new())
    }

    /// One frame, as [`Self::frame`], whose input holds `events` (keys from `craft::ui::testing::input`), and the frames
    /// after it in which the keys arrive that wait for a field. A press is let go at the end, with or without its release.
    pub fn frame_with(&mut self, events: Vec<egui::Event>) -> &mut Self {
        self.gated(events);
        while self.gate.waiting() || self.hold.waiting() {
            self.gated(Vec::new());
        }
        self.gate.let_go();
        self
    }

    /// One frame with what the gate lets through of `events` and of what waited.
    fn gated(&mut self, events: Vec<egui::Event>) {
        let ctx = self.frames.ctx.clone();
        let events = self.hold.pass(&ctx, egui::ViewportId::ROOT, events, &mut Vec::new());
        let events = self.gate.pass(events, Now::of(&ctx, egui::ViewportId::ROOT, None));
        self.app.logic(&ctx);
        let mut input = self.app.frame_input();
        // The theme is the app's; the sizes are craft's in both windows, which the positions the tests press count on.
        input.root.sizes = crate::places::theme::sizes(false, true);
        input.root.tooltips = true;
        if self.right_to_left {
            input.root.direction = craft::i18n::Direction::Rtl;
            crate::places::kit::way::set(input.root.direction);
        }
        if let Some(host) = input.host.take() {
            self.frames.host(host);
        }
        self.frames.root(input.root);
        self.frames.commands(input.commands);
        let app = &mut self.app;
        self.frames.frame(events, |ui| {
            drafts::begin(ui.ctx());
            app.ui(ui);
            drafts::end(ui.ctx());
        });
        self.app.output(take_output(&ctx));
    }

    /// The person does something, in a window at rest: what the test does next is theirs, not a request's.
    pub fn by_person(&mut self) -> &mut Self {
        self.frames(crate::control::SETTLES as usize);
        gate::acted(&self.frames.ctx);
        self.frame()
    }

    /// Confines requests to `roots`, as in an app started with `--control` and the root flags. In a window where the person
    /// lets agents in, the folders last only while they are let in.
    pub fn confine(&mut self, roots: Option<Arc<AutomationRoots>>) {
        let control = &mut self.app.control;
        if control.agents.is_some() {
            control.agents = Some(Agents::new(None, Some(CONTROL_PORT), &self.frames.ctx));
        }
        control.roots = roots;
    }

    /// `n` frames.
    pub fn frames(&mut self, n: usize) -> &mut Self {
        for _ in 0..n {
            self.frame();
        }
        self
    }

    /// Sends `method` with `params` and returns the reply, `{id, ok, result | error}`. Window input the request
    /// queued has run when this returns, and the frame after it too, so its effects are drained.
    pub fn call(&mut self, method: &str, params: Value) -> Value {
        loop {
            for _ in 0..crate::control::frames_before(&self.app, method, &params) {
                self.frame();
            }
            let reply = crate::control::handle(&mut self.app, &json!({"id": 1, "method": method, "params": params}));
            let host = WindowHost::of(&self.frames.ctx);
            if !host.injected_idle() {
                for _ in 0..MAX_INPUT_FRAMES {
                    self.frame();
                    if host.injected_idle() {
                        break;
                    }
                }
                self.frame();
            }
            if !crate::control::unfinished(&self.app) {
                return reply;
            }
        }
    }

    /// The result of a request that must succeed.
    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        let reply = self.call(method, params);
        assert_eq!(reply["ok"], true, "{method}: {reply}");
        reply["result"].clone()
    }

    /// The error of a request that must fail.
    pub fn error(&mut self, method: &str, params: Value) -> String {
        let reply = self.call(method, params);
        assert_eq!(reply["ok"], false, "{method} should fail: {reply}");
        reply["error"].as_str().unwrap_or_default().to_string()
    }

    /// Where the pointer is, as the last frame saw it.
    pub fn pointer(&self) -> Option<egui::Pos2> {
        self.frames.ctx.input(|i| i.pointer.latest_pos())
    }
}
