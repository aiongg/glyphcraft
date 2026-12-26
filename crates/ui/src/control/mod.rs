//! The control channel (`docs/control-protocol.md`): one JSON request in, one JSON reply out.
//!
//! `{"id": 1, "method": "engine.execute", "params": {"command": "glyph.newGlyph", "params": {}}}` →
//! `{"id": 1, "ok": true, "result": {…}}` or `{"id": 1, "ok": false, "error": "…"}`.
//!
//! Each module lists its methods in a slice and adds one line to [`MODULES`]. A method reads the app directly; a
//! method that changes the engine goes through [`GlyphCraftApp::run_now`], the path `drain` takes, so it gets the
//! command's result. A method whose package is not built yet is in [`LATER`] and answers with an error naming it.
//!
//! Hosts:
//! - [`handle`] answers one request at once: tests ([`crate::testing`]) and hosts without a window.
//! - The desktop app listens with [`Control::listen`] (`server.rs`). Requests are answered on the UI thread between
//!   frames ([`logic`]); window input (`ui.click`, `ui.drag`, `ui.move`, `ui.wheel`) is replied to once the frames
//!   have carried it, `ui.screenshot` once the window is captured, and `ui.wait` once its frames have passed or the
//!   window is idle ([`after_ui`]). A request that reads the windows' elements (`elements::reads`) is answered once
//!   the frames after it have been drawn.

pub mod agents;
mod app;
#[cfg(not(target_arch = "wasm32"))]
mod calls;
mod context_menu;
mod dialogs;
mod elements;
mod engine;
pub mod events;
mod inspect;
mod menu;
mod pointer;
mod render;
#[cfg(not(target_arch = "wasm32"))]
mod screenshot;
#[cfg(not(target_arch = "wasm32"))]
mod server;
mod text;
mod times;
mod wait;
mod window_input;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
pub(crate) mod agents_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod audit_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod features_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod lent_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod rows_crawl_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod rows_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod scope_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
pub(crate) mod tt_tests;

use std::sync::Arc;
use std::time::Duration;

use craft::ui::runtime::commands::{CommandRef, FirePhase, FireSource, Fired};
use craft::ui::runtime::motion;
use craft::ui::runtime::windows::WindowHost;
use craft_ext::ui::runtime::keys::{drafts, gate};
#[cfg(test)]
pub(crate) use glyphcraft_engine::file_access::TO_THE_PERSON;
pub(crate) use glyphcraft_engine::file_access::as_told;
use glyphcraft_engine::file_access::{self, AutomationRoots, Reader, Scope};
use glyphcraft_engine::format::written;
use glyphcraft_engine::guard;
use glyphcraft_tools::Modifiers;
use serde_json::{Value, json};

use crate::app::GlyphCraftApp;

pub(crate) use elements::activated as reads_elements;
pub use inspect::INSPECT;
pub use window_input::{SWITCHES, Switch};

/// Runs one method with its parameters and returns its result, or the error the client gets.
pub type Method = fn(&mut GlyphCraftApp, &Value) -> Result<Value, String>;

/// Every module's methods.
pub const MODULES: &[&[(&str, Method)]] = &[
    agents::METHODS,
    app::METHODS,
    context_menu::METHODS,
    dialogs::METHODS,
    elements::METHODS,
    engine::METHODS,
    events::METHODS,
    inspect::METHODS,
    menu::METHODS,
    pointer::METHODS,
    render::METHODS,
    window_input::METHODS,
    text::METHODS,
    times::METHODS,
];

/// Methods only the desktop app's listener answers: `control.cancel` at once, the others once the window has drawn
/// (`answer` takes them before [`dispatch`]). Headless hosts refuse them.
const WINDOW_METHODS: &[&str] = &["control.cancel", "ui.screenshot", "ui.wait"];

/// Methods for agents a person let into the window, answered beside the window's thread (`calls.rs`).
const CALLS: &[&str] = &["call.cancel", "call.start", "call.wait"];

/// Methods of the protocol whose package is not built yet: `(method or prefix ending in `.`, package)`. A package
/// that adds its methods to [`MODULES`] removes its line here.
pub const LATER: &[(&str, &str)] = &[];

/// Methods that only read, beside `engine.execute` of a query ([`only_reads`]). A request for one of them leaves what
/// happens next to whoever acted last; any other method, also one that is missing here, makes that the request.
const READS: &[&str] = &[
    "agent.folders",
    "app.state",
    "control.cancel",
    "control.methods",
    "document.inspect",
    "engine.commands",
    "events.list",
    "ui.dialog.inspect",
    "ui.elements",
    "ui.inspect",
    "ui.menu.list",
    "ui.screenshot",
    "ui.times",
    "ui.wait",
];

/// The scope of what the window works out by itself to show it, such as previews, checks and pictures: the person's, who
/// looks at it, whoever acted last. It must write no file and take nothing from what was pressed but what to show. What is
/// kept of it knows that it is the person's ([`file_access::Reader`]), so that no method tells it to a confined request.
pub const OWN: Scope = Scope::PERSON;

/// What a request gets that would act on the window while Settings show.
const SETTINGS_SHOW: &str = "Settings are open, or the window has yet to be drawn without them, and only the person at the computer uses them. `app.settings` with {\"open\": false} closes Settings that a request opened; `settings.set` changes the font editor's settings";

