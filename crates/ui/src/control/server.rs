//! The control channel's transport and its UI-thread side.
//!
//! A request can carry a `cancelKey`, by which `control.cancel` on another connection cancels it, and `progress: true`,
//! for which progress lines go out before its reply. `control.cancel` is answered by the connection's own thread, so
//! it works while the UI thread runs the request.
//!
//! Transport: JSON lines on a loopback TCP port. Connections are read on their own threads; each request becomes a
//! `craft::automation` [`ControlRequest`] with the reply deadline, and the UI thread is woken. Only requests are
//! read: a line must be a JSON object with a string `method`, or the connection gets one error reply and is closed,
//! so the body of an HTTP request a web page sends to the port never runs. There is no authentication
//! (`docs/control-protocol.md`): the listener is on only when the app is started with `--control`. Agents a person let
//! into the window (`agents.rs`) come through the suite's server instead, which has them sign in, and `calls.rs`.
//!
//! UI thread: [`ControlChannel`] hands over the requests between frames ([`logic`]); window input replies wait until
//! the passes have carried the input, screenshots go through the channel's capture queue, and `ui.wait` replies are
//! parked until their frames have passed or the window is idle ([`after_ui`]). A request that reads the windows'
//! elements is parked until its frames have been drawn, and runs before the next one ([`logic`]).

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use craft::automation::control::{ControlChannel, ControlRequest, REPLY_DEADLINE, Reply, expired_error};
use craft::automation::screenshot::{ScreenshotParams, settle_ms};
use craft::ui::runtime::motion;
use craft::ui::runtime::windows::WindowHost;
use glyphcraft_engine::file_access;
use glyphcraft_engine::work::{self, Token};
use serde_json::{Value, json};

use super::wait::{self, Wait};
use super::{Answer, Input, Work, answer, elements, reply, screenshot};
use crate::app::GlyphCraftApp;

/// Longest request line accepted.
const MAX_LINE: u64 = 4 << 20;
/// Most connections served at once.
const MAX_CONNECTIONS: usize = 16;
/// A connection that sends nothing for this long is closed, so idle clients cannot hold every slot.
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// Most requests answered before one frame, so a busy client cannot keep the window from painting.
const FRAME_REQUESTS: usize = 64;
/// Longest `cancelKey`, in bytes.
const MAX_CANCEL_KEY: usize = 128;
/// Most progress lines sent for one request, and the least time between two of them.
const MAX_PROGRESS: u32 = 1_000;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
/// Longest progress message, in characters.
const MAX_PROGRESS_MESSAGE: usize = 200;
/// How long a request that reads the windows' elements waits for frames, which a hidden window does not draw.
const ELEMENTS_TIMEOUT: Duration = Duration::from_secs(10);
/// The input cancelled error, for replies whose input the window host withdrew.
const INPUT_CANCELLED: &str = "input cancelled: the window dropped the queued input";

/// What cancels the requests that run or wait, by `cancelKey`.
type Running = Arc<Mutex<HashMap<String, Arc<Token>>>>;

/// A request on its way to the UI thread.
pub(super) struct Incoming {
    request: ControlRequest,
    token: Arc<Token>,
    progress: bool,
    /// The connection may give the request up while it runs; its key stands until both are through with it. Dropped
    /// before the reply goes out, so the client can use the key again.
    registered: Option<Arc<Registered>>,
}

impl Incoming {
    /// A request without progress that nothing cancels.
    pub(super) fn plain(request: ControlRequest) -> Incoming {
        Incoming { request, token: Token::new(), progress: false, registered: None }
    }

    /// A request that `token` cancels and that says how far it is.
    pub(super) fn call(request: ControlRequest, token: Arc<Token>) -> Incoming {
        Incoming { request, token, progress: true, registered: None }
    }

    /// Whether the request may still run.
    #[cfg(test)]
    pub(super) fn starts(&self) -> bool {
        self.request.dispatch.start()
    }

