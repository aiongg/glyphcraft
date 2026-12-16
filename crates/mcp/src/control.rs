//! The control channel without a window: `glyphcraft-cli control --listen PORT`.
//!
//! Serves the methods of `docs/control-protocol.md` that need no window over an engine session: `engine.execute`,
//! `engine.commands`, `document.inspect`, `events.list`, `events.clear`, `control.cancel` and `control.methods`.
//! A headless backend also answers the `edit.*` methods of the pointer tools ([`glyphcraft_editing::METHODS`]). The `ui.*` methods answer that they need the running app. The wire format, line limit, `cancelKey`, `progress`
//! and error replies are those of the window server (`crates/ui/src/control/server.rs`).
//!
//! Two layers, so the transport can be swapped (a token handshake, another socket):
//! - [`Control`] turns one request into one reply. It knows nothing of sockets. It applies the [`Policy`] and the
//!   automation roots of the wrapped [`Server`], and runs the command under a cancel token and a progress reporter.
//! - [`serve`] is the transport: JSON lines on a loopback TCP port. Connection threads read and validate lines and
//!   answer `control.cancel` themselves; requests go to the calling thread, which owns the engine session and runs
//!   them one at a time.
//!
//! There is no authentication: the listener is on only when the user starts it.

use std::cell::Cell;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use glyphcraft_engine::file_access;
use glyphcraft_engine::guard;
use glyphcraft_engine::work::{self, Token};
use serde_json::{Value, json};

use crate::Server;
use crate::backend::NEEDS_APP;

/// Longest request line accepted, in bytes.
pub const MAX_LINE: u64 = 4 << 20;
/// Most connections served at once.
pub const MAX_CONNECTIONS: usize = 16;
/// A connection that sends nothing for this long is closed, so idle clients cannot hold every slot.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// Longest `cancelKey`, in bytes.
pub const MAX_CANCEL_KEY: usize = 128;
/// Most progress lines sent for one request, and the least time between two of them.
pub const MAX_PROGRESS: u32 = 1_000;
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
/// Longest progress message, in characters.
const MAX_PROGRESS_MESSAGE: usize = 200;
/// Default port: the one the window app and `mcp --connect` use.
pub const DEFAULT_PORT: u16 = 7985;

/// The methods this server answers itself.
const METHODS: &[&str] =
    &["engine.execute", "engine.commands", "document.inspect", "events.list", "events.clear", "control.cancel", "control.methods"];

/// Methods of the protocol that need the window; they answer with an error that says so.
const WINDOW_PREFIX: &str = "ui.";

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
            "engine.commands" => self.server.list_commands(None),
            "document.inspect" => self.server.backend.inspect(),
            "events.list" => {
                let query = glyphcraft_engine::events::list_query(params).map_err(|e| e.to_string())?;
                self.server.backend.events(&query)
            }
            "events.clear" => self.server.backend.clear_events(),
            "control.methods" => Ok(json!({"methods": self.method_names(), "later": []})),
            // A cancel is answered by the connection that reads it; one that reaches here has no connection to
            // find the request by.
            "control.cancel" => Err("control.cancel: this server answers it on the connection that reads it".into()),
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

    fn method_names(&self) -> Vec<String> {
        let extra = self.extension.iter().flat_map(|(names, _)| names.iter().cloned());
        let edit = if self.server.backend.has_edit() { glyphcraft_editing::METHODS } else { &[] };
        METHODS.iter().chain(edit).map(|m| m.to_string()).chain(extra).collect()
    }
}

/// What cancels the requests that run or wait, by `cancelKey`.
type Running = Arc<Mutex<HashMap<String, Arc<Token>>>>;