/// What a request gets that would close or turn over Settings of the person's.
const SETTINGS_IN_USE: &str = "the person at the computer has Settings open: only they close them or change what they show";

/// Why something of a dialog that an agent filled in was refused, for the person who pressed OK.
const LEFT: &str = "An agent gave what this works on, so it reaches only the agent's folders";

/// Why what was pressed in Settings was refused, when the person may have pressed it.
const AGAIN: &str = "An agent was using the window at that moment: make the change again";

/// How a refusal begins that no folder brings about ([`agents`]).
const PERSONS_ALONE: &str = "only the person at the computer";

/// Methods whose window input is the pointer's. No key of theirs fires a command, unless they hold modifiers.
const POINTS: &[&str] = &["ui.click", "ui.drag", "ui.move", "ui.wheel"];

/// Frames until what a press or a request began has settled: a dialog gives its answer a frame after the press, that posts
/// a command, and the command runs in the frame after.
pub(crate) const SETTLES: u64 = 4;

/// Frames in which what a request held down is let go, one key or button each.
const LETS_GO: u64 = 16;

/// Most drains for messages that post further messages.
const MOST_DRAINS: usize = 8;

/// A hidden or minimized window draws no frames. There it has settled after as many passes without one, and this long.
const UNDRAWN: Duration = Duration::from_millis(250);

/// Messages that run with the rights of an agent though the person may have caused them.
struct Given {
    scope: Scope,
    msgs: Vec<crate::app::Msg>,
    /// What the person is told beside the refusal when one of them is refused.
    why: &'static str,
}

/// Who acted last. What the window does on its own account until somebody acts again (a dialog's answer that comes a frame
/// later, the questions on closing, a command that a command posts) is theirs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum By {
    #[default]
    Person,
    Request,
}

/// When somebody acted.
#[derive(Clone, Copy, Debug)]
struct Moment {
    /// The window's frame.
    frame: u64,
    /// The passes that drew no frame, counted since the start.
    undrawn: u64,
    at: motion::Instant,
}

impl Moment {
    /// Whether what began now has settled by `now`.
    fn settled(self, now: Moment) -> bool {
        self.undrawn_until(now) || now.frame.saturating_sub(self.frame) >= SETTLES
    }

    /// Whether the window went without frames for so long by `now` that it must be hidden.
    fn undrawn_until(self, now: Moment) -> bool {
        now.undrawn.saturating_sub(self.undrawn) >= SETTLES && now.at.saturating_duration_since(self.at) >= UNDRAWN
    }
}

/// The control channel's state on the app.
#[derive(Default)]
pub struct Control {
    /// The folders control requests may read from and write to; `None` confines nothing.
    pub roots: Option<Arc<AutomationRoots>>,
    /// The window that window input goes to, as of the last frame; `None` without frames.
    window: Option<WindowHost>,
    /// Window input steps queued by the request being answered.
    queued: usize,
    /// The window the last window input went to.
    queued_in: Option<egui::ViewportId>,
    /// The windows the request being answered sent input to.
    queued_to: Vec<egui::ViewportId>,
    /// A `ui.set` whose next round runs once frames have been drawn.
    stage: Option<elements::Stage>,
    /// Where the window input requests queued stands.
    input: Input,
    /// The window input of a request that has not settled presses keys.
    keys: bool,
    /// A request that has not settled sent window input: what is pressed or typed in the window may be its.
    presses: bool,
    /// A request sent window input since the person last did something: a text of its may stand in a field.
    pressed_since: bool,
    /// The folders of the last confined request that typed or pressed in a window, while a text of its may stand in a field.
    typed: Option<Arc<AutomationRoots>>,
    /// That text is entered in these frames, for the person goes on elsewhere ([`drafts::entering`]).
    entering: bool,
    /// What the person chose in the Mac's menu bar while a request's text stood in a field: it runs once that is entered.
    pub(crate) menu_waits: Vec<CommandRef>,
    /// What was posted while a dialog ran with the rights of an agent ([`for_reader`]), and what was pressed in Settings while
    /// an agent's window input was at work ([`post_pressed`]).
    lent: Vec<Given>,
    /// What the person chose in the Mac's menu bar since the last frame.
    pub(crate) chosen: Vec<CommandRef>,
    /// What the person pressed in Settings while a request acted last ([`post_pressed`]).
    pub(crate) pressed: Vec<crate::app::Msg>,
    by: By,
    /// When a request and the person last acted.
    request_at: Option<Moment>,
    person_at: Option<Moment>,
    /// Since when requests wait for a pass ([`waits_for_pass`]).
    behind: Option<Moment>,
    /// Who has Settings open in the window with places, until a pass was drawn without them. Those that a request opened are
    /// the person's once the person does anything.
    settings: Option<By>,
    /// Window input of a request was dropped, and who sent it was not told.
    dropped: bool,
    /// Since when what a request held down is being let go ([`end_input`]).
    lets_go: Option<Moment>,
    /// The first pass after the last frame, and the passes that drew no frame.
    drawn: Option<Moment>,
    undrawn: u64,
    /// The person's acts counted so far ([`gate::acts`]).
    acts: u64,
    /// The person acted while something of a request had not settled: what follows is theirs once it has.
    person_waits: bool,
    /// What cancels the command of the request being answered and takes its progress.
    pub work: Option<Work>,
    /// What happened, for `events.list`.
    pub events: events::Events,
    /// The status line as last seen, and to whom it was said ([`status`]).
    said: (String, Reader),
    /// [`written::mark`] at the end of the last pass.
    written: u64,
    #[cfg(not(target_arch = "wasm32"))]
    server: Option<server::Server>,
    /// Agents the person lets into this window.
    #[cfg(not(target_arch = "wasm32"))]
    pub agents: Option<agents::Agents>,
}

