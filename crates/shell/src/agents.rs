//! Agents in the open window: Settings › AI Agents › Let AI Agents Use This Window (`docs/control-protocol.md`, "Agents
//! in the open window").
//!
//! The server, its token, its sign-in and the file by which `glyphcraft-cli` finds the window are the suite's
//! (`craft::automation::agents`). Agents work by commands: none of them clicks, types or reads the window's elements, so
//! nothing of theirs can pass for the person's. Each request runs at once, between two frames, inside the folder chosen
//! for agents ([`Scope::request`]).
//!
//! `agents.json` in the settings folder says what agents may do, for every open window: each reads it again while it goes
//! on, so that turning agents off in one of them turns them off in all. No command and no request changes it.
//!
//! The way the link is followed is after DesignCraft's `agents.rs` (MIT OR Apache-2.0).

mod calls;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use craft::automation::agents::{AgentLink, AgentSwitch, LinkProblem, WhenAppClosed};
use craft::automation::control::{ControlChannel, ControlRequest, Reply, expired_error};
use craft::automation::screenshot::{Finished, ScreenshotParams, settle_ms};
use craft::ui::runtime::windows::WindowHost;
use egui::{Context, Event, ViewportId};
use glyphcraft_host::agents::{self, Saved, suite};
use glyphcraft_kit::agents::{Change, Closed, Shown};
use glyphcraft_kit::engine::file_access::{self, Access, AutomationRoots, Scope};
use glyphcraft_kit::engine::held_texts::HeldText;
use glyphcraft_kit::engine::{self, work};
use glyphcraft_kit::{Value, json, list};

use crate::app::App;
use crate::windows::SETTINGS;

/// How long what was read of the file counts. A request has it read before it is answered.
const READ_AGAIN: Duration = Duration::from_secs(1);
/// How long agents are kept out once their folders could not be made sure of.
const TRY_AGAIN: Duration = Duration::from_secs(5);
/// Most requests answered before one frame, so that a busy agent cannot keep the window from painting.
const FRAME_REQUESTS: usize = 64;
/// No further request is begun before a frame once they took this long.
const FRAME_SHARE: Duration = Duration::from_millis(50);
/// Agents change nothing until the person has typed nothing for this long: what was typed reaches the font first.
const TYPING: Duration = Duration::from_secs(2);
/// An agent's quit comes this long after its reply, so that the reply is on its way first.
const QUIT_AFTER: Duration = Duration::from_millis(200);
/// A quit that the window has not followed by then is off.
const QUIT_LAPSES: Duration = Duration::from_secs(2);
/// Longest progress message, in characters, and most of them for one call.
const MAX_PROGRESS_MESSAGE: usize = 200;
const MAX_PROGRESS: u32 = 1_000;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Every method agents have, beside `call.*`.
const METHODS: &[&str] = &["agent.folders", "control.methods", "document.inspect", "engine.commands", "engine.execute", "ui.screenshot"];

const NO_INPUT: &str = "agents can't click, type or read the elements of this window: use `engine.execute` (see `control.methods`)";
const WAITS: &str = "the window is waiting for the person (a question, a file window, a save or a drag): try again later";
const TYPES: &str = "the person is typing: try again in a moment";

/// The reply to a request, as it goes on the wire.
fn reply(result: Result<Value, String>) -> Value {
    match result {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(error) => json!({"ok": false, "error": error}),
    }
}

/// By window, the field typed in and whether the person has just left it.
type Fields = Arc<Mutex<HashMap<ViewportId, (egui::Id, bool)>>>;

