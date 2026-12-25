//! Where the tools run: in this process, or in a running app.

use std::sync::Arc;
use std::time::Duration;

use glyphcraft_editing::ToolSession;
use glyphcraft_engine::Session;
use glyphcraft_engine::events::ListQuery;
use glyphcraft_engine::file_access::tell;
#[cfg(not(target_arch = "wasm32"))]
use glyphcraft_engine::work;
use serde_json::{Value, json};

/// The app's default control port. The sibling Crafting Apps default to 7979; GlyphCraft uses its
/// own so agents driving two apps at once do not reach the wrong one.
pub const DEFAULT_ADDR: &str = "127.0.0.1:7985";

/// Wakes the thread that owns the session, from any other thread.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub trait Backend {
    /// Runs a command; `Err` is the message shown to the agent.
    fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String>;
    /// Runs a read-only query (a command that changes nothing). The default runs it as a command; the caller has
    /// checked that it is a query.
    fn query(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.execute(command, params)
    }
    /// The command catalogue, optionally filtered.
    fn commands(&mut self, pattern: Option<&str>) -> Result<Value, String>;
    fn inspect(&mut self) -> Result<Value, String>;
    /// One phrase for `initialize`: which backend this is.
    fn describe(&self) -> String;
    /// Whether a running app answers [`Backend::control`]: the window tools are offered only then.
    fn has_app(&self) -> bool {
        false
    }
    /// Whether a call nobody asked for may go out now. The subscribed resources are read again once a second, and that
    /// must not open an app the person closed.
    fn at_hand(&self) -> bool {
        true
    }
    /// Calls a control method of the running app (`docs/control-protocol.md`), such as
    /// `ui.screenshot`. Without an app it fails with [`NEEDS_APP`].
    fn control(&mut self, method: &str, _params: &Value) -> Result<Value, String> {
        Err(format!("`{method}` {NEEDS_APP}"))
    }
    /// The event log's entries `query` asks for (`docs/control-protocol.md` § Events): `{events, last, dropped,
    /// more}`. A running app answers its `events.list` method, which reads only `since`; the rest of the query
    /// filters its reply here.
    fn events(&mut self, query: &ListQuery) -> Result<Value, String> {
        self.control("events.list", &json!({"since": query.since})).map(|reply| query.filter_reply(reply))
    }
    /// Empties the event log: `{cleared}`. A running app answers its `events.clear` method.
    fn clear_events(&mut self) -> Result<Value, String> {
        self.control("events.clear", &json!({}))
    }
    /// Whether the pointer tools run in this process: `edit.*` methods answer [`Backend::edit`].
    fn has_edit(&self) -> bool {
        false
    }
    /// Calls one of the headless editing methods ([`glyphcraft_editing::METHODS`]; `docs/control-protocol.md`). A
    /// running app answers the window's `ui.*` methods instead.
    fn edit(&mut self, method: &str, _params: &Value) -> Result<Value, String> {
        Err(format!("`{method}` needs a headless session: use `mcp --headless`, or `pointer` and `key` with the running app"))
    }
    /// Calls one of the live-preview methods (`interaction.begin`, `interaction.preview`, `interaction.commit`,
    /// `interaction.cancel`, `interaction.state`; `docs/control-protocol.md`). Only a session in this process has them:
    /// the running app drives its own previews from its dialogs and drags.
    fn interaction(&mut self, method: &str, _params: &Value) -> Result<Value, String> {
        Err(format!("`{method}` needs a headless session: the running app drives its own previews from its dialogs and drags"))
    }
    /// The folders files are opened from and saved to: `{read_folder, write_folder, unrestricted?}`, a folder `null` when
    /// there is none. A running app answers its `agent.folders` method.
    fn folders(&mut self) -> Result<Value, String> {
        self.control("agent.folders", &json!({}))
    }
    /// Records a failure that was not a command run in the event log. A running app keeps its own
    /// log of what reaches it, so only the in-process session records here.
    fn record_error(&mut self, _message: &str) {}
    /// Work beside the requests (recovery copies, folder polling). [`crate::control::serve`] calls it before it waits
    /// for a request, and again once the time it returned has passed or the [`Wake`] was called. `None`: nothing
    /// waits. The stdio and HTTP transports never call it.
    fn idle(&mut self) -> Option<Duration> {
        None
    }
    /// Takes what calls for an [`idle`](Self::idle) from another thread; given once, before the first request.
    fn on_wake(&mut self, _wake: Wake) {}
}