impl Control {
    /// Counts `steps` of window input queued on `window`.
    fn queue(&mut self, steps: usize, window: egui::ViewportId) {
        self.queued += steps;
        self.queued_in = Some(window);
        self.queued_to.push(window);
    }

    /// Answers requests from a listener on `127.0.0.1:port`, bound earlier; `ctx` is woken when one arrives.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn listen(&mut self, listener: std::net::TcpListener, ctx: &egui::Context) -> std::io::Result<std::net::SocketAddr> {
        let (server, addr) = server::Server::start(listener, ctx.clone())?;
        self.server = Some(server);
        Ok(addr)
    }

    /// Answers no more requests; those that wait are dropped.
    #[cfg(not(target_arch = "wasm32"))]
    fn close(&mut self) {
        (self.server, self.stage) = (None, None);
    }

    /// The scope of whoever acted last. Without automation roots only the frames that carry a request's window input are
    /// the request's: its exports stay inside their destination.
    fn scope(&self) -> Scope {
        // Whoever acted last: what a field enters now, a request typed. Its folders are known also when agents were turned off.
        if self.entering && self.typed.is_some() {
            return Scope::request(self.typed.clone());
        }
        let request = if self.roots.is_some() { self.by == By::Request } else { self.input != Input::Idle };
        if request { Scope::request(self.roots.clone()) } else { Scope::PERSON }
    }

    /// What waits to run with the rights of an agent.
    pub(crate) fn given(&self) -> impl Iterator<Item = &crate::app::Msg> {
        self.lent.iter().flat_map(|given| &given.msgs)
    }

    /// Whether replies wait for frames (window input or a screenshot).
    pub fn waiting(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(server) = &self.server {
            return server.waiting();
        }
        false
    }
}

/// What cancels the engine command a request names, and takes its progress. Nothing else the request's answer runs is
/// cancelled: what was fired before it is the person's.
pub struct Work {
    pub token: Arc<glyphcraft_engine::work::Token>,
    pub report: Option<glyphcraft_engine::work::Report>,
}

/// Where control-channel window input stands. The commands it fires run in the `drain` after the pass that carried it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Input {
    #[default]
    Idle,
    /// Steps are queued or in flight.
    InFlight,
    /// The input has run; the next drain applies what it fired.
    LastDrain,
}

/// What a request comes to.
enum Answer {
    /// The reply, now.
    Reply(Result<Value, String>),
    /// A screenshot of one window, written to the path (already checked against the roots) or returned inline. The
    /// web build takes no screenshots.
    #[cfg(not(target_arch = "wasm32"))]
    Screenshot(Option<String>, egui::ViewportId),
    /// A `ui.wait`: the reply goes out once the frames have passed or the window is idle. Only the listener reads it.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    Wait(wait::Wait),
    /// A request that reads the windows' elements: it runs ([`run`]) once [`elements::FRAMES`] frames have been drawn,
    /// and again after as many while it is [`unfinished`].
    Elements,
}

/// Answers one request now. Never panics: a bug becomes an error reply and the app keeps running. A screenshot
/// gets an error: this entry point has no window to capture.
pub fn handle(app: &mut GlyphCraftApp, request: &Value) -> Value {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let Some(method) = request.get("method").and_then(Value::as_str) else {
        return with_id(reply(Err("a request is a JSON object with a string `method`".into())), &id);
    };
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let answered = match answer(app, method, &params) {
        Answer::Reply(result) => reply(result),
        #[cfg(not(target_arch = "wasm32"))]
        Answer::Screenshot(..) => reply(Err("ui.screenshot: this app has no window to capture (ui.render draws glyphs without one)".into())),
        Answer::Wait(_) => reply(Err("ui.wait: this app answers each request at once and draws no frames to wait for".into())),
        // The host draws its own frames between requests: what they showed is what there is.
        Answer::Elements => reply(run(app, method, &params)),
    };
    with_id(answered, &id)
}

/// `{"ok": true, "result": …}` or `{"ok": false, "error": …}`.
fn reply(result: Result<Value, String>) -> Value {
    match result {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(error) => json!({"ok": false, "error": error}),
    }
}

/// `reply` with the request's `id` first.
fn with_id(reply: Value, id: &Value) -> Value {
    let mut out = serde_json::Map::new();
    out.insert("id".into(), id.clone());
    if let Value::Object(map) = reply {
        out.extend(map);
    }
    Value::Object(out)
}

