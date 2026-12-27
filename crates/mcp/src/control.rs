//! The control channel without a window: `glyphcraft-cli control --listen PORT`.
//!
//! Serves the methods of `docs/control-protocol.md` that need no window over an engine session: `engine.execute`,
//! `engine.queries`, `engine.commands`, `document.inspect`, `events.list`, `events.clear`, `events.subscribe`, `events.unsubscribe`,
//! `control.cancel`, `control.methods` and the live previews (`interaction.*`).
//! A headless backend also answers the `edit.*` methods of the pointer tools ([`glyphcraft_editing::METHODS`]). The `ui.*` methods answer that they need the running app. The wire format, line limit, `cancelKey`, `progress`
//! and error replies are those of the window server (`crates/ui/src/control/server.rs`).
//!
//! Two layers, so the transport can be swapped (a token handshake, another socket):
//! - [`Control`] turns one request into one reply. It knows nothing of sockets. It applies the [`Policy`] and the
//!   automation roots of the wrapped [`Server`], and runs the command under a cancel token and a progress reporter.
//! - [`serve`] is the transport: JSON lines on a loopback TCP port. Connection threads read and validate lines and
//!   answer `control.cancel` themselves; requests go to the calling thread, which owns the engine session and runs
//!   them one at a time. Each connection has a writer thread: replies, progress lines and pushed events reach the
//!   socket through it in the order they were made, so a slow client never holds up the session.
//!
//! There is no authentication: the listener is on only when the user starts it.

use std::cell::Cell;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use glyphcraft_engine::events::ListQuery;
use glyphcraft_engine::file_access;
use glyphcraft_engine::guard;
use glyphcraft_engine::work::{self, Token};
use serde_json::{Value, json};

use crate::Server;
use crate::backend::{Live, NEEDS_APP};

/// Longest request line accepted, in bytes.
pub const MAX_LINE: u64 = 4 << 20;
/// Most connections served at once.
pub const MAX_CONNECTIONS: usize = 16;
/// A connection that sends nothing for this long is closed, so idle clients cannot hold every slot. A subscriber
/// (`events.subscribe`) only listens, and stays.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// A line the client does not take for this long closes the connection.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
/// A subscriber with more pushed events than this not yet written to its socket is dropped.
pub const MAX_UNSENT_EVENTS: usize = 10_000;
/// Most event kinds one `events.subscribe` names, and the longest kind name in bytes.
const MAX_KINDS: usize = 32;
const MAX_KIND_LEN: usize = 64;
/// Longest `cancelKey`, in bytes.
pub const MAX_CANCEL_KEY: usize = 128;
/// Most progress lines sent for one request, and the least time between two of them.
pub const MAX_PROGRESS: u32 = 1_000;
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
/// Longest progress message, in characters.
const MAX_PROGRESS_MESSAGE: usize = 200;
/// The least time between two calls of [`crate::Backend::idle`] while no request comes.
pub const MIN_IDLE: Duration = Duration::from_millis(20);
/// Default port: the one the window app and `mcp --connect` use.
pub const DEFAULT_PORT: u16 = 7985;

/// The methods this server answers itself.
const METHODS: &[&str] = &[
    "engine.execute",
    "engine.queries",
    "engine.commands",
    "document.inspect",
    "events.list",
    "events.clear",
    "events.subscribe",
    "events.unsubscribe",
    "control.cancel",
    "control.methods",
];

/// Methods of the protocol that need the window; they answer with an error that says so.
const WINDOW_PREFIX: &str = "ui.";

/// What `control.methods` says of one method: its params and result in one line each, as
/// `docs/control-protocol.md` describes them.
struct MethodDoc {
    name: &'static str,
    params: &'static str,
    result: &'static str,
}

const fn doc(name: &'static str, params: &'static str, result: &'static str) -> MethodDoc {
    MethodDoc { name, params, result }
}

/// Every method of [`METHODS`], [`crate::INTERACTION_METHODS`] and [`glyphcraft_editing::METHODS`], in that order.
/// A test checks it against those lists and against the "Without a window" section of `docs/control-protocol.md`.
const METHOD_DOCS: &[MethodDoc] = &[
    doc("engine.execute", "{command, params?}", "the command's own result"),
    doc(
        "engine.queries",
        "{queries: [{command, params?}]} (at most 64 read-only queries)",
        "{revision, document, results: [{ok: true, result} | {ok: false, error}]}",
    ),
    doc("engine.commands", "{}", "{commands: [{id, label, menu, shortcut, params, query, enabled, disabled_reason?}]}"),
    doc("document.inspect", "{}", "{documents: [{index, active, title, path, modified, revision, familyName, glyphs, masters, undo, redo}], active}"),
    doc("events.list", "{since?, kinds?: [kind] (at most 32), document?: id, limit?: 1..1000}", "{events: [{seq, kind, …}], last, dropped}"),
    doc("events.clear", "{}", "{cleared}"),
    doc("events.subscribe", "{since?, kinds?: [kind] (at most 32)}", "{subscribed: true, last}, then a line {event} for each new event"),
    doc("events.unsubscribe", "{}", "{unsubscribed}"),
    doc("control.cancel", "{key} (the cancelKey of a running request)", "{cancelled}"),
    doc("control.methods", "{}", "{methods: [{name, params, result, headless}], names: [name], later: []}"),
    doc("interaction.begin", "{label}", "{running, label, document, revision, dialog}"),
    doc("interaction.preview", "{command, params?}", "{result, running, label, document, revision, dialog}"),
    doc("interaction.commit", "{}", "{changed, result?, running, label, document, revision, dialog}"),
    doc("interaction.cancel", "{}", "{cancelled, running, label, document, revision, dialog}"),
    doc("interaction.state", "{}", "{running, label, document, revision, dialog}"),
    doc("edit.tool.select", "{tool}", "the tool state and previous (the tool before)"),
    doc("edit.tool.list", "{}", "{active, tools: [{id, label, shortcut, group}]}"),
    doc("edit.pointer", "{events: [{kind, x, y, mods?}]} (at most 10,000, font units of the edited glyph)", "the tool state"),
    doc("edit.key", "{key, mods?, shift?, alt?, cmd?, ctrl?, action?, menuShortcuts?, view?}", "the tool state, handled and command"),
    doc("edit.selection", "{glyph?, layer?, master?, side?, selection?, clear?, options?, view?}", "the tool state"),
    doc("edit.command", "{id (a selection or path focus command), params?}", "the tool state"),
];

/// Answers methods beyond [`METHODS`] (the tool driver of the new UI framework): `Some(reply)` for a method it knows,
/// `None` otherwise. It runs inside the roots and cancel token like every method.
pub type Extension = Box<dyn FnMut(&str, &Value) -> Option<Result<Value, String>>>;

/// One request to one reply, with the policy and roots of an MCP [`Server`].
pub struct Control {
    server: Server,
    extension: Option<(Vec<String>, Extension)>,
}

impl Control {
    /// Serves the session of `server`; its policy and roots apply to every `engine.execute`.
    pub fn new(server: Server) -> Self {
        Self { server, extension: None }
    }