/// Why a window tool fails without the app; it follows the tool's or method's name.
pub const NEEDS_APP: &str = "needs the running app: turn on Settings › AI Agents › Let AI agents use this window there and start `glyphcraft-cli mcp` again, or start the app with `glyphcraft --control 7985` and attach with `glyphcraft-cli mcp --connect 127.0.0.1:7985`";

/// An engine session inside this process: everything except UI-only commands.
pub struct Headless(pub Session, pub ToolSession);

impl Headless {
    pub fn new() -> Self {
        Self(Session::new(), ToolSession::new())
    }
    pub fn with_document() -> Self {
        Self(Session::with_document(), ToolSession::new())
    }
}

impl Default for Headless {
    fn default() -> Self {
        Self::new()
    }
}

impl Backend for Headless {
    fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.0.look_again();
        let reply = self.0.execute(command, params).map_err(|e| match e {
            // Commands that only change the window live in the app, not in the engine.
            glyphcraft_engine::EngineError::UnknownCommand(_) => {
                format!("{e} (if it is a window or view command, it needs the open window: see `glyphcraft-cli mcp --help`)")
            }
            other => other.to_string(),
        });
        tell(command, reply)
    }
    fn query(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.0.look_again();
        let reply = self.0.query(command, params).map_err(|e| e.to_string());
        tell(command, reply)
    }
    fn commands(&mut self, pattern: Option<&str>) -> Result<Value, String> {
        self.execute("commands.list", &json!({"pattern": pattern}))
    }
    fn inspect(&mut self) -> Result<Value, String> {
        tell("document.inspect", Ok(self.0.inspect()))
    }
    fn events(&mut self, query: &ListQuery) -> Result<Value, String> {
        tell("events.list", Ok(self.0.events_filtered(query).to_json()))
    }
    fn clear_events(&mut self) -> Result<Value, String> {
        Ok(json!({"cleared": self.0.clear_events()}))
    }
    fn folders(&mut self) -> Result<Value, String> {
        let scope = glyphcraft_engine::file_access::scope();
        let shown = |path: Option<&std::path::Path>| path.map(|p| p.to_string_lossy().into_owned());
        Ok(match scope.roots() {
            Some(roots) => json!({"read_folder": shown(roots.read_root()), "write_folder": shown(roots.write_root())}),
            None => json!({"read_folder": null, "write_folder": null, "unrestricted": true}),
        })
    }
    fn record_error(&mut self, message: &str) {
        self.0.record_error(message);
    }
    fn has_edit(&self) -> bool {
        true
    }
    fn edit(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        let Headless(session, tools) = self;
        tell(method, tools.call(session, method, params).unwrap_or_else(|| Err(format!("unknown editing method `{method}`"))))
    }
    fn interaction(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        tell(method, self.interact(method, params))
    }
    fn describe(&self) -> String {
        "headless session".into()
    }
}

impl Headless {
    fn interact(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        let session = &mut self.0;
        let error = |e: glyphcraft_engine::EngineError| format!("{method}: {e}");
        let mut reply = match method {
            "interaction.begin" => {
                let label = params.get("label").and_then(Value::as_str).filter(|l| !l.trim().is_empty() && l.chars().count() <= MAX_LABEL);
                let label = label.ok_or_else(|| format!("{method}: `label` (the undo step's name, at most {MAX_LABEL} characters) is required"))?;
                session.begin(label).map_err(error)?;
                json!({})
            }
            "interaction.preview" => {
                let command =
                    params.get("command").and_then(Value::as_str).ok_or_else(|| format!("{method}: `command` (a command id) is required"))?;
                let inner = params.get("params").cloned().filter(|p| !p.is_null()).unwrap_or_else(|| json!({}));
                json!({"result": session.preview(command, &inner).map_err(error)?})
            }
            "interaction.commit" => {
                let changed = session.commit().map_err(error)?;
                match session.committed() {
                    Some(result) => json!({"changed": changed, "result": result}),
                    None => json!({"changed": changed}),
                }
            }
            "interaction.cancel" => {
                session.cancel().map_err(error)?;
                json!({"cancelled": true})
            }
            "interaction.state" => json!({}),
            other => return Err(format!("unknown interaction method `{other}`")),
        };
        if let (Value::Object(reply), Value::Object(state)) = (&mut reply, interaction_state(session)) {
            reply.extend(state);
        }
        Ok(reply)
    }
}

/// Longest interaction label, in characters.
const MAX_LABEL: usize = 200;