/// Runs `method` in the scope of a request: with the automation roots in force, and exporting inside the destination it
/// names, whatever the app allows the user.
fn answer(app: &mut GlyphCraftApp, method: &str, params: &Value) -> Answer {
    app.control.queued = 0;
    app.control.queued_to.clear();
    note_status(app);
    request_acts(app, method, params);
    if method.starts_with("engine.") {
        app.session.look_again();
    }
    let scope = Scope::request(app.control.roots.clone());
    let answer = |app: &mut GlyphCraftApp| {
        #[cfg(not(target_arch = "wasm32"))]
        if method == "ui.screenshot" {
            return match screenshot::path(params).and_then(|path| Ok((path, window_input::named(app, params)?))) {
                Ok((path, window)) => Answer::Screenshot(path, window),
                Err(e) => Answer::Reply(Err(format!("ui.screenshot: {e}"))),
            };
        }
        if method == "control.cancel" {
            return Answer::Reply(Err("control.cancel: this app answers one request at a time and has none to cancel".into()));
        }
        if method == "ui.wait" {
            return match wait::Wait::parse(params) {
                Ok(wait) => Answer::Wait(wait),
                Err(e) => Answer::Reply(Err(e)),
            };
        }
        if elements::reads(method, params)
            && let Some(ctx) = &app.window
        {
            elements::activate(ctx);
            return Answer::Elements;
        }
        Answer::Reply(run_method(app, method, params))
    };
    within(app, &scope, |app| match answer(app) {
        Answer::Reply(result) => Answer::Reply(told(method, params, result)),
        later => later,
    })
}

/// Frames a host that draws its own draws before [`handle`] answers a request: none, enough for the windows' elements to be
/// read, or the one that [`waits_for_pass`] waits for.
#[cfg(test)]
pub(crate) fn frames_before(app: &GlyphCraftApp, method: &str, params: &Value) -> u64 {
    match &app.window {
        Some(ctx) if elements::reads(method, params) => {
            elements::activate(ctx);
            elements::FRAMES
        }
        Some(ctx) if settings_close(app) || crate::places::frame::left_behind(app, ctx).is_some() => 1,
        _ => 0,
    }
}

/// Has the element list call the element `shown` of this pass by the id of `known`, in the window that runs: a control that
/// shows another element while it is in use is one element for an agent, with the id it has at rest. `known` must not show
/// in the same pass.
pub(crate) fn known_as(ctx: &egui::Context, shown: egui::Id, known: egui::Id) {
    elements::known_as(ctx, shown, known);
}

/// The middle of the part that shows of the element `id`, where a test can rest the pointer.
#[cfg(test)]
pub(crate) fn shown_at(app: &GlyphCraftApp, id: &Value) -> Option<egui::Pos2> {
    elements::find(app, "ui.move", id).ok()?.1.press_point("ui.move").ok()
}

/// Whether the request answered last has another round to run once frames have been drawn. Its reply is the last
/// round's.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn unfinished(app: &GlyphCraftApp) -> bool {
    app.control.stage.is_some()
}

/// Runs a request [`answer`] put off, in the scope of a request.
fn run(app: &mut GlyphCraftApp, method: &str, params: &Value) -> Result<Value, String> {
    app.control.queued = 0;
    app.control.queued_to.clear();
    note_status(app);
    request_acts(app, method, params);
    let scope = Scope::request(app.control.roots.clone());
    within(app, &scope, |app| {
        let result = run_method(app, method, params);
        told(method, params, result)
    })
}

fn run_method(app: &mut GlyphCraftApp, method: &str, params: &Value) -> Result<Value, String> {
    if acts_on_window(method, params) && settings_show(app) {
        app.control.stage = None;
        return Err(format!("{method}: {SETTINGS_SHOW}"));
    }
    let files = written::mark();
    let result = guard::catch_panic(|| dispatch(app, method, params));
    // The next request of the same frame may draw from what this one wrote.
    if written::mark() != files {
        app.session.wrote_files();
    }
    if app.control.queued > 0 {
        app.control.input = Input::InFlight;
        (app.control.presses, app.control.pressed_since) = (true, true);
        let to = std::mem::take(&mut app.control.queued_to);
        // The pointer alone and the wheel leave nothing in a field that is not entered.
        if let Some((ctx, roots)) = app.window.as_ref().zip(app.control.roots.clone()).filter(|_| !matches!(method, "ui.move" | "ui.wheel")) {
            to.into_iter().for_each(|window| drafts::typed(ctx, window));
            app.control.typed = Some(roots);
        }
        app.control.keys |= !POINTS.contains(&method) || !window_input::modifiers(method, params).is_ok_and(|mods| mods == Modifiers::NONE);
    }
    match result {
        Ok(result) => result,
        Err(panic) => Err(format!("internal error (please report it): `{method}` failed unexpectedly: {panic}")),
    }
}

/// Whether `method` presses, types, chooses or opens a menu in the window.
fn acts_on_window(method: &str, params: &Value) -> bool {
    // At a place it opens the menu there.
    let placed = ["x", "y"].iter().any(|key| params.get(*key).is_some_and(|v| !v.is_null()));
    let reads = READS.contains(&method) || matches!(method, "ui.render" | "ui.tool.list") || method == "ui.contextMenu.list" && !placed;
    method.starts_with("ui.") && !reads
}

/// Whether Settings show in the window with places, or will, while automation roots confine the requests. They say which folders
/// requests reach. A press or a text of a request there could count as the person's later, when they end the typing in a field,
/// so none gets there: from the moment they open until a pass was drawn without them, whatever closes and opens them between
/// two passes.
fn settings_show(app: &GlyphCraftApp) -> bool {
    app.control.roots.is_some() && (app.control.settings.is_some() || settings_open(app))
}

fn settings_open(app: &GlyphCraftApp) -> bool {
    app.places.is_some() && app.view.settings.open
}