/// Keeps, for every text field of the app, that something was typed in it until the person leaves it: what a field holds
/// may not be in the font before that. One pass longer, in which the field gives its text over.
fn watch_fields(ctx: &Context, fields: Fields) {
    ctx.on_end_pass(
        "agents-typed",
        Arc::new(move |ui| {
            let ctx = ui.ctx();
            let window = ctx.viewport_id();
            let focused = ctx.memory(|memory| memory.focused());
            let typed = ctx.input(|input| input.events.iter().any(changes_text));
            let mut fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((id, left)) = fields.get_mut(&window)
                && focused != Some(*id)
            {
                if std::mem::replace(left, true) {
                    fields.remove(&window);
                } else {
                    ctx.request_repaint();
                }
            }
            if typed
                && let Some(id) = focused
                && egui::TextEdit::load_state(ctx, id).is_some()
            {
                fields.insert(window, (id, false));
            }
        }),
    );
}

pub(crate) fn changes_text(event: &Event) -> bool {
    use egui::Key::{Backspace, Delete};
    matches!(event, Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Ime(_) | Event::Key { key: Backspace | Delete, pressed: true, .. })
}

/// What cancels a request's command and takes its progress.
struct Work {
    token: Arc<work::Token>,
    report: Option<work::Report>,
}

/// A request on its way to the window.
struct Incoming {
    request: ControlRequest,
    token: Arc<work::Token>,
    /// It is a call, which says how far it is.
    progress: bool,
}

impl Incoming {
    fn plain(request: ControlRequest) -> Incoming {
        Incoming { request, token: work::Token::new(), progress: false }
    }

    fn call(request: ControlRequest, token: Arc<work::Token>) -> Incoming {
        Incoming { request, token, progress: true }
    }

    fn work(&self) -> Work {
        let report: Option<work::Report> = self.progress.then(|| {
            let to = self.request.reply.clone();
            let (last, sent) = (std::cell::Cell::new(None::<Instant>), std::cell::Cell::new(0u32));
            let report: work::Report = Rc::new(move |done: u64, total: u64, message: &str| {
                let now = Instant::now();
                let due = last.get().is_none_or(|last| now.saturating_duration_since(last) >= PROGRESS_INTERVAL);
                if !due || sent.get() >= MAX_PROGRESS {
                    return;
                }
                last.set(Some(now));
                sent.set(sent.get().saturating_add(1));
                let message: String = file_access::told_error(message.to_string()).chars().take(MAX_PROGRESS_MESSAGE).collect();
                let _ = to.send(json!({"progress": {"done": done, "total": total, "message": message}}));
            });
            report
        });
        Work { token: Arc::clone(&self.token), report }
    }
}