    /// Adds methods named `names`, answered by `handler`. `control.methods` lists them.
    pub fn with_extension(mut self, names: Vec<String>, handler: Extension) -> Self {
        self.extension = Some((names, handler));
        self
    }

    /// Answers one request: `{ok: true, result}` or `{ok: false, error}`. Never panics: a bug becomes an error reply.
    /// `token` cancels the command; `report` takes its progress.
    pub fn answer(&mut self, method: &str, params: &Value, token: Arc<Token>, report: Option<work::Report>) -> Value {
        let roots = self.server.roots.clone();
        let outcome = file_access::confine(roots.as_ref(), || work::with(token, report, || guard::catch_panic(|| self.dispatch(method, params))));
        let result = match outcome {
            Ok(result) => result,
            Err(panic) => Err(format!("internal error (please report it): `{method}` failed unexpectedly: {panic}")),
        };
        match result {
            Ok(result) => json!({"ok": true, "result": result}),
            Err(error) => json!({"ok": false, "error": error}),
        }
    }

    fn dispatch(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        match method {
            "engine.execute" => {
                let Some(command) = params.get("command").and_then(Value::as_str) else {
                    return Err(self.server.refuse("engine.execute: `command` (a command id) is required".into()));
                };
                let inner = params.get("params").cloned().filter(|p| !p.is_null()).unwrap_or_else(|| json!({}));
                self.server.run_command(command, &inner)
            }
            "engine.queries" => self.server.run_queries(params),
            "engine.commands" => {
                let pattern = params.get("pattern").and_then(Value::as_str);
                let detail = params.get("detail").and_then(Value::as_bool).unwrap_or(false);
                self.server.list_commands(pattern, detail)
            }
            "document.inspect" => self.server.backend.inspect(),
            "events.list" => {
                let query = glyphcraft_engine::events::list_query(params).map_err(|e| e.to_string())?;
                self.server.backend.events(&query)
            }
            "events.clear" => self.server.backend.clear_events(),
            "control.methods" => Ok(self.methods()),
            // A cancel is answered by the connection that reads it; one that reaches here has no connection to
            // find the request by.
            "control.cancel" => Err("control.cancel: this server answers it on the connection that reads it".into()),
            // Subscriptions belong to a connection, which only the transport knows.
            "events.subscribe" | "events.unsubscribe" => Err(format!("{method}: this host has no connection to push events to")),
            other if crate::INTERACTION_METHODS.contains(&other) => self.server.interaction(other, params),
            other if self.server.backend.has_edit() && glyphcraft_editing::METHODS.contains(&other) => {
                // The pointer and the keyboard run commands the policy cannot name first.
                if self.server.policy.is_restricted() && matches!(other, "edit.pointer" | "edit.key") {
                    return Err(self.server.refuse(format!(
                        "`{other}` acts like the mouse and keyboard, which can run commands this server's restrictions cannot check first; use engine.execute"
                    )));
                }
                self.server.backend.edit(other, params)
            }
            other => {
                if let Some((names, handler)) = &mut self.extension
                    && names.iter().any(|n| n == other)
                    && let Some(result) = handler(other, params)
                {
                    return result;
                }
                if other.starts_with(WINDOW_PREFIX) {
                    return Err(format!("`{other}` {NEEDS_APP}"));
                }
                Err(format!("unknown method `{other}` (see control.methods)"))
            }
        }
    }

    /// The backend's work beside the requests; how long until it has more. A bug is logged.
    fn idle(&mut self) -> Option<Duration> {
        guard::catch_panic(|| self.server.backend.idle()).unwrap_or_else(|panic| {
            log::error!("control channel: work beside the requests failed unexpectedly: {panic}");
            None
        })
    }

    /// The event log after `since`, as `events.list` answers it. A bug becomes an error.
    fn events_after(&mut self, since: u64) -> Result<Value, String> {
        guard::catch_panic(|| self.server.backend.events(&ListQuery::since(since)))
            .unwrap_or_else(|panic| Err(format!("reading the event log failed unexpectedly: {panic}")))
    }

    /// The interaction or dialog of this process's session. The running app drives its own, so with it there is none.
    fn live(&mut self) -> Option<Live> {
        let state = self.answer("interaction.state", &json!({}), Token::new(), None);
        state.get("result").and_then(Live::of)
    }

    fn method_names(&self) -> Vec<String> {
        let extra = self.extension.iter().flat_map(|(names, _)| names.iter().cloned());
        let edit = if self.server.backend.has_edit() { glyphcraft_editing::METHODS } else { &[] };
        METHODS.iter().chain(crate::INTERACTION_METHODS).chain(edit).map(|m| m.to_string()).chain(extra).collect()
    }

    /// The `control.methods` reply: each method this server answers with its params and result (null for an
    /// extension's, which the host documents), and the bare names under `names`, the reply's older form.
    fn methods(&self) -> Value {
        let names = self.method_names();
        let methods: Vec<Value> = names
            .iter()
            .map(|name| {
                let doc = METHOD_DOCS.iter().find(|d| d.name == name.as_str());
                json!({"name": name, "params": doc.map(|d| d.params), "result": doc.map(|d| d.result), "headless": true})
            })
            .collect();
        json!({"methods": methods, "names": names, "later": []})
    }
}

/// What cancels the requests that run or wait, by `cancelKey`.
type Running = Arc<Mutex<HashMap<String, Arc<Token>>>>;

/// What the connection threads tell the engine thread.
enum Inbound {
    Request(Job),
    /// The connection with this id has closed.
    Closed(u64),
    /// The backend asks for its [`crate::Backend::idle`].
    Wake,
}

/// A request on its way to the engine thread.
struct Job {
    method: String,
    params: Value,
    token: Arc<Token>,
    progress: bool,
    /// Dropped before the reply goes out, so the client can use the key again.
    registered: Option<Registered>,
    /// The request's `id`, put first in its reply and progress lines.
    id: Value,
    peer: Peer,
    /// Goes with the reply: signalled once it is written, so the connection reads its next request.
    done: Sender<()>,
}

/// One line for a connection's writer thread.
enum Out {
    Line(Value),
    /// A line whose sender waits until it is written, so a client that does not read its replies cannot pile them up.
    Reply(Value, Sender<()>),
    /// A pushed event: counted in the connection's unsent events until it is written.
    Event(Value),
    /// Ends the writer and closes the socket, after the lines sent before it.
    Close,
}

/// A connection as the engine thread reaches it: the lines it sends go out in order.
#[derive(Clone)]
struct Peer {
    conn: u64,
    out: Sender<Out>,
    /// Pushed events sent to the writer and not yet written.
    unsent: Arc<AtomicUsize>,
    /// Whether it is subscribed to events, so that sending nothing does not close it.
    subscribed: Arc<AtomicBool>,
}

/// A connection that asked for events with `events.subscribe`.
struct Subscriber {
    peer: Peer,
    /// Only events of these kinds; `None`: all.
    kinds: Option<Vec<String>>,
    /// The sequence number of the newest event it has been sent or was not to get.
    last: u64,
}