/// `{running, label, document, revision, dialog}`: whether an interaction runs and its label, the active document's
/// index and revision (a running interaction's document is the active one), and the open dialog.
fn interaction_state(session: &Session) -> Value {
    let inspect = session.inspect();
    let document = inspect.get("active").cloned().unwrap_or(Value::Null);
    let revision =
        document.as_u64().and_then(|i| inspect.get("documents")?.get(usize::try_from(i).ok()?)?.get("revision").cloned()).unwrap_or(Value::Null);
    json!({
        "running": session.interaction().is_some(),
        "label": session.interaction(),
        "document": document,
        "revision": revision,
        "dialog": session.dialog_state(),
    })
}

/// What a client that goes away leaves for its server to cancel: a running interaction, or an open dialog with the
/// number of its session (a dialog that runs its command on OK holds no interaction).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Live(Option<u64>);

impl Live {
    /// Reads it from an `interaction.state` reply; `None` when nothing runs and no dialog is open.
    pub(crate) fn of(state: &Value) -> Option<Self> {
        let dialog = state.get("dialog").and_then(|d| d.get("session")).and_then(Value::as_u64);
        let running = state.get("running").and_then(Value::as_bool) == Some(true);
        (running || dialog.is_some()).then_some(Live(dialog))
    }
}