/// Whether Settings closed since the last pass, for requests that automation roots confine.
fn settings_close(app: &GlyphCraftApp) -> bool {
    settings_show(app) && !settings_open(app)
}

/// Settings open, for whoever this thread works for. Window input that a confined request has on its way ends here, and what it
/// holds down is let go.
pub(crate) fn settings_opened(app: &mut GlyphCraftApp) {
    if app.places.is_none() {
        return;
    }
    let request = file_access::scope().is_request() && !app.control.person_waits;
    app.control.settings = Some(if request { By::Request } else { By::Person });
    if app.control.roots.is_some() {
        end_input(app);
    }
}

/// The scope in which open Settings are closed or turned over for whoever this thread works for. A confined request does that
/// only to Settings a request opened, while the person has done nothing since: Cancel puts back what the person changed.
pub(crate) fn settings_scope(app: &GlyphCraftApp) -> Result<Scope, String> {
    let scope = file_access::scope();
    if !scope.is_request() || !settings_show(app) {
        return Ok(scope);
    }
    // No request is answered until what the person did has settled, so this is the answer to their press.
    if app.control.person_waits {
        return Ok(Scope::PERSON);
    }
    if app.control.settings == Some(By::Request) { Ok(scope) } else { Err(SETTINGS_IN_USE.into()) }
}

/// Drops the window input of a request and lets go what it holds down.
fn end_input(app: &mut GlyphCraftApp) {
    let now = now(app);
    let control = &mut app.control;
    let Some(host) = &control.window else { return };
    control.dropped |= control.input == Input::InFlight;
    (control.input, control.queued_in, control.lets_go) = (Input::Idle, None, Some(now));
    host.end_injection();
}

/// Gives up on letting go what no window takes: one that closed draws no pass any more, and the request would never settle.
fn stop_letting_go(control: &mut Control, now: Moment) {
    let (Some(since), Some(host)) = (control.lets_go, &control.window) else { return };
    if host.injected_idle() {
        control.lets_go = None;
    } else if since.undrawn_until(now) || now.frame.saturating_sub(since.frame) >= LETS_GO {
        host.cancel_injected();
        control.dropped |= control.input == Input::InFlight;
        (control.input, control.queued_in, control.lets_go) = (Input::Idle, None, None);
    }
}

/// Runs the method `name`.
pub fn dispatch(app: &mut GlyphCraftApp, name: &str, params: &Value) -> Result<Value, String> {
    let method = MODULES.iter().flat_map(|methods| methods.iter()).find(|(n, _)| *n == name).map(|(_, m)| *m);
    if let Some(method) = method {
        return method(app, params);
    }
    if CALLS.contains(&name) {
        return Err(format!("`{name}` is for agents let into the open window: here a request takes a `cancelKey` and `progress`"));
    }
    if let Some((_, package)) = LATER.iter().find(|(m, _)| *m == name || (m.ends_with('.') && name.starts_with(m))) {
        return Err(format!("`{name}` is not built yet in this app (it arrives with package {package})"));
    }
    Err(format!("unknown method `{name}` (see control.methods)"))
}

/// Every method name the channel answers: what [`dispatch`] runs, in table order, then the window methods and those for
/// agents let into the window.
pub fn method_names() -> Vec<&'static str> {
    let beside = WINDOW_METHODS.iter().chain(CALLS).copied();
    MODULES.iter().flat_map(|methods| methods.iter().map(|(n, _)| *n)).chain(beside).collect()
}

/// The control channel's work before the frame: notes the window for window input and, in the desktop app,
/// answers the requests that arrived.
pub fn logic(app: &mut GlyphCraftApp, ctx: &egui::Context) {
    app.control.window = Some(WindowHost::of(ctx));
    let now = now(app);
    if app.control.drawn.is_some_and(|drawn| drawn.frame == now.frame) {
        app.control.undrawn = app.control.undrawn.saturating_add(1);
        drafts::undrawn(ctx);
    } else {
        app.control.drawn = Some(now);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        agents::follow(app, ctx);
        server::logic(app, ctx);
    }
}

/// The control channel's work at the end of a UI pass: screenshots due are issued, and replies waiting on window
/// input go out once the input has run. Files the window wrote since the last pass, with or without a command, count for
/// what is kept ([`glyphcraft_engine::kept_files`]) from the next pass on.
pub fn after_ui(app: &mut GlyphCraftApp, ctx: &egui::Context) {
    if app.control.input == Input::InFlight && WindowHost::of(ctx).injected_idle_at_pass_end() {
        app.control.input = Input::LastDrain;
    }
    #[cfg(not(target_arch = "wasm32"))]
    server::after_ui(app, ctx);
    if ctx.viewport_id() == egui::ViewportId::ROOT {
        let show = crate::dialogs::prefs::take_drawn(ctx) || settings_open(app);
        app.control.settings = show.then(|| app.control.settings.unwrap_or(By::Person));
    }
    let files = written::mark();
    if std::mem::replace(&mut app.control.written, files) != files {
        app.session.wrote_files();
        ctx.request_repaint();
    }
}

/// The number of the window's frame; 0 without a window.
fn frame(app: &GlyphCraftApp) -> u64 {
    app.window.as_ref().map_or(0, |ctx| ctx.cumulative_frame_nr_for(egui::ViewportId::ROOT))
}