/// The requests of the agents signed in, while they are let in.
struct Server {
    requests: Receiver<Incoming>,
    /// Requests that did not fit before the last frame.
    held: VecDeque<Incoming>,
    /// Takes the screenshots and settles replies; the requests come through `requests`.
    channel: ControlChannel,
    shots: u64,
    stop: Arc<AtomicBool>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Server {
    fn start(requests: Receiver<ControlRequest>, ctx: Context) -> std::io::Result<Server> {
        let (to_ui, incoming): (Sender<Incoming>, _) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new().name("agent-calls".into()).spawn(move || calls::forward(&requests, &to_ui, &ctx, &stopped))?;
        Ok(Server { requests: incoming, held: VecDeque::new(), channel: ControlChannel::new(channel().1), shots: 0, stop })
    }

    fn next(&mut self) -> Option<Incoming> {
        self.held.pop_front().or_else(|| self.requests.try_recv().ok())
    }

    /// Writes the pictures that were taken, inside `roots`: they are written frames after their request.
    fn finish(&mut self, finished: Vec<Finished>, roots: &Arc<AutomationRoots>) {
        if finished.is_empty() {
            return;
        }
        let mut write = |path: &str, bytes: &[u8]| file_access::write(Path::new(path), bytes);
        Scope::request(Some(Arc::clone(roots))).run(|| self.channel.finish_captures(finished, &mut write));
    }
}

/// What the window knows of agents.
pub struct Agents {
    link: AgentLink,
    switch: AgentSwitch,
    /// What the file says, as of `read_at`.
    saved: Saved,
    read_at: Instant,
    /// Agents were turned off here and it could not be saved: for this window they are, whatever the file says.
    off: bool,
    /// Why the last change was not saved.
    unsaved: Option<String>,
    /// The settings folder.
    dir: Option<PathBuf>,
    default_folder: Option<PathBuf>,
    /// The folders agents had last. The same ones stay one `Arc`: what is kept for agents is kept by it.
    roots: Option<Arc<AutomationRoots>>,
    /// Why the folders could not be made sure of, and since when agents are kept out for it.
    unsure: Option<(String, Instant)>,
    server: Option<Server>,
    /// When the person last typed, and the time of the last input seen in each window.
    typed: Option<Instant>,
    seen: HashMap<ViewportId, f64>,
    /// The text field of each window that holds typed text the person has not left.
    fields: Fields,
    /// An agent's quit: when it was asked, and whether unsaved work may go.
    quit: Option<(Instant, bool)>,
}

impl Agents {
    /// The agents of a window with the settings folder `dir`.
    pub fn new(dir: Option<PathBuf>, ctx: &Context) -> Agents {
        let wake = ctx.clone();
        let switch = match &dir {
            Some(_) => AgentSwitch::watch(agents::LAUNCHER_ID, move || wake.request_repaint()),
            None => AgentSwitch::fixed(false, false),
        };
        let fields = Fields::default();
        watch_fields(ctx, Arc::clone(&fields));
        let version = format!("{} {}", agents::APP_NAME, env!("CARGO_PKG_VERSION"));
        Agents {
            link: AgentLink::new(dir.clone(), version),
            switch,
            saved: dir.as_deref().map(Saved::read).unwrap_or_default(),
            read_at: Instant::now(),
            off: false,
            unsaved: None,
            dir,
            default_folder: suite::default_folder(agents::APP_NAME),
            roots: None,
            unsure: None,
            server: None,
            typed: None,
            seen: Default::default(),
            fields,
            quit: None,
        }
    }

    /// Reads the file, which another window may have written.
    fn read(&mut self) {
        self.read_at = Instant::now();
        let Some(dir) = &self.dir else { return };
        self.saved = Saved::read(dir);
        self.saved.consent &= !self.off;
    }

    /// Saves a change the person made on the page.
    fn change(&mut self, change: Change) {
        self.read();
        let mut next = self.saved.clone();
        match change {
            Change::Allow(on) => next.consent = on,
            Change::Folder(folder) => {
                // A part of a path would mean another folder with each start of the app.
                let Some(folder) = folder.to_str().filter(|_| folder.is_absolute()) else {
                    self.unsaved = Some("Agents can't use that folder.".to_owned());
                    return;
                };
                (next.settings.read_root, next.settings.write_root) = (folder.to_owned(), folder.to_owned());
            }
            Change::Closed(choice) => {
                next.settings.when_app_closed = match choice {
                    Closed::Start => WhenAppClosed::Launch,
                    Closed::Headless => WhenAppClosed::Headless,
                    Closed::Error => WhenAppClosed::Error,
                }
            }
        }
        let Some(dir) = self.dir.as_deref() else {
            self.unsaved = Some("The app has no settings folder, so agents can't be let in.".to_owned());
            return;
        };
        let written = next.write(dir);
        let turns_off = !next.consent && next.settings == self.saved.settings;
        if written.is_ok() || turns_off {
            self.off = written.is_err();
            self.saved = next;
        }
        self.unsaved = written.err().map(|e| format!("What agents may do was not saved: {e}"));
    }