/// A running app, over its control port (`docs/control-protocol.md`).
#[cfg(not(target_arch = "wasm32"))]
pub struct Remote {
    reader: std::io::BufReader<std::net::TcpStream>,
    addr: String,
    next_id: u64,
    /// Starts the keys this connection's requests are cancelled by.
    key: String,
    /// Set after any transport error: a late reply could otherwise be read as the answer to the
    /// next request.
    broken: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl Remote {
    pub fn connect(addr: &str) -> std::io::Result<Self> {
        let stream = std::net::TcpStream::connect(addr)?;
        stream.set_read_timeout(Some(TICK))?;
        Ok(Self { reader: std::io::BufReader::new(stream), addr: addr.to_string(), next_id: 0, key: connection_key(), broken: false })
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        if self.broken {
            return Err(format!("the connection to the app at {} was lost; start the MCP server again", self.addr));
        }
        if work::cancelled() {
            return Err("cancelled".into());
        }
        let result = self.exchange(method, params);
        if let Err(Transport(_)) = &result {
            self.broken = true;
        }
        result.map_err(|e| match e {
            Transport(message) | Refused(message) => message,
        })
    }

    fn exchange(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
        use std::io::Write as _;
        self.next_id += 1;
        let id = self.next_id;
        let key = format!("{}.{id}", self.key);
        let request = json!({"id": id, "method": method, "params": params, "cancelKey": key, "progress": true});
        let addr = self.addr.clone();
        writeln!(self.reader.get_mut(), "{request}").map_err(|e| Transport(format!("lost the connection to the app at {addr}: {e}")))?;
        let mut cancelled = false;
        loop {
            let line = self.read_line(|| {
                if work::cancelled() && !std::mem::replace(&mut cancelled, true) {
                    cancel(&addr, &key);
                }
            })?;
            let reply: Value =
                serde_json::from_slice(&line).map_err(|e| Transport(format!("the app at {addr} sent a reply that is not JSON: {e}")))?;
            // A reply without our id is the server refusing the connection or the request line.
            match reply.get("id").and_then(Value::as_u64) {
                Some(got) if got == id => {}
                Some(got) => return Err(Transport(format!("the app at {addr} answered request {got} when {id} was asked"))),
                None => {
                    let why = reply.get("error").and_then(Value::as_str).unwrap_or("no reason given");
                    return Err(Transport(format!("the app at {addr} refused the request: {why}")));
                }
            }
            if let (None, Some(progress)) = (reply.get("ok"), reply.get("progress")) {
                let number = |key: &str| progress.get(key).and_then(Value::as_u64).unwrap_or(0);
                work::relay(number("done"), number("total"), progress.get("message").and_then(Value::as_str).unwrap_or(""));
                continue;
            }
            if reply.get("ok").and_then(Value::as_bool) == Some(true) {
                // The app did it: a cancel came too late.
                if work::cancelled() && !READS.contains(&method) {
                    work::keep();
                }
                return Ok(reply.get("result").cloned().unwrap_or(Value::Null));
            }
            return Err(Refused(reply.get("error").and_then(Value::as_str).unwrap_or("the app reported an error without a message").to_string()));
        }
    }

    /// The next line, at most [`MAX_REPLY`] bytes; `tick` runs about every [`TICK`] until it is there.
    fn read_line(&mut self, mut tick: impl FnMut()) -> Result<Vec<u8>, CallError> {
        use std::io::{BufRead as _, ErrorKind, Read as _};
        let addr = self.addr.clone();
        let started = std::time::Instant::now();
        let mut line = Vec::new();
        loop {
            tick();
            let left = MAX_REPLY.saturating_sub(line.len() as u64);
            // What a timeout cuts off stays in `line`.
            match (&mut self.reader).take(left).read_until(b'\n', &mut line) {
                Ok(_) if line.ends_with(b"\n") => return Ok(line),
                Ok(0) if line.is_empty() => return Err(Transport(format!("the app at {addr} closed the connection"))),
                Ok(_) => {
                    return Err(Transport(format!("the app at {addr} sent a reply that was cut off or is larger than {MAX_REPLY} bytes")));
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if started.elapsed() >= REPLY_TIMEOUT {
                        return Err(Transport(format!("the app at {addr} did not answer within {} seconds", REPLY_TIMEOUT.as_secs())));
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(Transport(format!("lost the connection to the app at {addr}: {e}"))),
            }
        }
    }
}

/// The catalogue `all` with only the commands whose id or label holds `pattern`.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn matching(mut all: Value, pattern: Option<&str>) -> Value {
    if let (Some(pattern), Some(list)) = (pattern.map(str::to_lowercase), all.get_mut("commands").and_then(Value::as_array_mut)) {
        let has = |c: &Value, key: &str| c.get(key).and_then(Value::as_str).is_some_and(|s| s.to_lowercase().contains(&pattern));
        list.retain(|c| has(c, "id") || has(c, "label"));
    }
    all
}

/// The methods a request makes before the one it is for.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const READS: &[&str] = &["engine.commands", "document.inspect", "ui.dialog.inspect", "ui.elements"];
/// Most bytes of one reply, so a wrong peer cannot fill memory.
#[cfg(not(target_arch = "wasm32"))]
const MAX_REPLY: u64 = 64 << 20;
/// How long the app may be silent while a request runs.
#[cfg(not(target_arch = "wasm32"))]
const REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
/// How often a waiting call looks whether it was cancelled.
#[cfg(not(target_arch = "wasm32"))]
const TICK: std::time::Duration = std::time::Duration::from_millis(100);

/// Asks the app to cancel the request `key`, on a connection of its own: the request's is busy. Whether that worked
/// shows in the request's reply.
#[cfg(not(target_arch = "wasm32"))]
fn cancel(addr: &str, key: &str) {
    use std::io::{Read as _, Write as _};
    const WAIT: std::time::Duration = std::time::Duration::from_secs(2);
    let Ok(mut stream) = std::net::TcpStream::connect(addr) else { return };
    if stream.set_read_timeout(Some(WAIT)).is_err() || stream.set_write_timeout(Some(WAIT)).is_err() {
        return;
    }
    let request = json!({"id": 1, "method": "control.cancel", "params": {"key": key}});
    if writeln!(stream, "{request}").is_ok() {
        // Wait for the reply, so closing the connection does not overtake the request.
        let _ = stream.read(&mut [0u8; 256]);
    }
}

/// A key no other connection has. Unguessable, but not a credential: the control port has no authentication.
#[cfg(not(target_arch = "wasm32"))]
fn connection_key() -> String {
    use std::hash::{BuildHasher as _, Hasher as _};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    format!("mcp-{:016x}", hasher.finish())
}

/// Why a call failed: the connection can no longer be trusted, or the app said no.
#[cfg(not(target_arch = "wasm32"))]
enum CallError {
    Transport(String),
    Refused(String),
}
#[cfg(not(target_arch = "wasm32"))]
use CallError::{Refused, Transport};

#[cfg(not(target_arch = "wasm32"))]
impl Backend for Remote {
    fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.call("engine.execute", json!({"command": command, "params": params}))
    }
    fn commands(&mut self, pattern: Option<&str>) -> Result<Value, String> {
        self.call("engine.commands", json!({})).map(|all| matching(all, pattern))
    }
    fn inspect(&mut self) -> Result<Value, String> {
        self.call("document.inspect", json!({}))
    }
    fn describe(&self) -> String {
        format!("attached to the running app at {}", self.addr)
    }
    fn has_app(&self) -> bool {
        true
    }
    fn control(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.call(method, params.clone())
    }
}

/// The browser cannot open TCP connections; the type exists so code that names it still builds.
#[cfg(target_arch = "wasm32")]
pub struct Remote;