    /// What cancels the request's command and takes its progress.
    pub(super) fn work(&self) -> Work {
        let report: Option<work::Report> = self.progress.then(|| {
            let to = self.request.reply.clone();
            let (last, sent) = (Cell::new(None::<Instant>), Cell::new(0u32));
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

/// The listener and the requests and replies waiting on the UI thread.
pub struct Server {
    /// The address of this file's listener; `None` when the requests come through the suite's server.
    addr: Option<SocketAddr>,
    requests: Receiver<Incoming>,
    /// Requests that wait until what the person did has settled, oldest first.
    pub(super) held: VecDeque<Incoming>,
    /// Settles replies and takes screenshots; the requests come through `requests`.
    channel: ControlChannel,
    /// Replies waiting for their window input to run: where each goes and what it says.
    after_input: Vec<(Sender<Value>, Value)>,
    /// `ui.wait` replies waiting for frames or for the window to go idle.
    waits: Vec<Waiting>,
    /// Requests that read the windows' elements, waiting for frames, oldest first: when each arrived and the frames
    /// drawn since.
    elements: Vec<(Incoming, Instant, u64)>,
    next_token: u64,
    stop: Arc<AtomicBool>,
}

/// A parked `ui.wait`: where the reply goes, what it waits for, when it arrived and the frames drawn since.
struct Waiting {
    reply: Sender<Value>,
    token: Arc<Token>,
    registered: Option<Arc<Registered>>,
    wait: Wait,
    since: Instant,
    frames: u64,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // The accept loop blocks in `accept`: a connection wakes it to see the flag.
        if let Some(addr) = &self.addr {
            let _ = TcpStream::connect_timeout(addr, Duration::from_millis(500));
        }
    }
}

impl Server {
    /// Takes the requests of agents from the suite's server.
    pub fn agents(requests: Receiver<ControlRequest>, ctx: egui::Context) -> std::io::Result<Server> {
        let (to_ui, incoming) = channel::<Incoming>();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new().name("agent-calls".into()).spawn(move || super::calls::forward(&requests, &to_ui, &ctx, &stopped))?;
        Ok(Server::new(None, incoming, stop))
    }

    /// Serves `listener`; `ctx` is woken when a request arrives. Answers its address too.
    pub fn start(listener: TcpListener, ctx: egui::Context) -> std::io::Result<(Server, SocketAddr)> {
        let addr = listener.local_addr()?;
        let (to_ui, requests) = channel::<Incoming>();
        let running = Running::default();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let open = Arc::new(AtomicUsize::new(0));
        std::thread::Builder::new().name("control-accept".into()).spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                let stream = match stream {
                    Ok(stream) => stream,
                    Err(e) => {
                        // Out of file descriptors and the like: wait instead of spinning.
                        log::error!("control channel: cannot accept a connection: {e}");
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    }
                };
                if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    open.fetch_sub(1, Ordering::SeqCst);
                    let _ = refuse(stream, "too many connections; closing the connection");
                    continue;
                }
                let (to_ui, ctx, slot, running) = (to_ui.clone(), ctx.clone(), Arc::clone(&open), Arc::clone(&running));
                let spawned = std::thread::Builder::new().name("control-connection".into()).spawn(move || {
                    let _ = serve(stream, &to_ui, &ctx, &running);
                    slot.fetch_sub(1, Ordering::SeqCst);
                });
                if spawned.is_err() {
                    // The closure never ran, so give the slot back here.
                    open.fetch_sub(1, Ordering::SeqCst);
                    log::error!("control channel: cannot start a thread for a connection");
                }
            }
        })?;
        Ok((Server::new(Some(addr), requests, stop), addr))
    }

    fn new(addr: Option<SocketAddr>, requests: Receiver<Incoming>, stop: Arc<AtomicBool>) -> Server {
        Server {
            addr,
            requests,
            held: VecDeque::new(),
            channel: ControlChannel::new(channel().1),
            after_input: Vec::new(),
            waits: Vec::new(),
            elements: Vec::new(),
            next_token: 0,
            stop,
        }
    }

    /// Whether replies wait on frames.
    pub fn waiting(&self) -> bool {
        !self.after_input.is_empty() || self.channel.waiting() > 0 || !self.waits.is_empty() || !self.elements.is_empty()
    }

    /// Whether nothing but `ui.wait` replies waits on frames.
    fn others_idle(&self) -> bool {
        self.after_input.is_empty() && self.channel.waiting() == 0 && self.elements.is_empty()
    }
}