impl Subscriber {
    /// Sends the events of `events` after `last` that it asked for, oldest first. `newest` is the log's newest
    /// sequence number. False when the subscriber is to be dropped: its connection has gone, or it did not take
    /// its lines (it is then told so in one last line).
    fn push(&mut self, events: &[Value], newest: u64) -> bool {
        for event in events {
            let seq = event.get("seq").and_then(Value::as_u64).unwrap_or(0);
            if seq <= self.last {
                continue;
            }
            self.last = seq;
            let kind = event.get("kind").and_then(Value::as_str).unwrap_or("");
            if self.kinds.as_ref().is_some_and(|kinds| !kinds.iter().any(|k| k == kind)) {
                continue;
            }
            if self.peer.unsent.load(Ordering::SeqCst) >= MAX_UNSENT_EVENTS {
                let _ = self.peer.out.send(Out::Line(json!({"event": null, "dropped": true})));
                return false;
            }
            self.peer.unsent.fetch_add(1, Ordering::SeqCst);
            if self.peer.out.send(Out::Event(json!({"event": event}))).is_err() {
                return false;
            }
        }
        self.last = self.last.max(newest);
        true
    }
}

/// `{since?, kinds?}` of `events.subscribe`.
fn subscription(params: &Value) -> Result<(Option<u64>, Option<Vec<String>>), String> {
    let bad = |why: &str| format!("events.subscribe: {why}");
    let map = match params {
        Value::Null => return Ok((None, None)),
        Value::Object(map) => map,
        _ => return Err(bad("the parameters must be a JSON object")),
    };
    let since = match map.get("since") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().ok_or_else(|| bad("`since` is a sequence number (a whole number from 0)"))?),
    };
    let kinds_error = || bad(&format!("`kinds` is a list of at most {MAX_KINDS} event kinds, such as [\"command\", \"document\"]"));
    let kinds = match map.get("kinds") {
        None | Some(Value::Null) => None,
        Some(Value::Array(list)) if list.len() <= MAX_KINDS => {
            let kind = |k: &Value| k.as_str().filter(|k| !k.is_empty() && k.len() <= MAX_KIND_LEN).map(str::to_string);
            Some(list.iter().map(|k| kind(k).ok_or_else(kinds_error)).collect::<Result<Vec<_>, _>>()?)
        }
        Some(_) => return Err(kinds_error()),
    };
    Ok((since, kinds))
}

/// `events.subscribe` for `peer`: `{subscribed: true, last}`. A second subscribe on a connection replaces the first.
/// With `since`, the events after it follow the reply.
fn subscribe(control: &mut Control, subscribers: &mut Vec<Subscriber>, peer: &Peer, params: &Value) -> Result<Value, String> {
    let (since, kinds) = subscription(params)?;
    let page = control.events_after(u64::MAX)?;
    let newest = page.get("last").and_then(Value::as_u64).unwrap_or(0);
    unsubscribe(subscribers, peer);
    if subscribers.len() >= MAX_CONNECTIONS {
        return Err(format!("events.subscribe: at most {MAX_CONNECTIONS} connections can subscribe"));
    }
    subscribers.push(Subscriber { peer: peer.clone(), kinds, last: since.map_or(newest, |since| since.min(newest)) });
    peer.subscribed.store(true, Ordering::SeqCst);
    Ok(json!({"subscribed": true, "last": newest}))
}

/// Ends the subscription of `peer`; false when it had none.
fn unsubscribe(subscribers: &mut Vec<Subscriber>, peer: &Peer) -> bool {
    peer.subscribed.store(false, Ordering::SeqCst);
    let before = subscribers.len();
    subscribers.retain(|s| s.peer.conn != peer.conn);
    subscribers.len() < before
}