fn now(app: &GlyphCraftApp) -> Moment {
    Moment { frame: frame(app), undrawn: app.control.undrawn, at: motion::now() }
}

/// Whether a request for `method` changes nothing in the session or the window, so that nothing follows from it later. Some
/// queries write the files they are given, inside the roots and before they answer.
fn only_reads(method: &str, params: &Value) -> bool {
    READS.contains(&method) || method == "engine.execute" && engine::command_id(method, params).is_ok_and(crate::app::only_reads)
}

/// A request for `method` begins. Unless it only reads, what happens from now on is the request's.
fn request_acts(app: &mut GlyphCraftApp, method: &str, params: &Value) {
    // What the person pressed before it is theirs. A request that reads may run what waits too: `ui.menu.list` does.
    if !app.control.scope().is_request() {
        run_sent(app, &Scope::PERSON);
    }
    if only_reads(method, params) {
        return;
    }
    let now = now(app);
    let control = &mut app.control;
    (control.by, control.request_at, control.person_waits) = (By::Request, Some(now), false);
}

/// Runs what was posted, and what that posts, in `scope`. Answers whether nothing is left.
fn run_sent(app: &mut GlyphCraftApp, scope: &Scope) -> bool {
    for _ in 0..MOST_DRAINS {
        if crate::app::front::is_idle(app) {
            return true;
        }
        within(app, scope, GlyphCraftApp::drain_frame);
    }
    crate::app::front::is_idle(app)
}

/// Drops the window input of a request that a hidden window does not carry, once the person waits for its end, and any that is
/// still on its way while Settings show. Answers whether some was dropped since it was last asked.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn drop_input(app: &mut GlyphCraftApp) -> bool {
    note(app);
    let now = now(app);
    if app.control.input == Input::InFlight && settings_show(app) {
        end_input(app);
    }
    let control = &mut app.control;
    let dropped = std::mem::take(&mut control.dropped);
    let hidden = control.person_waits && control.drawn.is_some_and(|drawn| drawn.undrawn_until(now));
    if control.roots.is_none() || !hidden {
        return dropped;
    }
    let Some(host) = &control.window else { return dropped };
    if control.input != Input::InFlight && host.injected_idle() {
        return dropped;
    }
    // A release would wait for a pass too.
    host.cancel_injected();
    (control.input, control.queued_in) = (Input::Idle, None);
    true
}

/// Sees who acted since it was last asked.
fn note(app: &mut GlyphCraftApp) {
    let Some(ctx) = app.window.clone() else { return };
    let acts = gate::acts(&ctx);
    if acts != app.control.acts {
        app.control.acts = acts;
        person_acts(app);
    }
    let now = now(app);
    let control = &mut app.control;
    stop_letting_go(control, now);
    control.entering = drafts::entering(&ctx);
    if control.entering {
        return;
    }
    // One in a hidden window is entered when the window shows again.
    if !drafts::any(&ctx) {
        control.typed = None;
    }
    if control.by == By::Person {
        return;
    }
    if control.input != Input::Idle || control.window.as_ref().is_some_and(|host| !host.injected_idle()) {
        control.request_at = Some(now);
    }
    if control.request_at.is_none_or(|at| at.settled(now)) {
        (control.keys, control.presses) = (false, false);
        if control.person_waits {
            // From here on what a field enters would count as the person's.
            if drafts::stand(&ctx) {
                drafts::enter(&ctx);
                control.entering = true;
                return;
            }
            (control.by, control.person_waits) = (By::Person, false);
        }
    } else if control.roots.is_some() {
        // A window at rest draws no frames of its own, and what the person does next would count as the request's.
        ctx.request_repaint();
    }
}

/// The person did something.
pub(crate) fn person_acts(app: &mut GlyphCraftApp) {
    app.control.pressed_since = false;
    app.control.person_at = Some(now(app));
    app.control.person_waits = app.control.by == By::Request;
    app.control.settings = app.control.settings.map(|_| By::Person);
}

/// Runs `take` with the commands that keys, buttons and menus fired in the last frame, for whoever acted last. A command of
/// the person's own keys or of the Mac's menu bar runs as theirs at once, also while something of a request settles.
pub(crate) fn fired(app: &mut GlyphCraftApp, fired: Vec<Fired>, take: fn(&mut GlyphCraftApp, Vec<Fired>)) {
    note(app);
    run_pressed(app);
    let chosen = std::mem::take(&mut app.control.chosen);
    if app.control.roots.is_none() && !app.control.entering || !app.control.scope().is_request() {
        // The menu bar takes some keys before the window sees them, so they are not among `gate::acts`.
        if fired.iter().any(|fired| fired.source == FireSource::Key && fired.phase == FirePhase::Press) {
            person_acts(app);
        }
        let scope = app.control.scope();
        // What a field entered in the same frame is in the font before a command asks for the font, as whether it is saved.
        if fired.iter().any(|fired| fired.phase != FirePhase::Release) {
            run_sent(app, &scope);
        }
        within(app, &scope, |app| take(app, fired));
        return;
    }
    let (keys, scope) = (app.control.keys, app.control.scope());
    let (persons, rest): (Vec<Fired>, Vec<Fired>) = fired.into_iter().partition(|fired| match fired.source {
        FireSource::Key => !keys,
        FireSource::Menu => chosen.contains(&fired.command),
        _ => false,
    });
    within(app, &scope, |app| take(app, rest));
    if persons.is_empty() {
        return;
    }
    person_acts(app);
    if !run_sent(app, &scope) {
        // What is left of the request's would run as the person's.
        within(app, &scope, |app| take(app, persons));
        return;
    }
    within(app, &Scope::PERSON, |app| take(app, persons));
    run_sent(app, &Scope::PERSON);
}