    /// Starts, moves or stops the server as the settings and the launcher say.
    fn follow(&mut self, ctx: &Context) {
        let now = Instant::now();
        if now.saturating_duration_since(self.read_at) >= READ_AGAIN {
            self.read();
        }
        if let Some((_, since)) = &self.unsure {
            match TRY_AGAIN.checked_sub(now.saturating_duration_since(*since)).filter(|left| !left.is_zero()) {
                Some(left) => ctx.request_repaint_after(left),
                None => self.unsure = None,
            }
        }
        let allowed = self.switch.allows(self.saved.consent) && self.unsure.is_none();
        let update = self.link.sync(allowed.then_some(&self.saved.settings), &WindowHost::of(ctx));
        if update.stopped {
            self.server = None;
        }
        if update.changed
            && let Some((why, _)) = &self.unsure
        {
            self.link.note(LinkProblem::App(why.clone()));
        }
        if self.link.status().port.is_none() {
            self.server = None;
            return;
        }
        if update.changed {
            let folders = self.saved.settings.folders_with(self.default_folder.as_deref());
            let roots = agents::roots(&folders, self.dir.as_deref()).or_else(|why| {
                self.link.note(LinkProblem::App(format!("Agents can't open or save files: {why}")));
                AutomationRoots::for_agents(None, None, self.dir.as_deref())
            });
            match roots {
                Ok(roots) if self.roots.as_ref().is_some_and(|old| **old == *roots) => {}
                Ok(roots) => self.roots = Some(roots),
                // Not even no folder at all could be made sure of: no request runs, and the next frame stops the server.
                Err(why) => {
                    self.server = None;
                    self.unsure = Some((why, now));
                    ctx.request_repaint();
                    return;
                }
            }
        }
        if let Some(requests) = update.requests {
            match Server::start(requests, ctx.clone()) {
                Ok(server) => self.server = Some(server),
                Err(why) => self.link.note(LinkProblem::App(format!("Agents can't connect: {why}"))),
            }
        }
    }

    /// What the page shows.
    fn shown(&self) -> Shown {
        let settings = &self.saved.settings;
        Shown {
            on: self.switch.allows(self.saved.consent),
            launcher_decides: self.switch.mcp_flag(),
            folder: settings.write_folder().or_else(|| self.default_folder.clone()),
            closed: match settings.when_app_closed {
                WhenAppClosed::Launch => Closed::Start,
                WhenAppClosed::Headless => Closed::Headless,
                WhenAppClosed::Error => Closed::Error,
            },
            problem: self.unsaved.clone().or_else(|| self.link.status().problem.as_ref().map(ToString::to_string)),
        }
    }

    /// Notes when the person types, in any window.
    fn watch_typing(&mut self, ctx: &Context, windows: impl Iterator<Item = ViewportId>) {
        for window in windows {
            let (time, typed) = ctx.input_for(window, |input| {
                let typed = |event: &Event| matches!(event, Event::Text(_) | Event::Paste(_) | Event::Ime(_) | Event::Key { pressed: true, .. });
                (input.time, input.events.iter().any(typed))
            });
            // A window at rest keeps the input of its last frame.
            if self.seen.insert(window, time) != Some(time) && typed {
                self.typed = Some(Instant::now());
            }
        }
    }

    /// The end of a UI pass: screenshots due are issued.
    pub fn after_ui(&mut self, ctx: &Context) {
        let (Some(server), Some(roots)) = (&mut self.server, &self.roots) else { return };
        let host = WindowHost::of(ctx);
        server.channel.captures.note_pass();
        let finished = server.channel.captures.issue(&host, craft::ui::runtime::motion::now(), None);
        server.finish(finished, roots);
    }

    /// Before the frame: the page's changes, the server, and the requests that came in.
    pub fn serve(&mut self, app: &mut App, ctx: &Context) {
        let changes = glyphcraft_kit::agents::take(ctx);
        for change in changes {
            self.change(change);
        }
        // Every window of the system: the app's, its parts' and pulled-out panels.
        let windows: Vec<ViewportId> = ctx.input(|input| input.raw.viewports.keys().copied().collect());
        let windows: Vec<ViewportId> = windows.into_iter().filter(|viewport| crate::windows::is_there(ctx, *viewport)).collect();
        self.watch_typing(ctx, windows.into_iter());
        self.quit_when_due(app);
        self.follow(ctx);
        self.answer(app, ctx);
        let shown = self.shown();
        if glyphcraft_kit::agents::shown(ctx).as_ref() != Some(&shown) {
            glyphcraft_kit::agents::show(ctx, shown);
            ctx.request_repaint();
        }
    }