/// Sends every subscriber the events it has not had yet, reading the log once.
fn push_events(control: &mut Control, subscribers: &mut Vec<Subscriber>) {
    let Some(since) = subscribers.iter().map(|s| s.last).min() else { return };
    let page = match control.events_after(since) {
        Ok(page) => page,
        Err(e) => {
            log::warn!("control channel: cannot read the event log for subscribers: {e}");
            return;
        }
    };
    let events = page.get("events").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let newest = page.get("last").and_then(Value::as_u64).unwrap_or(since);
    subscribers.retain_mut(|s| {
        let kept = s.push(events, newest);
        if !kept {
            s.peer.subscribed.store(false, Ordering::SeqCst);
        }
        kept
    });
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

/// `{key}` → `{cancelled}`: false when no request has the key or it can no longer be cancelled.
fn cancel(running: &Running, params: &Value) -> Result<Value, String> {
    let key = params.get("key").and_then(Value::as_str).ok_or("control.cancel: `key` (the `cancelKey` of a request) is required")?;
    let token = running.lock().unwrap_or_else(PoisonError::into_inner).get(key).cloned();
    Ok(json!({"cancelled": token.is_some_and(|token| token.cancel())}))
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

fn reply(result: Result<Value, String>) -> Value {
    match result {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(error) => json!({"ok": false, "error": error}),
    }
}

/// The line that refuses a request or connection: it has no request `id`.
fn refusal(why: &str) -> Value {
    json!({"id": null, "ok": false, "error": why})
}

fn refuse(mut stream: TcpStream, why: &str) -> io::Result<()> {
    writeln!(stream, "{}", refusal(why))
}

/// The progress reporter for the request `id`: lines go to `peer`, at most one per [`PROGRESS_INTERVAL`] and
/// [`MAX_PROGRESS`] in all.
fn reporter(peer: Peer, id: Value) -> work::Report {
    let (last, sent) = (Cell::new(None::<Instant>), Cell::new(0u32));
    Rc::new(move |done: u64, total: u64, message: &str| {
        let now = Instant::now();
        let due = last.get().is_none_or(|last| now.saturating_duration_since(last) >= PROGRESS_INTERVAL);
        if !due || sent.get() >= MAX_PROGRESS {
            return;
        }
        last.set(Some(now));
        sent.set(sent.get().saturating_add(1));
        let message: String = file_access::told_error(message.to_string()).chars().take(MAX_PROGRESS_MESSAGE).collect();
        let _ = peer.out.send(Out::Line(with_id(json!({"progress": {"done": done, "total": total, "message": message}}), &id)));
    })
}

/// Serves `control` on `listener` until the process ends. The calling thread runs the requests (the engine session
/// need not be `Send`) and, between them, the backend's own work ([`crate::Backend::idle`]); threads of its own accept
/// and read the connections. Returns early only when the accepting thread cannot be started.
pub fn serve(mut control: Control, listener: TcpListener) -> io::Result<()> {
    let (jobs, inbox): (Sender<Inbound>, Receiver<Inbound>) = channel();
    let running = Running::default();
    let open = Arc::new(AtomicUsize::new(0));
    let ids = AtomicU64::new(0);
    let wake = jobs.clone();
    control.server.backend.on_wake(Arc::new(move || {
        let _ = wake.send(Inbound::Wake);
    }));
    std::thread::Builder::new().name("control-accept".into()).spawn(move || {
        for stream in listener.incoming() {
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
            let (jobs, slot, running) = (jobs.clone(), Arc::clone(&open), Arc::clone(&running));
            let conn = ids.fetch_add(1, Ordering::SeqCst);
            let spawned = std::thread::Builder::new().name("control-connection".into()).spawn(move || {
                let _ = connection(stream, &jobs, &running, conn);
                slot.fetch_sub(1, Ordering::SeqCst);
            });
            if spawned.is_err() {
                // The closure never ran, so give the slot back here.
                open.fetch_sub(1, Ordering::SeqCst);
                log::error!("control channel: cannot start a thread for a connection");
            }
        }
    })?;
    let mut subscribers: Vec<Subscriber> = Vec::new();
    // The connection that began the running interaction (a preview or a pointer drag) or opened the dialog: closing it
    // cancels that, which would hold up every other connection's editing commands.
    let mut began: Option<(u64, Live)> = None;
    loop {
        let inbound = match control.idle() {
            Some(wait) => match inbox.recv_timeout(wait.max(MIN_IDLE)) {
                Ok(inbound) => inbound,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match inbox.recv() {
                Ok(inbound) => inbound,
                Err(_) => break,
            },
        };
        let job = match inbound {
            Inbound::Request(job) => job,
            Inbound::Wake => continue,
            Inbound::Closed(conn) => {
                subscribers.retain(|s| s.peer.conn != conn);
                if let Some((_, live)) = began.filter(|(owner, _)| *owner == conn) {
                    began = None;
                    if control.live() == Some(live) {
                        let _ = control.answer("interaction.cancel", &json!({}), Token::new(), None);
                    }
                    push_events(&mut control, &mut subscribers);
                }
                continue;
            }
        };
        let Job { method, params, token, progress, registered, id, peer, done } = job;
        let answer = if token.is_cancelled() {
            json!({"ok": false, "error": "cancelled"})
        } else if method == "events.subscribe" {
            reply(subscribe(&mut control, &mut subscribers, &peer, &params))
        } else if method == "events.unsubscribe" {
            reply(Ok(json!({"unsubscribed": unsubscribe(&mut subscribers, &peer)})))
        } else {
            let report = progress.then(|| reporter(peer.clone(), id.clone()));
            control.answer(&method, &params, token, report)
        };
        drop(registered);
        // One request begins or ends at most one interaction for good, so one that runs with no owner began here. A
        // dialog that another took the place of (the question a confirmed one asks) is the confirming connection's.
        let on_a_dialog =
            method == "engine.execute" && params.get("command").and_then(Value::as_str).is_some_and(|command| command.starts_with("dialog."));
        if on_a_dialog || method.starts_with("interaction.") || method.starts_with("edit.") {
            let live = control.live();
            if began.map(|(_, before)| before) != live {
                began = live.map(|live| (peer.conn, live));
            }
        }
        // The connection may have gone while the request ran.
        let _ = peer.out.send(Out::Reply(with_id(answer, &id), done));
        push_events(&mut control, &mut subscribers);
    }
    Ok(())
}

/// Serves one connection: its requests are read here, its lines written by a writer thread of its own.
fn connection(stream: TcpStream, jobs: &Sender<Inbound>, running: &Running, conn: u64) -> io::Result<()> {
    stream.set_read_timeout(Some(IDLE_TIMEOUT))?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let socket = stream.try_clone()?;
    let (out, lines) = channel::<Out>();
    let unsent = Arc::new(AtomicUsize::new(0));
    let peer = Peer { conn, out, unsent: Arc::clone(&unsent), subscribed: Arc::default() };
    let writer = std::thread::Builder::new().name("control-writer".into()).spawn(move || write_lines(socket, &lines, &unsent))?;
    let result = requests(stream, jobs, running, &peer);
    let _ = peer.out.send(Out::Close);
    let _ = jobs.send(Inbound::Closed(conn));
    let _ = writer.join();
    result
}

/// Writes `lines` to `socket`, one JSON value per line, until [`Out::Close`] or a failed write; then closes it.
fn write_lines(mut socket: TcpStream, lines: &Receiver<Out>, unsent: &AtomicUsize) {
    for out in lines {
        let (line, event, done) = match out {
            Out::Line(line) => (line, false, None),
            Out::Reply(line, done) => (line, false, Some(done)),
            Out::Event(line) => (line, true, None),
            Out::Close => break,
        };
        let mut text = line.to_string();
        text.push('\n');
        let written = socket.write_all(text.as_bytes());
        if event {
            let _ = unsent.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| Some(n.saturating_sub(1)));
        }
        if written.is_err() {
            break;
        }
        if let Some(done) = done {
            let _ = done.send(());
        }
    }
    let _ = socket.shutdown(Shutdown::Both);
}

/// Reads one connection's requests, one line each; each reply goes out with the request's `id`.
fn requests(stream: TcpStream, jobs: &Sender<Inbound>, running: &Running, peer: &Peer) -> io::Result<()> {
    let write = |line: Value| {
        let (done, written) = channel::<()>();
        let sent = peer.out.send(Out::Reply(line, done)).is_ok() && written.recv().is_ok();
        if sent { Ok(()) } else { Err(io::Error::from(io::ErrorKind::BrokenPipe)) }
    };
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = Vec::new();
        let read = match (&mut reader).take(MAX_LINE + 1).read_until(b'\n', &mut line) {
            Ok(read) => read,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                if line.is_empty() && peer.subscribed.load(Ordering::SeqCst) {
                    continue;
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        };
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
                return write(refusal(why));
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request.get("method").and_then(Value::as_str).unwrap_or_default().to_string();
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        if method == "control.cancel" {
            write(with_id(reply(cancel(running, &params)), &id))?;
            continue;
        }
        let token = Token::new();
        let registered = match request.get("cancelKey") {
            None | Some(Value::Null) => None,
            Some(key) => match Registered::new(running, key, &token) {
                Ok(registered) => Some(registered),
                Err(e) => {
                    write(with_id(reply(Err(e)), &id))?;
                    continue;
                }
            },
        };
        let progress = request.get("progress").and_then(Value::as_bool).unwrap_or(false);
        let (done, finished) = channel::<()>();
        let job = Job { method, params, token, progress, registered, id: id.clone(), peer: peer.clone(), done };
        if jobs.send(Inbound::Request(job)).is_err() {
            return write(refusal("the server is shutting down; closing the connection"));
        }
        if finished.recv().is_err() {
            write(with_id(json!({"ok": false, "error": "the server stopped before answering"}), &id))?;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;
    use crate::{Backend, Headless, Policy};
    use glyphcraft_engine::file_access::AutomationRoots;

    /// A running server on a loopback port and a client connection to it.
    struct Client {
        reader: BufReader<TcpStream>,
        next: u64,
    }

    fn start(server: impl FnOnce() -> Server + Send + 'static) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        // The session is built on the serving thread: it need not be `Send`.
        std::thread::spawn(move || serve(Control::new(server()), listener));
        addr
    }

    fn headless() -> Server {
        Server::new(Box::new(Headless::with_document()))
    }

    impl Client {
        fn connect(addr: std::net::SocketAddr) -> Client {
            let stream = TcpStream::connect(addr).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            Client { reader: BufReader::new(stream), next: 0 }
        }
        fn send_raw(&mut self, bytes: &[u8]) {
            self.reader.get_mut().write_all(bytes).unwrap();
        }
        fn line(&mut self) -> Option<Value> {
            let mut line = String::new();
            match self.reader.read_line(&mut line) {
                Ok(0) | Err(_) => None,
                Ok(_) => Some(serde_json::from_str(&line).unwrap()),
            }
        }
        fn start(&mut self, request: Value) -> u64 {
            self.next += 1;
            let mut request = request;
            request["id"] = json!(self.next);
            self.send_raw(format!("{request}\n").as_bytes());
            self.next
        }
        /// The reply to the request, skipping progress lines.
        fn finish(&mut self, id: u64) -> Value {
            loop {
                let line = self.line().expect("a reply");
                assert_eq!(line["id"], id);
                if line.get("progress").is_none() {
                    return line;
                }
            }
        }
        fn call(&mut self, method: &str, params: Value) -> Value {
            let id = self.start(json!({"method": method, "params": params}));
            self.finish(id)
        }
    }

    #[test]
    fn execute_runs_a_command_and_the_catalogue_and_document_answer() {
        let mut c = Client::connect(start(headless));
        let new = c.call("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "A.alt"}}));
        assert_eq!(new["ok"], true, "{new}");
        let again = c.call("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "A.alt"}}));
        assert_eq!(again["ok"], false);
        assert!(again["error"].as_str().unwrap().contains("A.alt"));
        let commands = c.call("engine.commands", json!({}));
        let list = commands["result"]["commands"].as_array().unwrap();
        assert!(list.iter().any(|e| e["id"] == "glyph.newGlyph"));
        let inspect = c.call("document.inspect", json!({}));
        assert_eq!(inspect["result"]["documents"].as_array().unwrap().len(), 1);
        let missing = c.call("engine.execute", json!({}));
        assert!(missing["error"].as_str().unwrap().contains("`command`"));
        let methods = c.call("control.methods", json!({}));
        assert!(methods["result"]["names"].as_array().unwrap().iter().any(|m| m == "events.list"));
        let list = methods["result"]["methods"].as_array().unwrap();
        assert_eq!(list.len(), methods["result"]["names"].as_array().unwrap().len());
        let events = list.iter().find(|m| m["name"] == "events.list").unwrap();
        assert_eq!(
            events,
            &json!({"name": "events.list", "params": "{since?, kinds?: [kind] (at most 32), document?: id, limit?: 1..1000}", "result": "{events: [{seq, kind, …}], last, dropped}", "headless": true})
        );
        assert!(list.iter().all(|m| m["params"].is_string() && m["result"].is_string()), "{methods}");
    }

    #[test]
    fn the_pointer_tools_draw_over_the_channel_and_a_restricted_server_refuses_them() {
        let mut c = Client::connect(start(headless));
        c.call("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "A"}}));
        let methods = c.call("control.methods", json!({}));
        assert!(methods["result"]["methods"].as_array().unwrap().iter().any(|m| m["name"] == "edit.pointer"));
        assert_eq!(c.call("edit.tool.select", json!({"tool": "rectangle"}))["result"]["tool"], "rectangle");
        assert_eq!(c.call("edit.selection", json!({"glyph": "A"}))["result"]["target"]["glyph"], "A");
        let events =
            [("down", 100, 0), ("drag", 250, 300), ("drag", 400, 600), ("up", 400, 600)].map(|(kind, x, y)| json!({"kind": kind, "x": x, "y": y}));
        let drawn = c.call("edit.pointer", json!({"events": events}));
        assert_eq!(drawn["ok"], true, "{drawn}");
        assert_eq!((&drawn["result"]["busy"], &drawn["result"]["errors"]), (&json!(false), &json!([])), "{drawn}");

        let mut denied = Client::connect(start(|| Server::with_policy(Box::new(Headless::with_document()), Policy::unrestricted().read_only(true))));
        let refused = denied.call("edit.pointer", json!({"events": []}));
        assert_eq!(refused["ok"], false);
        assert!(refused["error"].as_str().unwrap().contains("mouse and keyboard"), "{refused}");
        assert_eq!(denied.call("edit.tool.list", json!({}))["ok"], true);
        // A selection command changes no font, so a restricted server runs it.
        assert_eq!(denied.call("edit.command", json!({"id": "edit.selectAll"}))["ok"], true);
    }

    /// A session that counts its idle calls and wants one soon after the first; later ones only when woken.
    struct Idles {
        session: Headless,
        calls: Arc<AtomicUsize>,
        wake: Sender<crate::Wake>,
    }

    impl Backend for Idles {
        fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String> {
            self.session.execute(command, params)
        }
        fn commands(&mut self, pattern: Option<&str>) -> Result<Value, String> {
            self.session.commands(pattern)
        }
        fn inspect(&mut self) -> Result<Value, String> {
            self.session.inspect()
        }
        fn describe(&self) -> String {
            self.session.describe()
        }
        fn idle(&mut self) -> Option<Duration> {
            let before = self.calls.fetch_add(1, Ordering::SeqCst);
            assert_ne!(before, 3, "the fourth call fails");
            (before == 0).then_some(Duration::ZERO)
        }
        fn on_wake(&mut self, wake: crate::Wake) {
            self.wake.send(wake).unwrap();
        }
    }

    #[test]
    fn the_backend_works_beside_the_requests_when_its_time_has_come_and_when_woken() {
        let calls = Arc::new(AtomicUsize::new(0));
        let (wake, woken) = channel();
        let counted = Arc::clone(&calls);
        let addr = start(move || Server::new(Box::new(Idles { session: Headless::with_document(), calls: counted, wake })));
        let reached = |n: usize| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while calls.load(Ordering::SeqCst) < n && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            calls.load(Ordering::SeqCst)
        };
        assert_eq!(reached(2), 2, "once at the start and once when its time had passed");
        let wake = woken.recv_timeout(Duration::from_secs(20)).unwrap();
        wake();
        assert_eq!(reached(3), 3);
        wake();
        assert_eq!(reached(4), 4);
        // The fourth call panicked; the channel still answers.
        let mut c = Client::connect(addr);
        assert_eq!(c.call("document.inspect", json!({}))["ok"], true);
        assert_eq!(reached(5), 5, "and works again after the request");
    }

    #[test]
    fn events_list_and_clear_follow_the_commands() {
        let mut c = Client::connect(start(headless));
        c.call("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "B.alt"}}));
        c.call("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "B.alt"}}));
        let all = c.call("events.list", json!({}));
        let events = all["result"]["events"].as_array().unwrap();
        let commands: Vec<&Value> = events.iter().filter(|e| e["kind"] == "command").collect();
        assert_eq!(commands.len(), 2);
        assert_eq!((commands[0]["ok"].as_bool(), commands[1]["ok"].as_bool()), (Some(true), Some(false)));
        let last = all["result"]["last"].as_u64().unwrap();
        let none = c.call("events.list", json!({"since": last}));
        assert_eq!(none["result"]["events"].as_array().unwrap().len(), 0);
        let bad = c.call("events.list", json!({"since": "x"}));
        assert_eq!(bad["ok"], false);
        let first = c.call("events.list", json!({"kinds": ["command"], "limit": 1}));
        let page = first["result"]["events"].as_array().unwrap();
        assert_eq!((page.len(), first["result"]["more"].as_bool()), (1, Some(true)));
        assert_eq!(page[0]["ok"], true);
        assert_eq!(c.call("events.list", json!({"limit": 0}))["ok"], false);
        let cleared = c.call("events.clear", json!({}));
        assert!(cleared["result"]["cleared"].as_u64().unwrap() >= 2);
        let after = c.call("events.list", json!({}));
        assert_eq!(after["result"]["events"].as_array().unwrap().len(), 0);
        assert_eq!(after["result"]["last"].as_u64().unwrap(), last, "sequence numbers keep counting");
    }

    #[test]
    fn a_subscriber_gets_the_events_of_every_connection_until_it_unsubscribes() {
        let addr = start(headless);
        let mut a = Client::connect(addr);
        let subscribed = a.call("events.subscribe", json!({"kinds": ["command"]}));
        assert_eq!(subscribed["result"]["subscribed"], true, "{subscribed}");
        let last = subscribed["result"]["last"].as_u64().unwrap();
        let mut b = Client::connect(addr);
        assert_eq!(b.call("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "C.alt"}}))["ok"], true);
        let line = a.line().expect("an event line");
        assert!(line.get("id").is_none(), "{line}");
        assert_eq!((&line["event"]["kind"], &line["event"]["command"]), (&json!("command"), &json!("glyph.newGlyph")), "{line}");
        assert!(line["event"]["seq"].as_u64().unwrap() > last);
        assert_eq!(a.call("events.unsubscribe", json!({}))["result"]["unsubscribed"], true);
        b.call("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "D.alt"}}));
        // A late subscriber with `since` gets the events it missed after its reply.
        let mut c = Client::connect(addr);
        let caught_up = c.call("events.subscribe", json!({"since": last, "kinds": ["command"]}));
        assert_eq!(caught_up["ok"], true, "{caught_up}");
        for _ in 0..2 {
            assert_eq!(c.line().expect("a missed event")["event"]["command"], "glyph.newGlyph");
        }
        a.reader.get_ref().set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        assert!(a.line().is_none(), "no event after unsubscribing");
        assert_eq!(c.call("events.subscribe", json!({"kinds": "command"}))["ok"], false);
        assert_eq!(c.call("events.subscribe", json!({"since": -1}))["ok"], false);
    }

    #[test]
    fn a_subscriber_that_does_not_read_is_dropped_with_one_line() {
        let (out, lines) = channel();
        let peer = Peer { conn: 1, out, unsent: Arc::new(AtomicUsize::new(MAX_UNSENT_EVENTS)), subscribed: Arc::default() };
        let mut subscriber = Subscriber { peer, kinds: None, last: 0 };
        assert!(!subscriber.push(&[json!({"seq": 1, "kind": "command"})], 1));
        let Ok(Out::Line(line)) = lines.try_recv() else { panic!("a dropped line") };
        assert_eq!(line, json!({"event": null, "dropped": true}));
        assert!(lines.try_recv().is_err());
    }

    #[test]
    fn several_queries_answer_in_one_request_and_each_fails_alone() {
        let mut c = Client::connect(start(headless));
        let before = c.call("document.inspect", json!({}));
        let revision = before["result"]["documents"][0]["revision"].clone();
        let queries = json!({"queries": [
            {"command": "glyph.getInfo", "params": {}},
            {"command": "no.such.query"},
            {"command": "commands.list", "params": {"pattern": "glyph.newGlyph"}},
            {"command": "glyph.newGlyph", "params": {"name": "Q.alt"}},
            42,
        ]});
        let answer = c.call("engine.queries", queries);
        assert_eq!(answer["ok"], true, "{answer}");
        let result = &answer["result"];
        assert_eq!((&result["document"], &result["revision"]), (&json!(0), &revision), "{result}");
        let oks: Vec<bool> = result["results"].as_array().unwrap().iter().map(|r| r["ok"].as_bool().unwrap()).collect();
        assert_eq!(oks, [true, false, true, false, false], "{result}");
        assert!(result["results"][2]["result"]["commands"].as_array().unwrap().iter().any(|e| e["id"] == "glyph.newGlyph"));
        assert!(result["results"][3]["error"].as_str().unwrap().contains("not a query"), "{result}");
        let after = c.call("document.inspect", json!({}));
        assert_eq!(after["result"]["documents"][0]["revision"], revision, "the command item changed nothing");
        assert_eq!(after["result"]["documents"][0]["undo"], json!([]));
        assert_eq!(c.call("engine.queries", json!({"queries": vec![json!({"command": "glyph.getInfo"}); crate::MAX_QUERIES + 1]}))["ok"], false);
        assert_eq!(c.call("engine.queries", json!({}))["ok"], false);
    }

    #[test]
    fn a_live_preview_commits_as_one_undo_step_or_cancels_back() {
        let addr = start(headless);
        let mut c = Client::connect(addr);
        let nodes = json!([{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 310, "y": 700}]);
        assert_eq!(c.call("engine.execute", json!({"command": "path.addPath", "params": {"glyph": "A", "nodes": nodes}}))["ok"], true);
        let undo = |c: &mut Client| c.call("document.inspect", json!({}))["result"]["documents"][0]["undo"].as_array().unwrap().len();
        let outline =
            |c: &mut Client| c.call("engine.execute", json!({"command": "layer.inspect", "params": {"glyph": "A"}}))["result"]["shapes"].clone();
        let drawn = outline(&mut c);
        assert!(drawn.as_array().is_some_and(|shapes| shapes.len() == 1), "{drawn}");
        assert_eq!(undo(&mut c), 1);

        let begun = c.call("interaction.begin", json!({"label": "Scale"}));
        assert_eq!((&begun["result"]["running"], &begun["result"]["label"]), (&json!(true), &json!("Scale")), "{begun}");
        assert_eq!(c.call("interaction.begin", json!({"label": "Again"}))["ok"], false, "one runs at a time");
        for x in [150, 200] {
            let shown = c.call("interaction.preview", json!({"command": "transform.scale", "params": {"glyph": "A", "x": x}}));
            assert_eq!(shown["ok"], true, "{shown}");
        }
        assert_eq!(undo(&mut c), 1, "previews leave no undo step");
        let state = c.call("interaction.state", json!({}));
        assert_eq!((&state["result"]["running"], &state["result"]["document"]), (&json!(true), &json!(0)), "{state}");
        let committed = c.call("interaction.commit", json!({}));
        assert_eq!((&committed["result"]["changed"], &committed["result"]["running"]), (&json!(true), &json!(false)), "{committed}");
        let after = c.call("document.inspect", json!({}));
        assert_eq!(after["result"]["documents"][0]["undo"].as_array().unwrap().last().unwrap(), "Scale");
        assert_eq!(undo(&mut c), 2, "the commit is one undo step");

        let scaled = outline(&mut c);
        assert_ne!(scaled, drawn, "the last preview was kept");
        c.call("interaction.begin", json!({"label": "Scale"}));
        c.call("interaction.preview", json!({"command": "transform.scale", "params": {"glyph": "A", "x": 50}}));
        assert_eq!(c.call("interaction.cancel", json!({}))["result"]["cancelled"], true);
        assert_eq!(outline(&mut c), scaled, "cancel puts the font back");
        assert_eq!(undo(&mut c), 2);
        assert_eq!(c.call("interaction.preview", json!({"command": "transform.scale", "params": {"glyph": "A", "x": 50}}))["ok"], false);

        // A connection that closes with an interaction it began cancels it.
        let mut d = Client::connect(addr);
        assert_eq!(d.call("interaction.begin", json!({"label": "Drag"}))["ok"], true);
        d.call("interaction.preview", json!({"command": "transform.scale", "params": {"glyph": "A", "x": 300}}));
        drop(d);
        let ended = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            c.call("interaction.state", json!({}))["result"]["running"] == false
        });
        assert!(ended, "the closed connection's interaction is cancelled");
        assert_eq!(outline(&mut c), scaled);

        // So does one that closes in the middle of a pointer drag.
        let mut d = Client::connect(addr);
        assert_eq!(d.call("edit.tool.select", json!({"tool": "rectangle"}))["ok"], true);
        assert_eq!(d.call("edit.selection", json!({"glyph": "A"}))["ok"], true);
        let events = json!([{"kind": "down", "x": 0, "y": 0}, {"kind": "drag", "x": 60, "y": 60}, {"kind": "drag", "x": 120, "y": 120}]);
        let dragged = d.call("edit.pointer", json!({"events": events}));
        assert_eq!(c.call("interaction.state", json!({}))["result"]["running"], true, "{dragged}");
        drop(d);
        let ended = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            c.call("interaction.state", json!({}))["result"]["running"] == false
        });
        assert!(ended, "the closed connection's drag is cancelled");
        assert_eq!(outline(&mut c), scaled);
    }

    #[test]
    fn a_connection_that_closes_cancels_the_dialog_it_opened() {
        let addr = start(headless);
        let mut c = Client::connect(addr);
        let run = |c: &mut Client, command: &str, params: Value| c.call("engine.execute", json!({"command": command, "params": params}));
        let dialog = |c: &mut Client| c.call("interaction.state", json!({}))["result"]["dialog"].clone();
        let gone = |c: &mut Client| {
            (0..100).any(|_| {
                std::thread::sleep(Duration::from_millis(20));
                dialog(c).is_null()
            })
        };
        let drawn = json!({"glyph": "A", "nodes": [{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 310, "y": 700}]});
        assert_eq!(run(&mut c, "path.addPath", drawn)["ok"], true);
        let outline = |c: &mut Client| run(c, "layer.inspect", json!({"glyph": "A"}))["result"]["shapes"].clone();
        let before = outline(&mut c);

        // A previewing dialog holds up the other connection's edits until its own goes.
        let mut d = Client::connect(addr);
        let open = run(&mut d, "dialog.open", json!({"dialog": "dialog.transformations", "glyphs": ["A"]}));
        let session = open["result"]["session"].clone();
        assert_eq!(run(&mut d, "dialog.set", json!({"session": session, "key": "scaleX", "value": 50}))["ok"], true, "{open}");
        assert_ne!(outline(&mut c), before);
        assert_eq!(run(&mut c, "glyph.newGlyph", json!({"name": "one"}))["ok"], false);
        drop(d);
        assert!(gone(&mut c), "the closed connection's dialog is cancelled");
        assert_eq!(outline(&mut c), before);
        assert_eq!(run(&mut c, "glyph.newGlyph", json!({"name": "one"}))["ok"], true);

        // One that runs on OK holds no interaction and goes too.
        let mut d = Client::connect(addr);
        assert_eq!(run(&mut d, "dialog.open", json!({"dialog": "dialog.addGlyphs"}))["ok"], true);
        assert_eq!(dialog(&mut c)["id"], "dialog.addGlyphs");
        drop(d);
        assert!(gone(&mut c));

        // The question a confirmed dialog asks belongs to the connection that confirmed it.
        let mut d = Client::connect(addr);
        let session = run(&mut d, "dialog.open", json!({"dialog": "dialog.addGlyphs"}))["result"]["session"].clone();
        run(&mut d, "dialog.set", json!({"session": session, "key": "text", "value": "A two"}));
        let mut e = Client::connect(addr);
        let next = run(&mut e, "dialog.confirm", json!({"session": session}))["result"]["next"]["session"].clone();
        assert!(next.is_u64(), "{next}");
        drop(d);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(dialog(&mut c)["session"], next, "the first connection no longer owns it");
        drop(e);
        assert!(gone(&mut c));
        assert_eq!(run(&mut c, "glyph.getInfo", json!({"glyphs": ["two"]}))["ok"], false, "the question's preview was dropped");
    }

    #[test]
    fn a_read_only_server_refuses_previews_but_answers_the_state() {
        let mut c = Client::connect(start(|| Server::with_policy(Box::new(Headless::with_document()), Policy::unrestricted().read_only(true))));
        let refused = c.call("interaction.begin", json!({"label": "Scale"}));
        assert!(refused["error"].as_str().unwrap().contains("read-only"), "{refused}");
        let refused = c.call("interaction.preview", json!({"command": "transform.scale", "params": {"glyph": "A", "x": 50}}));
        assert!(refused["error"].as_str().unwrap().contains("read-only"), "{refused}");
        assert_eq!(c.call("interaction.state", json!({}))["result"]["running"], false);
    }

    #[test]
    fn window_methods_and_unknown_methods_say_what_is_missing() {
        let mut c = Client::connect(start(headless));
        let ui = c.call("ui.screenshot", json!({}));
        assert!(ui["error"].as_str().unwrap().contains("needs the running app"), "{ui}");
        let unknown = c.call("no.such", json!({}));
        assert!(unknown["error"].as_str().unwrap().contains("unknown method `no.such`"));
    }

    #[test]
    fn bad_lines_get_one_error_and_close_the_connection() {
        let addr = start(headless);
        for bad in [&b"not json\n"[..], b"[1,2]\n", b"{\"id\":1}\n", b"\xff\xfe\n", b"42\n"] {
            let mut c = Client::connect(addr);
            c.send_raw(bad);
            let reply = c.line().expect("an error reply");
            assert_eq!(reply["ok"], false);
            assert!(c.line().is_none(), "the connection is closed");
        }
        // Blank lines are skipped; ids of any JSON type come back.
        let mut c = Client::connect(addr);
        c.send_raw(b"\n  \n{\"id\":\"x\",\"method\":\"control.methods\"}\n");
        assert_eq!(c.line().unwrap()["id"], "x");
    }

    #[test]
    #[ignore = "long: runs with the full command sweep (docs/testing.md)"]
    fn a_line_over_the_limit_closes_the_connection_long() {
        let addr = start(headless);
        let mut c = Client::connect(addr);
        let mut big = vec![b' '; MAX_LINE as usize + 10];
        big.push(b'\n');
        let _ = c.reader.get_mut().write_all(&big);
        // The server closes with input unread, so the reply may be lost to a reset; the connection must end.
        if let Some(reply) = c.line() {
            assert_eq!(reply["ok"], false);
        }
        assert!(c.line().is_none(), "the connection is closed");
    }

    /// A backend whose command works until it is cancelled.
    struct Slow;

    impl Backend for Slow {
        fn execute(&mut self, _: &str, _: &Value) -> Result<Value, String> {
            work::plan(1_000);
            for _ in 0..1_000 {
                work::advance(1, "working");
                if work::cancelled() {
                    return Err("cancelled".into());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(json!("done"))
        }
        fn commands(&mut self, _: Option<&str>) -> Result<Value, String> {
            Ok(json!({"commands": []}))
        }
        fn inspect(&mut self) -> Result<Value, String> {
            Ok(json!({}))
        }
        fn describe(&self) -> String {
            "slow".into()
        }
    }

    #[test]
    fn a_running_command_is_cancelled_from_another_connection_and_reports_progress() {
        let addr = start(|| Server::new(Box::new(Slow)));
        let mut c = Client::connect(addr);
        let id = c.start(json!({"method": "engine.execute", "params": {"command": "slow.run"}, "cancelKey": "k1", "progress": true}));
        // Progress lines arrive before the reply.
        let first = c.line().unwrap();
        assert!(first["progress"]["total"].as_u64().is_some(), "{first}");
        // A second request with the same key is refused at once, while the first runs.
        let mut other = Client::connect(addr);
        let dup_id = other.start(json!({"method": "engine.execute", "params": {"command": "x"}, "cancelKey": "k1"}));
        let dup = other.finish(dup_id);
        assert!(dup["error"].as_str().unwrap().contains("cancelKey"), "{dup}");
        let mut canceller = Client::connect(addr);
        let cancelled = canceller.call("control.cancel", json!({"key": "k1"}));
        assert_eq!(cancelled["result"]["cancelled"], true);
        let done = c.finish(id);
        assert_eq!(done["ok"], false);
        assert_eq!(done["error"], "cancelled");
        let again = canceller.call("control.cancel", json!({"key": "k1"}));
        assert_eq!(again["result"]["cancelled"], false, "the key is free once the request has ended");
        assert_eq!(canceller.call("control.cancel", json!({}))["ok"], false);
    }

    #[test]
    fn policy_and_roots_apply_to_execute() {
        let dir = std::env::temp_dir().join(format!("gc-control-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let roots = AutomationRoots::new(Some(&dir), None).unwrap();
        let addr = start(move || {
            Server::with_policy(Box::new(Headless::with_document()), Policy::unrestricted().deny("glyph.remove*").unwrap()).with_roots(roots)
        });
        let mut c = Client::connect(addr);
        let denied = c.call("engine.execute", json!({"command": "glyph.removeGlyph", "params": {"name": "A"}}));
        assert!(denied["error"].as_str().unwrap().contains("--deny"), "{denied}");
        let outside = c.call("engine.execute", json!({"command": "file.open", "params": {"path": "/etc/passwd"}}));
        assert_eq!(outside["ok"], false);
        assert!(outside["error"].as_str().unwrap().contains("read"), "{outside}");
        let listed = c.call("engine.commands", json!({}));
        assert!(!listed["result"]["commands"].as_array().unwrap().iter().any(|e| e["id"] == "glyph.removeGlyph"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_extension_answers_its_methods() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let handler: Extension = Box::new(|method, _| (method == "tool.ping").then(|| Ok(json!("pong"))));
            serve(Control::new(headless()).with_extension(vec!["tool.ping".into()], handler), listener)
        });
        let mut c = Client::connect(addr);
        assert_eq!(c.call("tool.ping", json!({}))["result"], "pong");
        let methods = c.call("control.methods", json!({}));
        assert!(methods["result"]["names"].as_array().unwrap().iter().any(|m| m == "tool.ping"));
        let ping = methods["result"]["methods"].as_array().unwrap().iter().find(|m| m["name"] == "tool.ping").cloned();
        assert_eq!(ping, Some(json!({"name": "tool.ping", "params": null, "result": null, "headless": true})));
    }

    #[test]
    fn the_method_table_covers_exactly_the_methods_served() {
        let served: Vec<&str> = METHODS.iter().chain(crate::INTERACTION_METHODS).chain(glyphcraft_editing::METHODS).copied().collect();
        let documented: Vec<&str> = METHOD_DOCS.iter().map(|d| d.name).collect();
        assert_eq!(documented, served, "METHOD_DOCS lists every served method once, in the order control.methods gives them");
        for d in METHOD_DOCS {
            assert!(!d.params.is_empty() && !d.result.is_empty(), "`{}` has a params and a result line", d.name);
        }
    }

    /// The names the "Without a window" section of the protocol doc writes in backticks: a method
    /// (`events.list`) or a family (`interaction.*`), read from the first word of each span.
    fn names_in_doc() -> Vec<String> {
        let doc = include_str!("../../../docs/control-protocol.md");
        let start = doc.find("\n## Without a window").expect("the doc has a \"Without a window\" section");
        let rest = doc.get(start + 1..).unwrap_or_default();
        let section = rest.find("\n## ").and_then(|end| rest.get(..end)).unwrap_or(rest);
        let is_name = |w: &str| {
            let family = w.strip_suffix(".*");
            let name = family.unwrap_or(w);
            (family.is_some() || name.contains('.')) && name.split('.').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphabetic()))
        };
        let mut names: Vec<String> = section
            .split('`')
            .skip(1)
            .step_by(2)
            .filter_map(|span| span.split_whitespace().next())
            .filter(|w| is_name(w))
            .map(str::to_string)
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    #[test]
    fn the_protocol_doc_names_every_method_and_no_other() {
        // Engine commands and settings the section mentions, which are not methods of this server.
        const COMMANDS: &[&str] = &[
            "file.open",
            "app.recoverDocuments",
            "sharing.enableExternalPreview",
            "sharing.status",
            "sharing.answerDevice",
            "dialog.open",
            "dialog.set",
            "dialog.confirm",
            "dialog.cancel",
        ];
        let names = names_in_doc();
        let families: Vec<&str> = names.iter().filter_map(|n| n.strip_suffix('*')).collect();
        for d in METHOD_DOCS {
            let named = names.iter().any(|n| n == d.name) || families.iter().any(|f| d.name.starts_with(f));
            assert!(named, "docs/control-protocol.md \"Without a window\" does not name `{}`", d.name);
        }
        for name in names.iter().filter(|n| !n.ends_with(".*")) {
            let served = METHOD_DOCS.iter().any(|d| d.name == name) || COMMANDS.contains(&name.as_str());
            assert!(served, "docs/control-protocol.md \"Without a window\" names `{name}`, which this server does not answer");
        }
        assert!(names.iter().any(|n| n == "engine.queries"), "{names:?}");
    }
}