/// Whether requests wait for the next pass. Another font came to the front, and the one of before has yet to take what is
/// typed in it ([`crate::places::frame::left_behind`]): a request could close it, or show another place, before that. Or
/// Settings closed and the window still has them ([`settings_show`]). A hidden window has no pass to wait for.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn waits_for_pass(app: &mut GlyphCraftApp) -> bool {
    let waits = |ctx: &egui::Context| settings_close(app) || crate::places::frame::left_behind(app, ctx).is_some();
    let Some(ctx) = app.window.clone().filter(waits) else {
        app.control.behind = None;
        return false;
    };
    let now = now(app);
    let since = *app.control.behind.get_or_insert(now);
    if since.undrawn_until(now) {
        return false;
    }
    ctx.request_repaint();
    true
}

/// Whether a request may run now: not while something the person did a moment ago is still on its way through the window,
/// for it would go on as the request's. Without automation roots it always may.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn may_answer(app: &mut GlyphCraftApp) -> bool {
    if app.control.roots.is_none() {
        return true;
    }
    note(app);
    !app.control.entering && !app.control.person_waits && app.control.person_at.is_none_or(|at| at.settled(now(app)))
}

/// The drain of each frame, in the scope of whoever acted last.
pub fn drain(app: &mut GlyphCraftApp) {
    note(app);
    run_pressed(app);
    if !app.control.scope().is_request() {
        app.drain_frame();
        return;
    }
    // An answer of a file window is the person's, whoever opened it.
    if app.control.input == Input::Idle && app.take_file_answer() {
        person_acts(app);
        note(app);
        if !app.control.scope().is_request() {
            return;
        }
    }
    let input = app.control.input;
    let scope = app.control.scope();
    if input == Input::LastDrain {
        app.control.input = Input::Idle;
    }
    // A request does not wait until the window said that a save takes long.
    within(app, &scope, |app| if input == Input::Idle { app.drain_frame() } else { app.drain() });
}

/// Runs `f`, a part of the frame in which what was pressed takes effect, in the scope of whoever acted last. A place or a
/// dialog may act in the pass itself, before any drain.
pub fn act<T>(app: &mut GlyphCraftApp, f: impl FnOnce(&mut GlyphCraftApp) -> T) -> T {
    note(app);
    let scope = app.control.scope();
    within(app, &scope, f)
}

/// Runs `f`, what was pressed or entered in a dialog of the window, for whoever did it ([`persons_press`]).
pub(crate) fn pressed<T>(app: &mut GlyphCraftApp, f: impl FnOnce(&mut GlyphCraftApp) -> T) -> T {
    if persons_press(app) {
        return persons(app, f);
    }
    let scope = app.control.scope();
    within(app, &scope, f)
}

/// Whether what is pressed in the window is the person's although a request acted last: they did something since, or hold a
/// button or key, and no window input of a request may be at work. That a request only ran a command is not enough, for a
/// command can end the typing in a field, and the text there may be a request's.
fn persons_press(app: &mut GlyphCraftApp) -> bool {
    note(app);
    let holds = !app.control.pressed_since && app.window.as_ref().is_some_and(gate::holding);
    let acts = app.control.person_waits || holds;
    app.control.scope().is_request() && acts && !app.control.entering && app.control.input == Input::Idle && !app.control.presses
}

/// Runs `f`, a press in a dialog and not what a field entered, for whoever did it. The person's own Enter in a field with a
/// request's text enters that text as the request's, and what else it does is the person's.
pub(crate) fn pressed_beside<T>(app: &mut GlyphCraftApp, f: impl FnOnce(&mut GlyphCraftApp) -> T) -> T {
    if app.window.as_ref().is_some_and(drafts::entering_by_key) { persons(app, f) } else { pressed(app, f) }
}

/// Who typed the text that a field of the window gave in this pass. The person's typing ends a request's draft before the field
/// sees it, also while the request that acted last has not settled.
pub(crate) fn typist(ctx: &egui::Context) -> Reader {
    if drafts::stand(ctx) || drafts::entering(ctx) { Reader::here() } else { Reader::PERSON }
}

/// Runs `f`, which the one this thread works for did, with the rights of `scope`: of the agent that gave what it uses. What it
/// posts runs with the same rights.
pub(crate) fn for_reader<T>(app: &mut GlyphCraftApp, scope: &Scope, f: impl FnOnce(&mut GlyphCraftApp) -> T) -> T {
    if *scope == file_access::scope() {
        return f(app);
    }
    let before = std::mem::take(&mut app.sent);
    let out = within(app, scope, f);
    let posted = std::mem::replace(&mut app.sent, before);
    if !posted.is_empty() {
        lend(app, Given { scope: scope.clone(), msgs: posted, why: LEFT });
    }
    out
}