    fn answer(&mut self, app: &mut App, ctx: &Context) {
        let Some(mut server) = self.server.take() else { return };
        let host = WindowHost::of(ctx);
        server.channel.captures.note_windows(&host, None);
        let finished = server.channel.captures.drain(craft::ui::runtime::motion::now(), None);
        if let Some(roots) = &self.roots {
            server.finish(finished, roots);
        }
        let mut answered = 0;
        let began = Instant::now();
        while answered < FRAME_REQUESTS && (answered == 0 || began.elapsed() < FRAME_SHARE) {
            let Some(incoming) = server.next() else { break };
            if answered == 0 {
                // Agents may have been turned off in another window since the file was read.
                // What changed there counts from the next frame's start, so the request waits for it.
                let before = self.saved.clone();
                self.read();
                if !self.switch.allows(self.saved.consent) || self.saved != before {
                    server.held.push_front(incoming);
                    ctx.request_repaint();
                    break;
                }
            }
            answered += 1;
            let request = &incoming.request;
            let late = request.deadline.is_some_and(|deadline| craft::ui::runtime::motion::now() >= deadline);
            let result = if late || !request.dispatch.start() {
                Err(expired_error().to_string())
            } else if incoming.token.is_cancelled() {
                Err("cancelled".to_owned())
            } else if let Some(roots) = self.roots.clone() {
                if request.method == "ui.screenshot" {
                    match shot(app, &roots, &request.params) {
                        Ok((params, window)) => {
                            server.shots = server.shots.wrapping_add(1);
                            let wait = settle_ms(ctx.global_style().animation_time);
                            let answer = Reply::screenshot(server.shots, params, window);
                            server.channel.settle(incoming.request, answer, None, wait);
                            continue;
                        }
                        Err(e) => Err(e),
                    }
                } else {
                    let typing = self.typed.is_some_and(|at| at.elapsed() < TYPING);
                    let ask = Ask { roots, work: Some(incoming.work()), typing, fields: Arc::clone(&self.fields) };
                    ask.run(app, &request.method, &request.params, &mut self.quit)
                }
            } else {
                Err("agents can't use this window at the moment".to_owned())
            };
            server.channel.settle(incoming.request, Reply::from_result(result), None, 0.0);
        }
        if answered > 0 || server.channel.waiting() > 0 || !server.held.is_empty() {
            ctx.request_repaint();
        }
        self.server = Some(server);
    }