/// A request on its way to the engine thread.
struct Job {
    method: String,
    params: Value,
    token: Arc<Token>,
    progress: bool,
    /// Dropped before the reply goes out, so the client can use the key again.
    registered: Option<Registered>,
    reply: Sender<Value>,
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

fn refuse(mut stream: TcpStream, why: &str) -> io::Result<()> {
    writeln!(stream, "{}", json!({"id": null, "ok": false, "error": why}))
}

/// The progress reporter for one request: lines go to `to`, at most one per [`PROGRESS_INTERVAL`] and [`MAX_PROGRESS`] in all.
fn reporter(to: Sender<Value>) -> work::Report {
    let (last, sent) = (Cell::new(None::<Instant>), Cell::new(0u32));
    Rc::new(move |done: u64, total: u64, message: &str| {
        let now = Instant::now();
        let due = last.get().is_none_or(|last| now.saturating_duration_since(last) >= PROGRESS_INTERVAL);
        if !due || sent.get() >= MAX_PROGRESS {
            return;
        }
        last.set(Some(now));
        sent.set(sent.get().saturating_add(1));
        let message: String = message.chars().take(MAX_PROGRESS_MESSAGE).collect();
        let _ = to.send(json!({"progress": {"done": done, "total": total, "message": message}}));
    })
}

/// Serves `control` on `listener` until the process ends. The calling thread runs the requests (the engine session
/// need not be `Send`); threads of its own accept and read the connections. Returns early only when the accepting
/// thread cannot be started.
pub fn serve(mut control: Control, listener: TcpListener) -> io::Result<()> {
    let (jobs, inbox): (Sender<Job>, Receiver<Job>) = channel();
    let running = Running::default();
    let open = Arc::new(AtomicUsize::new(0));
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
            let spawned = std::thread::Builder::new().name("control-connection".into()).spawn(move || {
                let _ = connection(stream, &jobs, &running);
                slot.fetch_sub(1, Ordering::SeqCst);
            });
            if spawned.is_err() {
                // The closure never ran, so give the slot back here.
                open.fetch_sub(1, Ordering::SeqCst);
                log::error!("control channel: cannot start a thread for a connection");
            }
        }
    })?;
    for job in inbox {
        let Job { method, params, token, progress, registered, reply } = job;
        let answer = if token.is_cancelled() {
            json!({"ok": false, "error": "cancelled"})
        } else {
            let report = progress.then(|| reporter(reply.clone()));
            control.answer(&method, &params, token, report)
        };
        drop(registered);
        // The connection may have gone while the request ran.
        let _ = reply.send(answer);
    }
    Ok(())
}

/// Reads one connection's requests, one line each, and writes each reply with the request's `id`.
fn connection(stream: TcpStream, jobs: &Sender<Job>, running: &Running) -> io::Result<()> {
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
        let method = request.get("method").and_then(Value::as_str).unwrap_or_default().to_string();
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        if method == "control.cancel" {
            writeln!(writer, "{}", with_id(reply(cancel(running, &params)), &id))?;
            continue;
        }
        let token = Token::new();
        let registered = match request.get("cancelKey") {
            None | Some(Value::Null) => None,
            Some(key) => match Registered::new(running, key, &token) {
                Ok(registered) => Some(registered),
                Err(e) => {
                    writeln!(writer, "{}", with_id(reply(Err(e)), &id))?;
                    continue;
                }
            },
        };
        let progress = request.get("progress").and_then(Value::as_bool).unwrap_or(false);
        let (to, replies) = channel::<Value>();
        if jobs.send(Job { method, params, token, progress, registered, reply: to }).is_err() {
            return refuse(writer, "the server is shutting down; closing the connection");
        }
        let answer = loop {
            match replies.recv() {
                Ok(line) if line.get("ok").is_none() && line.get("progress").is_some() => writeln!(writer, "{}", with_id(line, &id))?,
                Ok(answer) => break answer,
                Err(_) => break json!({"ok": false, "error": "the server stopped before answering"}),
            }
        };
        writeln!(writer, "{}", with_id(answer, &id))?;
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
        assert!(methods["result"]["methods"].as_array().unwrap().iter().any(|m| m == "events.list"));
    }

    #[test]
    fn the_pointer_tools_draw_over_the_channel_and_a_restricted_server_refuses_them() {
        let mut c = Client::connect(start(headless));
        c.call("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "A"}}));
        let methods = c.call("control.methods", json!({}));
        assert!(methods["result"]["methods"].as_array().unwrap().iter().any(|m| m == "edit.pointer"));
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
        // A line over the limit is refused without being held.
        let mut c = Client::connect(addr);
        let mut big = vec![b' '; MAX_LINE as usize + 10];
        big.push(b'\n');
        let _ = c.reader.get_mut().write_all(&big);
        // The server closes with input unread, so the reply may be lost to a reset; the connection must end.
        if let Some(reply) = c.line() {
            assert_eq!(reply["ok"], false);
        }
        assert!(c.line().is_none(), "the connection is closed");
        // Blank lines are skipped; ids of any JSON type come back.
        let mut c = Client::connect(addr);
        c.send_raw(b"\n  \n{\"id\":\"x\",\"method\":\"control.methods\"}\n");
        assert_eq!(c.line().unwrap()["id"], "x");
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
        assert!(c.call("control.methods", json!({}))["result"]["methods"].as_array().unwrap().iter().any(|m| m == "tool.ping"));
    }
}