/// Posts `msgs` to run with the rights of `scope`, whoever acted last by then.
pub(crate) fn post_for(app: &mut GlyphCraftApp, scope: Scope, msgs: Vec<crate::app::Msg>) {
    if scope == app.control.scope() { app.sent.extend(msgs) } else { lend(app, Given { scope, msgs, why: LEFT }) }
}

/// Has `given` run in the next frame, which a window at rest would not draw.
fn lend(app: &mut GlyphCraftApp, given: Given) {
    app.control.lent.push(given);
    if let Some(ctx) = &app.window {
        ctx.request_repaint();
    }
}

/// Posts `msgs`, what was pressed or entered in Settings, for whoever did it, as [`pressed`] has it. They are for the window,
/// whichever font is in front.
pub(crate) fn post_pressed(app: &mut GlyphCraftApp, msgs: Vec<crate::app::Msg>) {
    if msgs.is_empty() {
        return;
    }
    if persons_press(app) {
        person_acts(app);
        app.control.pressed.extend(msgs);
        return;
    }
    let scope = app.control.scope();
    // It is taken for the agent's, but the person may have pressed it.
    if scope.is_request() && (app.control.person_waits || app.window.as_ref().is_some_and(gate::holding)) {
        lend(app, Given { scope, msgs, why: AGAIN });
    } else {
        app.sent.extend(msgs);
    }
}

/// Runs what [`post_pressed`] kept as the person's, after what the request posted before it.
fn run_pressed(app: &mut GlyphCraftApp) {
    for Given { scope, msgs, why } in std::mem::take(&mut app.control.lent) {
        // What was posted before is for whoever acted, and what is left of it would run with these rights.
        let own = app.control.scope();
        if run_sent(app, &own) {
            // A save would wait until the window has said so, and its refusal would come without the reason: one that waits
            // already runs before these, and one among them runs at once.
            within(app, &scope, GlyphCraftApp::drain);
            let before = app.status.clone();
            app.sent.extend(msgs);
            within(app, &scope, GlyphCraftApp::drain);
            run_sent(app, &scope);
            if app.status != before && (file_access::is_refusal(&app.status) || app.status.contains(PERSONS_ALONE)) {
                let said = format!("{}. {why}", app.status);
                within(app, &Scope::PERSON, |app| app.status = said);
            }
        } else {
            app.control.lent.push(Given { scope, msgs, why });
        }
    }
    let msgs = std::mem::take(&mut app.control.pressed);
    if msgs.is_empty() {
        return;
    }
    let scope = app.control.scope();
    // What is left of the request's would run as the person's.
    let persons = !scope.is_request() || run_sent(app, &scope);
    app.sent.extend(msgs);
    if persons {
        run_sent(app, &Scope::PERSON);
    }
}

/// Has window input of the request that acted last be at work.
#[cfg(test)]
pub(crate) fn pressing(app: &mut GlyphCraftApp, at_work: bool) {
    app.control.presses = at_work;
}

/// Runs `f`, which the person did, as theirs, whoever acted last.
pub(crate) fn persons<T>(app: &mut GlyphCraftApp, f: impl FnOnce(&mut GlyphCraftApp) -> T) -> T {
    person_acts(app);
    within(app, &Scope::PERSON, f)
}

/// Runs `f`, something the window works out by itself ([`OWN`]).
pub fn own<T>(app: &mut GlyphCraftApp, f: impl FnOnce(&mut GlyphCraftApp) -> T) -> T {
    within(app, &OWN, f)
}

/// Runs `f` in `scope`. What the status line says by then is for whom the thread worked when it was set.
pub(crate) fn within<T>(app: &mut GlyphCraftApp, scope: &Scope, f: impl FnOnce(&mut GlyphCraftApp) -> T) -> T {
    note_status(app);
    scope.run(|| {
        let out = f(app);
        note_status(app);
        out
    })
}

/// Notes for whom a new text of the status line is: for the one this thread works for.
pub(crate) fn note_status(app: &mut GlyphCraftApp) {
    if app.status != app.control.said.0 {
        app.control.said = (app.status.clone(), Reader::here());
    }
}

/// To whom the status line was said, as of [`note_status`].
pub(crate) fn said_to(app: &GlyphCraftApp) -> &Reader {
    &app.control.said.1
}

/// The status line for a request.
fn status(app: &mut GlyphCraftApp) -> String {
    note_status(app);
    as_told(&app.status, said_to(app)).to_string()
}

/// The answer to a request for `method`, as the one this thread works for may know it. Every answer [`answer`] and [`run`]
/// give passes through here.
fn told(method: &str, params: &Value, answer: Result<Value, String>) -> Result<Value, String> {
    let command = if method == "engine.execute" { engine::command_id(method, params).unwrap_or(method) } else { method };
    file_access::tell(command, answer)
}

/// Sets `key` on a JSON object (and does nothing to anything else).
fn set(value: &mut Value, key: &str, item: Value) {
    if let Some(map) = value.as_object_mut() {
        map.insert(key.to_string(), item);
    }
}

/// `params` as an object: `null` is an empty one.
fn object<'a>(method: &str, params: &'a Value) -> Result<std::borrow::Cow<'a, serde_json::Map<String, Value>>, String> {
    match params {
        Value::Null => Ok(std::borrow::Cow::Owned(serde_json::Map::new())),
        Value::Object(map) => Ok(std::borrow::Cow::Borrowed(map)),
        _ => Err(format!("{method}: params must be a JSON object")),
    }
}