    /// Ends the app for an agent's quit, unless something came in the way since.
    fn quit_when_due(&mut self, app: &mut App) {
        let Some((asked, discard)) = self.quit else { return };
        let passed = asked.elapsed();
        if passed < QUIT_AFTER {
            app.ctx.request_repaint_after(QUIT_AFTER.saturating_sub(passed));
        } else if passed >= QUIT_LAPSES {
            // Nobody is closing the app later because of this.
            (self.quit, app.gone) = (None, false);
        } else {
            // Asked again in every frame until the app is gone: the person may have gone on meanwhile.
            let typing = self.typed.is_some_and(|at| at.elapsed() < TYPING);
            // The quit under way is not itself in the way of it.
            let ending = std::mem::take(&mut app.gone);
            if typing || may_quit(app, &self.fields, discard).is_err() {
                self.quit = None;
            } else {
                app.gone = true;
                if ending {
                    app.ctx.request_repaint();
                } else {
                    app.end();
                }
            }
        }
    }
}

/// The names of the fonts and projects with unsaved work, undone steps among it.
fn unsaved(app: &App) -> Vec<String> {
    let fonts = app.session.documents().iter().filter(|doc| doc.modified() || !doc.history.redo.is_empty()).map(engine::DocState::shown_name);
    let projects = app.session.projects().iter().filter(|project| project.modified()).map(|_| "a project".to_owned());
    fonts.chain(projects).collect()
}

/// What is typed in the windows' fields and not in its font yet.
fn held_texts(app: &App, fields: &Fields) -> Vec<HeldText> {
    let mut fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // A field of a window that is closed holds nothing any more.
    fields.retain(|viewport, _| crate::windows::is_there(&app.ctx, *viewport));
    let mut held = Vec::new();
    // Every window of the system with a typed field, also a font's information and a panel pulled out. One that no font's
    // window is known for counts for every open font.
    for viewport in fields.keys() {
        let window = app
            .all()
            .find(|window| window.viewport.unwrap_or(ViewportId::ROOT) == *viewport || window.viewports.values().any(|at| at == viewport))
            .or_else(|| app.owner(&app.ctx, *viewport).and_then(|owner| app.all().find(|window| window.id == owner)));
        let documents = match window.and_then(|window| window.font) {
            Some(document) => vec![document],
            None if app.session.documents().is_empty() => vec![0],
            None => app.session.documents().iter().map(|doc| doc.id).collect(),
        };
        held.extend(documents.into_iter().map(|document| HeldText { document, name: "text in a field".to_owned() }));
    }
    for window in app.all() {
        let document = window.font.unwrap_or(0);
        held.extend(window.parts.held_texts().into_iter().map(|name| HeldText { document, name }));
        // What an open dialog holds goes with its font, also where the person has left the field.
        if window.open.iter().any(|part| list::surface(part).is_some_and(|surface| surface.kind.asks())) {
            held.push(HeldText { document, name: "an open dialog".to_owned() });
        }
    }
    held
}

/// Whether an agent may end the app now: the names of the fonts whose unsaved work goes with it.
fn may_quit(app: &App, fields: &Fields, discard: bool) -> Result<Vec<String>, String> {
    let asks = |part: &&str| *part == SETTINGS || list::surface(part).is_some_and(|surface| surface.kind.asks());
    if app.waits() || app.all().any(|window| window.open.iter().any(asks)) {
        return Err("app.quit: Settings, a dialog or a question is open, and only the person closes it".to_owned());
    }
    // A save that runs beside the window is finished first, whatever is given up.
    if !app.works.is_empty() {
        return Err("app.quit: a command is running on a font: try again in a moment".to_owned());
    }
    if !app.saves.is_empty() {
        return Err("app.quit: a font is being saved: try again in a moment".to_owned());
    }
    if app.aside.is_some() {
        return Err("app.quit: an export is running: try again in a moment".to_owned());
    }
    let mut unsaved = unsaved(app);
    unsaved.extend(held_texts(app, fields).into_iter().map(|text| format!("typed {}", text.name)));
    if !discard && !unsaved.is_empty() {
        return Err(format!("app.quit: unsaved work in {}: save it, or pass `discard` to lose it", unsaved.join(", ")));
    }
    Ok(unsaved)
}

/// What a screenshot takes and of which window. Its path is inside the folder.
fn shot(app: &mut App, roots: &Arc<AutomationRoots>, params: &Value) -> Result<(ScreenshotParams, ViewportId), String> {
    let mut params = params.clone();
    Scope::request(Some(Arc::clone(roots)))
        .run(|| {
            let window = crate::control::window_of(app, &mut params)?;
            let mut shot = ScreenshotParams::from_params(&params)?;
            // A picture never takes the place of a font source.
            if shot.path.as_deref().is_some_and(|path| !path.to_ascii_lowercase().ends_with(".png")) {
                return Err("`path` ends in .png".to_owned());
            }
            if let Some(path) = &shot.path {
                let resolved = roots.resolved(path, Access::Write)?;
                shot.path = Some(resolved.to_str().ok_or("`path` is not UTF-8")?.to_owned());
            }
            Ok((shot, window))
        })
        .map_err(|e: String| file_access::told_error(format!("ui.screenshot: {e}")))
}

/// What a request runs with.
struct Ask {
    roots: Arc<AutomationRoots>,
    work: Option<Work>,
    typing: bool,
    fields: Fields,
}

impl Ask {
    /// Answers one request inside the folders, and says no more than an agent may know.
    fn run(self, app: &mut App, method: &str, params: &Value, quit: &mut Option<(Instant, bool)>) -> Result<Value, String> {
        let command = params.get("command").and_then(Value::as_str).filter(|_| method == "engine.execute");
        let told = command.unwrap_or(method);
        Scope::request(Some(Arc::clone(&self.roots))).run(|| {
            let result = match method {
                "engine.execute" => self.execute(app, params, quit),
                "engine.commands" => {
                    let specs = engine::command_specs().iter();
                    let listed: Vec<Value> = specs.filter_map(|spec| serde_json::to_value(spec.info(&app.session)).ok()).collect();
                    Ok(json!({ "commands": listed }))
                }
                "document.inspect" => Ok(app.session.inspect()),
                "control.methods" => Ok(json!({"methods": METHODS.iter().chain(calls::CALLS).collect::<Vec<_>>(), "later": []})),
                "agent.folders" => {
                    let shown = |path: Option<&Path>| path.map(|p| p.to_string_lossy().into_owned());
                    Ok(json!({"read_folder": shown(self.roots.read_root()), "write_folder": shown(self.roots.write_root())}))
                }
                _ if method.starts_with("ui.") || method.starts_with("app.") => Err(format!("{method}: {NO_INPUT}")),
                _ => Err(format!("unknown method `{method}` (see control.methods)")),
            };
            file_access::tell(told, result)
        })
    }