fn refuse(mut stream: TcpStream, why: &str) -> std::io::Result<()> {
    writeln!(stream, "{}", json!({"id": null, "ok": false, "error": why}))
}

/// Reads one connection's requests, one line each, and writes each reply with the request's `id`.
fn serve(stream: TcpStream, to_ui: &Sender<Incoming>, ctx: &egui::Context, running: &Running) -> std::io::Result<()> {
    stream.set_read_timeout(Some(IDLE_TIMEOUT))?;
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = Vec::new();
        let read = (&mut reader).take(MAX_LINE + 1).read_until(b'\n', &mut line)?;
        if read == 0 {
            return Ok(());
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let request = match std::str::from_utf8(&line).ok().and_then(|text| serde_json::from_str::<Value>(text).ok()) {
            Some(v) if line.len() as u64 <= MAX_LINE && v.get("method").is_some_and(Value::is_string) => v,
            _ => {
                let why = "a request is one line holding a JSON object with a string `method`, at most 4 MiB; closing the connection";
                return refuse(writer, why);
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request.get("method").and_then(Value::as_str).unwrap_or_default();
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        if method == "control.cancel" {
            writeln!(writer, "{}", super::with_id(reply(cancel(running, &params)), &id))?;
            continue;
        }
        let token = Token::new();
        let registered = match request.get("cancelKey") {
            None | Some(Value::Null) => None,
            Some(key) => match Registered::new(running, key, &token) {
                Ok(registered) => Some(Arc::new(registered)),
                Err(e) => {
                    writeln!(writer, "{}", super::with_id(reply(Err(e)), &id))?;
                    continue;
                }
            },
        };
        let progress = request.get("progress").and_then(Value::as_bool).unwrap_or(false);
        let (request, replies) = ControlRequest::new(method, params);
        let request = request.with_deadline();
        let dispatch = request.dispatch.clone();
        if to_ui.send(Incoming { request, token, progress, registered: registered.clone() }).is_err() {
            return refuse(writer, "the app is shutting down; closing the connection");
        }
        ctx.request_repaint();
        let answer = loop {
            match replies.recv_timeout(REPLY_DEADLINE) {
                Ok(line) if line.get("ok").is_none() && line.get("progress").is_some() => writeln!(writer, "{}", super::with_id(line, &id))?,
                Ok(answer) => break answer,
                Err(_) => break json!({"ok": false, "error": dispatch.give_up()}),
            }
        };
        drop(registered);
        writeln!(writer, "{}", super::with_id(answer, &id))?;
    }
}

/// A request that `control.cancel` finds by its key, until it is dropped.
struct Registered(Running, String);

impl Registered {
    fn new(running: &Running, key: &Value, token: &Arc<Token>) -> Result<Registered, String> {
        let key = key.as_str().filter(|key| !key.is_empty() && key.len() <= MAX_CANCEL_KEY);
        let key = key.ok_or_else(|| format!("`cancelKey` is a string of at most {MAX_CANCEL_KEY} bytes"))?;
        let mut tokens = running.lock().unwrap_or_else(PoisonError::into_inner);
        if tokens.contains_key(key) {
            return Err("another running request has this `cancelKey`".into());
        }
        tokens.insert(key.to_string(), Arc::clone(token));
        Ok(Registered(Arc::clone(running), key.to_string()))
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.1);
    }
}

/// `{key}` → `{cancelled}`: cancels the request running or waiting under the key; false when there is none or it can no
/// longer be cancelled.
fn cancel(running: &Running, params: &Value) -> Result<Value, String> {
    let key = params.get("key").and_then(Value::as_str).ok_or("control.cancel: `key` (the `cancelKey` of a request) is required")?;
    let token = running.lock().unwrap_or_else(PoisonError::into_inner).get(key).cloned();
    Ok(json!({"cancelled": token.is_some_and(|token| token.cancel())}))
}

/// The next request that is still wanted; a request that waited past its deadline, or whose connection gave it up, is
/// answered and skipped. Unless `all` may run, one that does more than read waits.
fn next_request(server: &mut Server, all: bool) -> Option<Incoming> {
    loop {
        let held = if all { server.held.pop_front() } else { None };
        let incoming = held.or_else(|| server.requests.try_recv().ok())?;
        let request = &incoming.request;
        if !all && !super::only_reads(&request.method, &request.params) {
            server.held.push_back(incoming);
            continue;
        }
        if request.deadline.is_some_and(|deadline| motion::now() >= deadline) || !request.dispatch.start() {
            let reply = request.reply.clone();
            drop(incoming);
            let _ = reply.send(json!({"ok": false, "error": expired_error()}));
            continue;
        }
        return Some(incoming);
    }
}

/// Answers the requests that arrived, and the captures that finished, before the frame.
pub fn logic(app: &mut GlyphCraftApp, ctx: &egui::Context) {
    let Some(mut server) = app.control.server.take() else { return };
    let host = WindowHost::of(ctx);
    server.channel.captures.note_windows(&host, None);
    let finished = server.channel.captures.drain(motion::now(), None);
    if !finished.is_empty() {
        screenshot::finish(finished);
        // The requests answered below may draw from what was written.
        app.session.wrote_files();
    }
    if super::drop_input(app) {
        for (to, _) in server.after_input.drain(..) {
            let _ = to.send(json!({"ok": false, "error": INPUT_CANCELLED}));
        }
    }
    let all = super::may_answer(app);
    answer_elements(app, &mut server, all);
    let mut answered = 0;
    while answered < FRAME_REQUESTS
        && !super::waits_for_pass(app)
        && let Some(incoming) = next_request(&mut server, all)
    {
        answered += 1;
        let request = &incoming.request;
        if incoming.token.is_cancelled() {
            drop(incoming.registered);
            settle(&mut server, incoming.request, Err("cancelled".into()), 0);
            continue;
        }
        app.control.work = Some(incoming.work());
        let answered_now = answer(app, &request.method, &request.params);
        app.control.work = None;
        match answered_now {
            Answer::Reply(result) => {
                drop(incoming.registered);
                settle(&mut server, incoming.request, result, app.control.queued);
            }
            Answer::Elements => server.elements.push((incoming, motion::now(), 0)),
            Answer::Screenshot(path, window) => {
                server.next_token = server.next_token.wrapping_add(1);
                let settle = settle_ms(ctx.global_style().animation_time);
                let mut params = ScreenshotParams::default();
                params.path = path;
                server.channel.settle(incoming.request, Reply::screenshot(server.next_token, params, window), None, settle);
            }
            Answer::Wait(wait) => {
                let token = Arc::clone(&incoming.token);
                let (reply, registered) = (request.reply.clone(), incoming.registered);
                server.waits.push(Waiting { reply, token, registered, wait, since: motion::now(), frames: 0 });
            }
        }
    }
    if answered == FRAME_REQUESTS || server.waiting() || !server.held.is_empty() {
        ctx.request_repaint();
    }
    app.control.server = Some(server);
}

/// Sends a request's reply: now, or once the window input it queued has run.
fn settle(server: &mut Server, request: ControlRequest, result: Result<Value, String>, queued: usize) {
    match result {
        Ok(value) if queued > 0 => server.after_input.push((request.reply.clone(), reply(Ok(value)))),
        result => server.channel.settle(request, Reply::from_result(result), None, 0.0),
    }
}

/// Runs the requests that read the windows' elements and whose frames have been drawn. One at a time: the input a
/// click or a change queues runs before the next one looks for its element. Unless `all` may run, those that do more than
/// read wait.
fn answer_elements(app: &mut GlyphCraftApp, server: &mut Server, all: bool) {
    loop {
        // A change that is under way goes on before anything else.
        let reads = |(incoming, ..): &(Incoming, Instant, u64)| super::only_reads(&incoming.request.method, &incoming.request.params);
        let at = if all { Some(0) } else { server.elements.iter().position(reads).filter(|_| !super::unfinished(app)) };
        let Some((at, (incoming, since, frames))) = at.and_then(|at| Some((at, server.elements.get(at)?))) else { return };
        let cancelled = incoming.token.is_cancelled();
        let late = motion::now().saturating_duration_since(*since) >= ELEMENTS_TIMEOUT;
        let drawn = *frames >= elements::FRAMES;
        let idle = app.control.window.as_ref().is_none_or(WindowHost::injected_idle);
        if !(cancelled || late || drawn && idle) {
            return;
        }
        if !server.after_input.is_empty() {
            return;
        }
        let dropped = super::unfinished(app) && app.control.window.as_ref().is_some_and(WindowHost::take_injected_withdrawn);
        let (incoming, ..) = server.elements.remove(at);
        let request = &incoming.request;
        app.control.queued = 0;
        let result = if cancelled {
            Err("cancelled".into())
        } else if dropped {
            Err(INPUT_CANCELLED.into())
        } else if drawn {
            super::run(app, &request.method, &request.params)
        } else {
            Err(format!("{}: the window draws no frames (it is hidden or minimized)", request.method))
        };
        if cancelled || dropped || !drawn {
            app.control.stage = None;
        }
        if super::unfinished(app) {
            server.elements.insert(0, (incoming, motion::now(), 0));
            return;
        }
        drop(incoming.registered);
        settle(server, incoming.request, result, app.control.queued);
    }
}

/// The end of a UI pass: screenshots due are issued, and replies waiting on window input go out once it has run.
pub fn after_ui(app: &mut GlyphCraftApp, ctx: &egui::Context) {
    let input_idle = app.control.input == Input::Idle;
    let dropped = std::mem::take(&mut app.control.dropped);
    let Some(server) = app.control.server.as_mut() else { return };
    let host = WindowHost::of(ctx);
    server.channel.captures.note_pass();
    let finished = server.channel.captures.issue(&host, motion::now(), None);
    screenshot::finish(finished);
    if !server.after_input.is_empty() {
        // Escape closes a dialog's window on the press: the release would wait for a pass of that window forever.
        let closed = app.control.queued_in.is_some_and(|window| window != egui::ViewportId::ROOT && !host.is_open(window));
        if host.take_injected_withdrawn() || dropped {
            for (to, _) in server.after_input.drain(..) {
                let _ = to.send(json!({"ok": false, "error": INPUT_CANCELLED}));
            }
        } else if closed || host.injected_idle_at_pass_end() {
            if closed {
                app.control.queued_in = None;
                host.cancel_injected();
            }
            for (to, value) in server.after_input.drain(..) {
                let _ = to.send(value);
            }
        }
    }
    for (_, _, frames) in &mut server.elements {
        *frames = frames.saturating_add(1);
    }
    if !server.waits.is_empty() {
        let idle = input_idle && host.injected_idle() && server.others_idle();
        let now = motion::now();
        server.waits.retain_mut(|waiting| {
            waiting.frames = waiting.frames.saturating_add(1);
            if waiting.token.is_cancelled() {
                waiting.registered = None;
                let _ = waiting.reply.send(reply(Err("cancelled".into())));
                return false;
            }
            let elapsed = now.saturating_duration_since(waiting.since);
            let settled = waiting.wait.settled(waiting.frames, idle);
            if settled || elapsed >= waiting.wait.timeout {
                waiting.registered = None;
                let _ = waiting.reply.send(reply(Ok(wait::result(waiting.frames, idle, !settled, elapsed))));
                return false;
            }
            true
        });
    }
    if server.waiting() {
        ctx.request_repaint();
    }
}