    fn execute(&self, app: &mut App, params: &Value, quit: &mut Option<(Instant, bool)>) -> Result<Value, String> {
        let command = params.get("command").and_then(Value::as_str).ok_or("engine.execute: `command` (a command id) is required")?;
        let params = params.get("params").filter(|params| !params.is_null()).cloned().unwrap_or_else(|| json!({}));
        // A dialog of the engine stays open for later requests, and the window neither shows nor closes it.
        if command.starts_with("dialog.") {
            return Err(format!("{command}: run the command with its parameters instead of its dialog"));
        }
        let changes = engine::find_command(command).is_none_or(|spec| spec.journal);
        if changes {
            if app.gone || quit.is_some() {
                return Err("the app is closing".to_owned());
            }
            if self.typing {
                return Err(TYPES.to_owned());
            }
        }
        if command == "app.quit" {
            let discard = params.get("discard").and_then(Value::as_bool) == Some(true);
            let lost = may_quit(app, &self.fields, discard)?;
            *quit = Some((Instant::now(), discard));
            app.ctx.request_repaint();
            return Ok(json!({"quitting": true, "discarded": lost}));
        }
        let interaction = app.session.interaction().is_some();
        if changes
            && (app.closing.is_some()
                || !app.asking.is_empty()
                || app.files.is_open()
                || !app.saves.is_empty()
                || !app.works.is_empty()
                || interaction)
        {
            return Err(WAITS.to_owned());
        }
        let mut done = Err(format!("internal error (please report it): `{command}` was stopped"));
        let held = held_texts(app, &self.fields);
        app.session.hold_texts(held);
        app.step(command, |app| {
            // A step of an agent's is made in no letter the person works in.
            if changes {
                app.work_here();
                app.session.work_in(None);
            }
            // Only the request's own command is judged, not what the app does with its result.
            app.session.set_for_agent(true);
            done = match &self.work {
                Some(work) => work::with(Arc::clone(&work.token), work.report.clone(), || app.execute(command, &params)),
                None => app.execute(command, &params),
            };
            app.session.set_for_agent(false);
            app.follow_changes();
            app.note_steps();
        });
        app.session.set_for_agent(false);
        app.session.hold_texts(Vec::new());
        // What shows a change that is not in the font yet would wait for a request that may never come.
        if !interaction && app.session.interaction().is_some() {
            let cancelled = app.session.cancel();
            done = Err(match cancelled {
                Ok(()) => format!("{command}: agents can't use a command that leaves a preview open"),
                Err(e) => e.to_string(),
            });
        }
        app.settle();
        app.ctx.request_repaint();
        done
    }
}
