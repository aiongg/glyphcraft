//! GlyphCraft MCP server (L6): the [Model Context Protocol](https://modelcontextprotocol.io) over
//! stdio, newline-delimited JSON-RPC 2.0, or over HTTP ([`http`]). See `docs/mcp.md`.
//!
//! Two backends answer the tools:
//! - [`Headless`]: an engine session inside this process.
//! - [`Remote`]: a running GlyphCraft app, reached over its control port (`glyphcraft --control`),
//!   so the agent's changes appear in the window.
//!
//! Attached to an app, the server also offers window tools ([`ui_tools`]): a screenshot, glyph
//! renders, mouse and keyboard input, menus and dialogs.
//!
//! Besides the tools the server offers workflow prompts ([`prompts`]), resources and argument
//! completion ([`resources`]) and log notifications. A [`Policy`] decides which commands a client may
//! run; everything it cannot place is refused. Automation roots
//! ([`glyphcraft_engine::file_access`]), given with [`Server::with_roots`], confine the files the
//! commands read and write: the server puts them in force around every request.
//!
//! The server answers one request at a time; a reply follows the notifications the request
//! produced. While a request runs its progress can go out and it can be cancelled ([`stdio`],
//! [`http`]), and a client can subscribe to resources ([`subscriptions`]). It never panics on input: malformed JSON, wrong types and unknown methods get
//! JSON-RPC errors, and a bug inside a tool becomes an error result.
#![forbid(unsafe_code)]

mod backend;
pub mod control;
mod edit_tools;
pub mod http;
mod interaction_tools;
pub mod policy;
mod prompts;
mod resources;
mod stdio;
mod subscriptions;
mod tasks;
mod ui_tools;
#[cfg(not(target_arch = "wasm32"))]
mod window;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use backend::{Backend, DEFAULT_ADDR, Headless, Remote, Wake};
use glyphcraft_engine::file_access::{self, AutomationRoots};
use glyphcraft_engine::guard;
use glyphcraft_engine::work::{self, Token};
pub use policy::Policy;
use serde_json::{Value, json};
pub use stdio::{MAX_QUEUED, MAX_QUEUED_BYTES};
pub use subscriptions::MAX_SUBSCRIPTIONS;
#[cfg(not(target_arch = "wasm32"))]
pub use window::Window;

/// Protocol revisions this server speaks, newest first. `2025-03-26` is left out on purpose: that
/// revision requires JSON-RPC batches, which this server does not accept.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2024-11-05"];
/// Longest request line accepted.
pub const MAX_LINE: usize = 4 << 20;
/// Most log notifications held for one reply; later ones are dropped.
pub const MAX_PENDING_NOTIFICATIONS: usize = 1_000;
/// Most entries read from the backend's command catalogue.
pub const MAX_CATALOGUE: usize = 100_000;
/// Most progress notifications sent for one request, and the least time between two of them.
pub const MAX_PROGRESS: u32 = 1_000;
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
/// Longest progress message, in characters, and longest progress token or request id, in bytes of JSON.
const MAX_PROGRESS_MESSAGE: usize = 200;
const MAX_ID_LEN: usize = 256;

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const RESOURCE_NOT_FOUND: i64 = -32002;

/// The protocol's log levels (RFC 5424 severities), least severe first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Debug,
    Info,
    Notice,
    Warning,
    Error,
    Critical,
    Alert,
    Emergency,
}

impl LogLevel {
    const ALL: [LogLevel; 8] = [
        LogLevel::Debug,
        LogLevel::Info,
        LogLevel::Notice,
        LogLevel::Warning,
        LogLevel::Error,
        LogLevel::Critical,
        LogLevel::Alert,
        LogLevel::Emergency,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Debug => "debug",
            LogLevel::Info => "info",
            LogLevel::Notice => "notice",
            LogLevel::Warning => "warning",
            LogLevel::Error => "error",
            LogLevel::Critical => "critical",
            LogLevel::Alert => "alert",
            LogLevel::Emergency => "emergency",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.as_str() == text)
    }
}

/// Sends one notification to the client.
type Notify = Rc<dyn Fn(&Value)>;

pub struct Server {
    backend: Box<dyn Backend>,
    policy: Policy,
    /// The folders the commands may read and write; `None`: anywhere.
    roots: Option<Arc<AutomationRoots>>,
    /// Command id → what the policy needs to know about it, read from the backend when the
    /// policy first needs it.
    catalogue: Option<HashMap<String, policy::CommandFacts>>,
    /// What is kept for the client the current request comes from.
    client: subscriptions::Client,
    /// Notifications produced while answering the current request.
    pending: Vec<Value>,
    /// Sends a notification while a request runs; only a transport that can has one.
    notify: Option<Notify>,
    /// Cancels the next request handled; a transport that takes cancellations gives one.
    token: Option<Arc<Token>>,
}

/// The live-preview methods of a headless session (`docs/control-protocol.md`, Without a window).
pub const INTERACTION_METHODS: &[&str] =
    &["interaction.begin", "interaction.preview", "interaction.commit", "interaction.cancel", "interaction.state"];

/// Most queries one `run_queries` call or `engine.queries` request runs.
pub const MAX_QUERIES: usize = 64;

/// The tools offered to agents. `run_command` reaches every command; the others save a round trip.
fn tools() -> Value {
    json!([
        {
            "name": "list_commands",
            "description": "List GlyphCraft commands: id, label, menu path, shortcut, a description of the parameters each takes and what it returns, and whether it is enabled now. Call this first to find the command for a task. With detail, each entry also has paramKeys (name, optional, type, choices, default), resultKeys and inputSchema (a JSON Schema for the parameters).",
            "inputSchema": {"type": "object", "properties": {"pattern": {"type": "string", "description": "Only commands whose id or label contains this text (case-insensitive)."}, "detail": {"type": "boolean", "description": "Add paramKeys, resultKeys and inputSchema to every entry (default false)."}}}
        },
        {
            "name": "run_command",
            "description": "Run any GlyphCraft command by id with JSON parameters, as listed by list_commands. Changes are undoable (edit.undo). A command that fails changes nothing.",
            "inputSchema": {"type": "object", "required": ["command"], "properties": {"command": {"type": "string", "description": "A command id, for example glyph.newGlyph."}, "params": {"type": "object", "description": "The command's parameters."}}}
        },
        {
            "name": "inspect_document",
            "description": "Summarize the open fonts: id (the `document` events carry), title, file path, unsaved changes, revision number (it grows with every change), family name, glyph count, masters, the undo and redo steps, whether undo and redo are possible, whether the font is view-only, its file format and collection face; also the running interaction and the open projects.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "list_events",
            "description": "List what happened since a point: commands run (id, label, ok, the active document's revision after it, error, the document changed and what changed in it), documents opened, saved and closed, and other failures, oldest first, from a ring of the last 1,000, optionally only some kinds, one document's, or a limited page. Pass the reply's last as since next time; dropped: true says some events after since already left the ring; more: true says the limit cut the page.",
            "inputSchema": {"type": "object", "properties": {
                "since": {"type": "integer", "minimum": 0, "description": "Only events with a larger sequence number (default 0: all the ring holds)."},
                "kinds": {"type": "array", "items": {"type": "string"}, "maxItems": 32, "description": "Only events of these kinds: command, document, interaction, tool, selection, error, dialog (default: every kind)."},
                "document": {"type": "integer", "minimum": 0, "description": "Only events about the document with this id (default: every event)."},
                "limit": {"type": "integer", "minimum": 1, "maximum": 1000, "description": "At most this many events; more: true says the page was cut, and last is then the last returned event's number."}
            }}
        },
        {
            "name": "agent_folders",
            "description": "Where GlyphCraft opens and saves files for you. Put files it should open in read_folder, or a folder below it, and find what it saves in write_folder. The person may have set other folders. null means there is no such folder now; unrestricted: true means files are not kept to folders.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "run_queries",
            "description": "Run up to 64 read-only queries (commands that change nothing, such as glyph.getInfo) in one call, all from the same state. Returns the active document's index and revision and one result per query, in order: {ok: true, result} or {ok: false, error}. A query that fails, or a command that is not a query, fails alone.",
            "inputSchema": {"type": "object", "required": ["queries"], "properties": {"queries": {"type": "array", "maxItems": 64, "description": "The queries, in order.", "items": {"type": "object", "required": ["command"], "properties": {"command": {"type": "string", "description": "A query's command id."}, "params": {"type": "object", "description": "Its parameters."}}}}}}
        }
    ])
}

/// A tool's answer: its content, or the reason it failed. A failed tool is a result the agent
/// reads, not a protocol error.
fn tool_result(result: Result<Vec<Value>, String>) -> Value {
    match result {
        Ok(content) => json!({"content": content, "isError": false}),
        Err(message) => json!({"content": [{"type": "text", "text": message}], "isError": true}),
    }
}

fn error(id: &Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

/// Whether `id` can be a request id or a progress token: a short string or a number.
fn is_id(id: &Value) -> bool {
    match id {
        Value::String(text) => text.len() <= MAX_ID_LEN,
        Value::Number(_) => true,
        _ => false,
    }
}

/// The id a request can be cancelled by: not a notification's, nor `initialize`'s.
fn request_key(message: &Value) -> Option<String> {
    let method = message.get("method").and_then(Value::as_str)?;
    let id = message.get("id").filter(|id| is_id(id) && method != "initialize")?;
    Some(id.to_string())
}

/// List methods take a cursor only to continue a list; this server returns every list whole.
fn no_cursor(params: &Value) -> Result<(), (i64, String)> {
    match params.get("cursor") {
        None | Some(Value::Null) => Ok(()),
        Some(_) => Err((INVALID_PARAMS, "unknown cursor: this server returns whole lists".into())),
    }
}

impl Server {
    /// A server that admits every command and file.
    pub fn new(backend: Box<dyn Backend>) -> Self {
        Self::with_policy(backend, Policy::unrestricted())
    }

    pub fn with_policy(backend: Box<dyn Backend>, policy: Policy) -> Self {
        Self { backend, policy, roots: None, catalogue: None, client: Default::default(), pending: Vec::new(), notify: None, token: None }
    }

    /// Confines the files the commands read and write to `roots` (`None`: anywhere). The engine
    /// checks them, so the backend must run the engine in this process ([`Headless`]): a running
    /// app confines itself (`glyphcraft --control PORT --automation-read-root DIR …`).
    pub fn with_roots(mut self, roots: Option<Arc<AutomationRoots>>) -> Self {
        self.roots = roots;
        self
    }

    /// The tools this server offers: the window tools only when a running app answers them, `render` always.
    fn tool_list(&self) -> Value {
        let mut list = tools();
        if let Some(all) = list.as_array_mut() {
            if let Some(tasks) = tasks::list().as_array() {
                all.extend(tasks.iter().cloned());
            }
            if self.backend.has_edit() {
                all.extend(edit_tools::list(self.policy.is_restricted()));
                if !self.policy.is_read_only() {
                    all.extend(interaction_tools::list());
                }
            }
            if self.backend.has_app() {
                all.extend(ui_tools::list(self.policy.is_restricted()));
            } else {
                all.push(ui_tools::headless());
            }
        }
        list
    }

    /// The log notifications produced since the last call, as JSON-RPC lines. A transport sends
    /// them before the reply to the request that produced them.
    pub fn take_notifications(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending).into_iter().map(|n| n.to_string()).collect()
    }

    fn log(&mut self, level: LogLevel, data: Value) {
        if self.client.log_level.is_some_and(|min| level >= min) && self.pending.len() < MAX_PENDING_NOTIFICATIONS {
            self.pending.push(json!({
                "jsonrpc": "2.0",
                "method": "notifications/message",
                "params": {"level": level.as_str(), "logger": "glyphcraft", "data": data},
            }));
        }
    }

    /// Answers one line. `None`: the line was a notification (or blank) and gets no reply.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        if line.trim().is_empty() {
            return None;
        }
        let reply = if line.len() > MAX_LINE {
            Some(error(&Value::Null, INVALID_REQUEST, format!("a request line may be at most {MAX_LINE} bytes")))
        } else {
            match serde_json::from_str::<Value>(line) {
                Err(e) => Some(error(&Value::Null, PARSE_ERROR, format!("not valid JSON: {e}"))),
                Ok(request) => self.handle(&request),
            }
        };
        reply.map(|r| r.to_string())
    }

    fn handle(&mut self, request: &Value) -> Option<Value> {
        let token = self.token.take().unwrap_or_default();
        let roots = self.roots.clone();
        let reply = file_access::confine(roots.as_ref(), || self.handle_confined(request, &token));
        self.poll_updates();
        reply
    }

    /// Sends the progress of a request whose `_meta` has a `progressToken`, at most every [`PROGRESS_INTERVAL`] and
    /// [`MAX_PROGRESS`] times.
    fn reporter(&self, params: &Value) -> Option<work::Report> {
        let notify = self.notify.clone()?;
        let token = params.get("_meta")?.get("progressToken").filter(|t| is_id(t))?.clone();
        let (last, sent) = (Cell::new(None::<Instant>), Cell::new((0u32, 0u64)));
        Some(Rc::new(move |done: u64, total: u64, message: &str| {
            let (count, before) = sent.get();
            let now = Instant::now();
            // Progress only grows.
            let due = last.get().is_none_or(|last| now.saturating_duration_since(last) >= PROGRESS_INTERVAL);
            if !due || count >= MAX_PROGRESS || (count > 0 && done <= before) {
                return;
            }
            last.set(Some(now));
            sent.set((count + 1, done));
            let message: String = file_access::told_error(message.to_string()).chars().take(MAX_PROGRESS_MESSAGE).collect();
            notify(&json!({
                "jsonrpc": "2.0",
                "method": "notifications/progress",
                "params": {"progressToken": token, "progress": done, "total": total, "message": message},
            }));
        }))
    }

    fn handle_confined(&mut self, request: &Value, token: &Arc<Token>) -> Option<Value> {
        let Some(obj) = request.as_object() else {
            return Some(error(&Value::Null, INVALID_REQUEST, "a request is a JSON object (batches are not supported)"));
        };
        // A request without an id is a notification: it is never answered.
        let id = obj.get("id").cloned();
        if id.as_ref().is_some_and(|id| !(id.is_string() || id.is_number())) {
            return Some(error(&Value::Null, INVALID_REQUEST, "`id` must be a string or a number"));
        }
        // A response from the client (to a request this server never sends) is ignored.
        if !obj.contains_key("method") && (obj.contains_key("result") || obj.contains_key("error")) {
            return None;
        }
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return Some(error(&id.unwrap_or(Value::Null), INVALID_REQUEST, "`method` (a string) is required"));
        };
        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        let id = id?;
        let report = self.reporter(&params);
        let outcome = work::with(Arc::clone(token), report, || guard::catch_panic(|| self.dispatch(method, &params)));
        // The client expects no reply to a request it cancelled, unless the cancel came too late.
        if token.is_cancelled() {
            return None;
        }
        Some(match outcome {
            Ok(Ok(result)) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Ok(Err((code, message))) => error(&id, code, message),
            Err(panic) => {
                self.log(LogLevel::Error, json!({"method": method, "internalError": panic}));
                error(&id, -32603, format!("internal error (please report it): {panic}"))
            }
        })
    }

    fn dispatch(&mut self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        match method {
            "initialize" => {
                let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
                let version = PROTOCOL_VERSIONS.iter().find(|v| **v == asked).or(PROTOCOL_VERSIONS.first()).copied().unwrap_or("2025-06-18");
                let mut instructions = format!(
                    "GlyphCraft font editor ({}). Every action is a command: call list_commands, then run_command. Prompts walk through common workflows; resources read the font info, masters, exports, glyph list, feature list, one master's kerning, or one glyph, command, custom parameter or feature.",
                    self.backend.describe()
                );
                if let Some(restricted) = self.policy.describe() {
                    instructions.push(' ');
                    instructions.push_str(&restricted);
                }
                if self.backend.has_app() {
                    instructions.push(' ');
                    instructions.push_str(&ui_tools::describe(self.policy.is_restricted()));
                }
                if let Some(roots) = &self.roots {
                    instructions.push_str(&format!(
                        " This server's {}; a path outside them is refused with a message, and macros and other commands that run steps it cannot see are refused.",
                        roots.describe()
                    ));
                }
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}, "prompts": {}, "resources": {"subscribe": true}, "logging": {}, "completions": {}},
                    "serverInfo": {"name": "glyphcraft", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": instructions,
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": self.tool_list()})),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).ok_or((INVALID_PARAMS, "`name` (a tool name) is required".to_string()))?;
                let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                let result = match name {
                    "list_commands" => {
                        self.list_commands(args.get("pattern").and_then(Value::as_str), args.get("detail").and_then(Value::as_bool).unwrap_or(false))
                    }
                    "run_command" => match args.get("command").and_then(Value::as_str) {
                        Some(command) => self.run_command(command, args.get("params").unwrap_or(&Value::Null)),
                        None => Err(self.refuse("`run_command`: `command` (a command id) is required".to_string())),
                    },
                    "inspect_document" => resources::Reader::document(self),
                    "list_events" => match glyphcraft_engine::events::list_query(&args) {
                        Ok(query) => self.backend.events(&query),
                        Err(e) => Err(self.refuse(format!("`list_events`: {e}"))),
                    },
                    "run_queries" => self.run_queries(&args),
                    "agent_folders" => self.backend.folders(),
                    other if tasks::NAMES.contains(&other) => match tasks::call(self, other, &args) {
                        Some(result) => result,
                        None => Err(format!("unknown tool `{other}`")),
                    },
                    other => {
                        if let Some(content) = edit_tools::call(self, other, &args) {
                            return Ok(tool_result(content));
                        }
                        if let Some(content) = interaction_tools::call(self, other, &args) {
                            return Ok(tool_result(content));
                        }
                        return match ui_tools::call(self, other, &args) {
                            Some(content) => Ok(tool_result(content)),
                            None => Err((INVALID_PARAMS, format!("unknown tool `{other}`"))),
                        };
                    }
                };
                Ok(tool_result(result.map(|value| vec![json!({"type": "text", "text": value.to_string()})])))
            }
            "logging/setLevel" => {
                let level = params
                    .get("level")
                    .and_then(Value::as_str)
                    .and_then(LogLevel::parse)
                    .ok_or((INVALID_PARAMS, "`level` is one of debug, info, notice, warning, error, critical, alert, emergency".to_string()))?;
                self.client.log_level = Some(level);
                Ok(json!({}))
            }
            "prompts/list" => {
                no_cursor(params)?;
                Ok(prompts::list())
            }
            "prompts/get" => {
                let name = params.get("name").and_then(Value::as_str).ok_or((INVALID_PARAMS, "`name` (a prompt name) is required".to_string()))?;
                let prompt = prompts::find(name).ok_or_else(|| (INVALID_PARAMS, format!("unknown prompt `{name}`")))?;
                let refused: Vec<&str> = prompt.commands.iter().copied().filter(|c| self.admit(c).is_err()).collect();
                self.log(LogLevel::Debug, json!({"prompt": name}));
                prompts::get(prompt, params.get("arguments").unwrap_or(&Value::Null), &refused).map_err(|e| (INVALID_PARAMS, e))
            }
            "resources/list" => {
                no_cursor(params)?;
                Ok(resources::list())
            }
            "resources/templates/list" => {
                no_cursor(params)?;
                Ok(resources::templates())
            }
            "resources/read" => {
                let uri = params.get("uri").and_then(Value::as_str).ok_or((INVALID_PARAMS, "`uri` (a resource URI) is required".to_string()))?;
                if uri.len() > resources::MAX_URI_LEN {
                    return Err((INVALID_PARAMS, format!("a resource URI may be at most {} bytes", resources::MAX_URI_LEN)));
                }
                let resource = resources::parse_uri(uri).map_err(|e| (RESOURCE_NOT_FOUND, e))?;
                self.log(LogLevel::Debug, json!({"resource": uri}));
                resources::read(uri, &resource, self).map_err(|e| (RESOURCE_NOT_FOUND, e))
            }
            "resources/subscribe" => self.subscribe(params),
            "resources/unsubscribe" => self.unsubscribe(params),
            "completion/complete" => self.complete(params),
            other => Err((METHOD_NOT_FOUND, format!("method `{other}` is not supported"))),
        }
    }

    fn complete(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let bad = |m: &str| (INVALID_PARAMS, m.to_string());
        let reference = params.get("ref").ok_or_else(|| bad("`ref` is required"))?;
        let argument = params.get("argument").ok_or_else(|| bad("`argument` ({name, value}) is required"))?;
        let arg_name = argument.get("name").and_then(Value::as_str).ok_or_else(|| bad("`argument.name` is required"))?;
        let value = argument.get("value").and_then(Value::as_str).ok_or_else(|| bad("`argument.value` is required"))?;
        if value.len() > resources::MAX_COMPLETION_INPUT {
            return Err(bad("the value to complete is too long"));
        }
        let source = match reference.get("type").and_then(Value::as_str) {
            Some("ref/resource") => {
                let uri = reference.get("uri").and_then(Value::as_str).ok_or_else(|| bad("`ref.uri` is required"))?;
                Some(
                    resources::template_source(uri, arg_name)
                        .ok_or_else(|| (INVALID_PARAMS, format!("no resource template {uri} with the variable `{arg_name}`")))?,
                )
            }
            Some("ref/prompt") => {
                let name = reference.get("name").and_then(Value::as_str).ok_or_else(|| bad("`ref.name` is required"))?;
                let prompt = prompts::find(name).ok_or_else(|| (INVALID_PARAMS, format!("unknown prompt `{name}`")))?;
                let arg = prompt
                    .arguments
                    .iter()
                    .find(|a| a.name == arg_name)
                    .ok_or_else(|| (INVALID_PARAMS, format!("prompt `{name}` has no argument `{arg_name}`")))?;
                arg.completion
            }
            _ => return Err(bad("`ref.type` is ref/resource or ref/prompt")),
        };
        let empty = json!({"completion": {"values": [], "total": 0, "hasMore": false}});
        let Some(source) = source else { return Ok(empty) };
        // Nothing to offer (no document open, or the query is refused) is an empty list.
        Ok(resources::complete(source, value, self).unwrap_or_else(|e| {
            self.log(LogLevel::Debug, json!({"completion": e}));
            empty
        }))
    }

    /// Whether the policy admits a command by id, reading the catalogue when it needs to know
    /// what the command is. Returns the catalogue entry when it was read.
    fn admit(&mut self, id: &str) -> Result<Option<policy::CommandFacts>, String> {
        if !self.policy.is_restricted() {
            return Ok(None);
        }
        let facts = if self.policy.needs_catalogue() { self.facts(id)? } else { None };
        self.policy.admit(id, facts.as_ref())?;
        Ok(facts)
    }

    fn facts(&mut self, id: &str) -> Result<Option<policy::CommandFacts>, String> {
        if self.catalogue.is_none() {
            let all = self.backend.commands(None)?;
            let list = all.get("commands").and_then(Value::as_array).ok_or("the command catalog has no `commands` list")?;
            if list.len() > MAX_CATALOGUE {
                return Err(format!("the command catalog has more than {MAX_CATALOGUE} entries"));
            }
            self.catalogue = Some(list.iter().filter_map(policy::CommandFacts::from_entry).collect());
        }
        Ok(self.catalogue.as_ref().and_then(|c| c.get(id).cloned()))
    }

    /// Checks a command, for `command.batch` each of its steps, and for `dialog.open` every command the dialog can run;
    /// `depth` counts batches.
    fn check_command(&mut self, id: &str, params: &Value, depth: usize) -> Result<(), String> {
        if depth > policy::MAX_BATCH_NESTING {
            return Err(format!("command.batch nests deeper than {} levels", policy::MAX_BATCH_NESTING));
        }
        self.admit(id)?;
        if id == policy::BATCH_COMMAND && self.policy.is_restricted() {
            for step in params.get("steps").and_then(Value::as_array).into_iter().flatten() {
                // A step without a command id is refused by the batch itself.
                let Some(command) = step.get("command").and_then(Value::as_str) else { continue };
                self.check_command(command, step.get("params").unwrap_or(&Value::Null), depth + 1)?;
            }
        }
        // The dialog's own commands name none, so everything it can run is checked when it opens.
        if id == policy::OPEN_DIALOG_COMMAND && self.policy.is_restricted() {
            for command in glyphcraft_engine::dialog::reachable_commands(params) {
                if command == policy::BATCH_COMMAND {
                    return Err(format!(
                        "this dialog runs steps this server cannot check against its restrictions first; use dialog.params and run the {} it returns",
                        policy::BATCH_COMMAND
                    ));
                }
                self.admit(command)?;
            }
        }
        Ok(())
    }

    /// Records `message`, a failure that was not a command run, in the event log, and returns it.
    fn refuse(&mut self, message: String) -> String {
        self.backend.record_error(&message);
        message
    }

    fn run_command(&mut self, id: &str, params: &Value) -> Result<Value, String> {
        if let Err(reason) = self.check_command(id, params, 0) {
            self.log(LogLevel::Warning, json!({"command": id, "refused": reason}));
            self.backend.record_error(&format!("`{id}` refused: {reason}"));
            return Err(reason);
        }
        let result = self.backend.execute(id, params);
        match &result {
            Ok(_) => self.log(LogLevel::Info, json!({"command": id, "ok": true})),
            Err(e) => self.log(LogLevel::Warning, json!({"command": id, "error": e})),
        }
        result
    }

    /// Runs `{queries: [{command, params?}]}` from one state: `{revision, document, results}`, one result per query in
    /// order, `{ok: true, result}` or `{ok: false, error}`. An item the policy refuses, or whose command is not a
    /// query, fails alone; the others still run.
    fn run_queries(&mut self, params: &Value) -> Result<Value, String> {
        let Some(list) = params.get("queries").and_then(Value::as_array).filter(|list| list.len() <= MAX_QUERIES) else {
            return Err(self.refuse(format!("`queries` is a list of at most {MAX_QUERIES} queries, each {{command, params?}}")));
        };
        let inspect = self.backend.inspect()?;
        let document = inspect.get("active").cloned().unwrap_or(Value::Null);
        let revision =
            document.as_u64().and_then(|i| inspect.get("documents")?.get(usize::try_from(i).ok()?)?.get("revision").cloned()).unwrap_or(Value::Null);
        let mut results = Vec::with_capacity(list.len());
        for item in list {
            results.push(match self.run_query(item) {
                Ok(result) => json!({"ok": true, "result": result}),
                Err(error) => json!({"ok": false, "error": error}),
            });
        }
        Ok(json!({"revision": revision, "document": document, "results": results}))
    }

    /// One item of [`Server::run_queries`].
    fn run_query(&mut self, item: &Value) -> Result<Value, String> {
        let command = item.get("command").and_then(Value::as_str).ok_or("each query is {command, params?} with a command id")?;
        let params = item.get("params").cloned().filter(|p| !p.is_null()).unwrap_or_else(|| json!({}));
        self.check_command(command, &params, 0)?;
        if let Some(facts) = self.facts(command)?
            && !facts.query
        {
            return Err(format!("`{command}` changes the document, so it is not a query: run it with engine.execute or run_command"));
        }
        self.backend.query(command, &params)
    }

    /// One of the live-preview methods ([`INTERACTION_METHODS`]). A read-only server refuses all but
    /// `interaction.state`; the command a preview runs is checked as `run_command` checks it.
    fn interaction(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        if method != "interaction.state" && self.policy.is_read_only() {
            return Err(self.refuse(format!("`{method}` changes documents, and this server is read-only")));
        }
        if method == "interaction.preview" {
            let Some(command) = params.get("command").and_then(Value::as_str) else {
                return Err(self.refuse(format!("{method}: `command` (a command id) is required")));
            };
            let inner = params.get("params").unwrap_or(&Value::Null);
            if let Err(reason) = self.check_command(command, inner, 0) {
                self.log(LogLevel::Warning, json!({"command": command, "refused": reason}));
                self.backend.record_error(&format!("`{command}` refused: {reason}"));
                return Err(reason);
            }
        }
        self.backend.interaction(method, params)
    }

    /// The command catalogue the policy lets this server offer. With `detail`, every entry gets
    /// `paramKeys`, `resultKeys` and `inputSchema` read from its params text, whichever backend
    /// listed it.
    fn list_commands(&mut self, pattern: Option<&str>, detail: bool) -> Result<Value, String> {
        let mut all = self.backend.commands(pattern)?;
        if self.policy.is_restricted() || self.roots.is_some() {
            let list = all.get_mut("commands").and_then(Value::as_array_mut).ok_or("the command catalog has no `commands` list")?;
            let policy = &self.policy;
            let confined = self.roots.is_some();
            list.retain(|c| {
                let id = c.get("id").and_then(Value::as_str).unwrap_or("");
                let facts = policy::CommandFacts::from_entry(c).map(|(_, f)| f);
                policy.admit(id, facts.as_ref()).is_ok() && !(confined && glyphcraft_engine::file_access::command::always_refused(id))
            });
        }
        if detail {
            let list = all.get_mut("commands").and_then(Value::as_array_mut).ok_or("the command catalog has no `commands` list")?;
            list.iter_mut().for_each(glyphcraft_engine::params_doc::add_detail);
        }
        Ok(all)
    }
}

impl resources::Reader for Server {
    fn query(&mut self, command: &str, params: Value) -> Result<Value, String> {
        self.check_command(command, &params, 0)?;
        self.backend.execute(command, &params)
    }
    fn document(&mut self) -> Result<Value, String> {
        self.admit("document.inspect")?;
        self.backend.inspect()
    }
    fn admitted_commands(&mut self) -> Result<Vec<Value>, String> {
        let all = self.list_commands(None, false)?;
        Ok(all.get("commands").and_then(Value::as_array).cloned().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Server {
        Server::new(Box::new(Headless::with_document()))
    }

    /// What the server writes for `input`, line by line.
    fn served(s: &mut Server, input: Vec<u8>) -> Vec<Value> {
        #[derive(Clone, Default)]
        struct Output(Rc<std::cell::RefCell<Vec<u8>>>);
        impl std::io::Write for Output {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.borrow_mut().write(bytes)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let output = Output::default();
        s.serve(std::io::Cursor::new(input), output.clone()).unwrap();
        let text = String::from_utf8(output.0.take()).unwrap();
        text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    fn ask(s: &mut Server, request: Value) -> Value {
        serde_json::from_str(&s.handle_line(&request.to_string()).expect("a reply")).unwrap()
    }

    fn tool(s: &mut Server, name: &str, arguments: Value) -> (bool, String) {
        let r = ask(s, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": arguments}}));
        (r["result"]["isError"].as_bool().unwrap(), r["result"]["content"][0]["text"].as_str().unwrap().to_string())
    }

    #[test]
    fn initialize_negotiates_the_version() {
        let mut s = server();
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}}));
        assert_eq!(r["result"]["protocolVersion"], "2024-11-05");
        // A revision this server does not speak (unknown, or one that needs batches) gets the newest.
        for asked in ["1999-01-01", "2025-03-26"] {
            let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {"protocolVersion": asked}}));
            assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
        }
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {}}));
        assert_eq!(r["result"]["serverInfo"]["name"], "glyphcraft");
        assert!(s.handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        assert_eq!(ask(&mut s, json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}))["result"], json!({}));
    }

    #[test]
    fn an_agent_draws_with_the_pointer_tools_and_a_restricted_server_refuses_them() {
        let mut s = server();
        let (is_error, _) = tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": "agent", "unicodes": ["E001"]}}));
        assert!(!is_error);
        let (is_error, text) = tool(&mut s, "edit_tool_select", json!({"tool": "rectangle"}));
        assert!(!is_error, "{text}");
        let (is_error, _) = tool(&mut s, "edit_selection", json!({"glyph": "agent"}));
        assert!(!is_error);
        let events =
            [("down", 100, 0), ("drag", 250, 300), ("drag", 400, 600), ("up", 400, 600)].map(|(kind, x, y)| json!({"kind": kind, "x": x, "y": y}));
        let (is_error, text) = tool(&mut s, "edit_pointer", json!({"events": events}));
        assert!(!is_error, "{text}");
        let reply = serde_json::from_str::<Value>(&text).unwrap();
        assert_eq!((&reply["busy"], &reply["errors"]), (&json!(false), &json!([])), "{reply}");
        assert_eq!(reply["target"]["glyph"], "agent");
        let (is_error, text) = tool(&mut s, "inspect_document", json!({}));
        assert!(!is_error && text.contains("undo"), "{text}");

        let mut restricted = Server::with_policy(Box::new(Headless::with_document()), Policy::unrestricted().read_only(true));
        let list = ask(&mut restricted, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
        let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"edit_selection") && !names.contains(&"edit_pointer") && !names.contains(&"edit_key"), "{names:?}");
        let (is_error, text) = tool(&mut restricted, "edit_pointer", json!({"events": []}));
        assert!(is_error && text.contains("mouse and keyboard"), "{text}");
    }

    #[test]
    fn an_agent_can_find_and_run_commands() {
        let mut s = server();
        let list = ask(&mut s, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
        let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "list_commands",
                "run_command",
                "inspect_document",
                "list_events",
                "agent_folders",
                "run_queries",
                "open_font",
                "draw_path",
                "set_metrics",
                "export_font",
                "edit_tool_select",
                "edit_tool_list",
                "edit_pointer",
                "edit_key",
                "edit_selection",
                "edit_command",
                "interaction_begin",
                "interaction_preview",
                "interaction_commit",
                "interaction_cancel",
                "render"
            ]
        );

        let (is_error, text) = tool(&mut s, "list_commands", json!({"pattern": "glyph"}));
        assert!(!is_error && text.contains("glyph.newGlyph") && !text.contains("file.save"));
        assert!(!text.contains("inputSchema"));
        let (is_error, text) = tool(&mut s, "list_commands", json!({"pattern": "kerning.pairsPreview", "detail": true}));
        assert!(!is_error, "{text}");
        let listed: Value = serde_json::from_str(&text).unwrap();
        let entry = &listed["commands"][0];
        assert_eq!(entry["id"], "kerning.pairsPreview");
        assert_eq!(entry["inputSchema"]["type"], "object");
        assert_eq!(entry["inputSchema"]["properties"]["order"]["enum"].as_array().map(Vec::len), Some(4));
        assert!(entry["resultKeys"].as_array().unwrap().iter().any(|k| k["name"] == "rows"));
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": "agent", "unicodes": ["E001"]}}));
        assert!(!is_error, "{text}");
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["name"], "agent");
        let (_, text) = tool(&mut s, "inspect_document", json!({}));
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["documents"][0]["undo"], json!(["New Glyph"]));

        // A failing command is a tool result with isError, and says why.
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": "agent"}}));
        assert!(is_error && text.contains("already exists"), "{text}");
        let (is_error, _) = tool(&mut s, "run_command", json!({}));
        assert!(is_error);
    }

    #[test]
    fn malformed_input_gets_json_rpc_errors() {
        let mut s = server();
        let code = |s: &mut Server, line: &str| serde_json::from_str::<Value>(&s.handle_line(line).unwrap()).unwrap()["error"]["code"].as_i64();
        assert_eq!(code(&mut s, "{not json"), Some(PARSE_ERROR));
        assert_eq!(code(&mut s, "[1,2]"), Some(INVALID_REQUEST));
        assert_eq!(code(&mut s, r#"{"id":1}"#), Some(INVALID_REQUEST));
        assert_eq!(code(&mut s, r#"{"id":1,"method":7}"#), Some(INVALID_REQUEST));
        assert_eq!(code(&mut s, r#"{"id":1,"method":"nope"}"#), Some(METHOD_NOT_FOUND));
        assert_eq!(code(&mut s, r#"{"id":1,"method":"tools/call","params":{"name":"nope"}}"#), Some(INVALID_PARAMS));
        assert_eq!(code(&mut s, r#"{"id":1,"method":"tools/call","params":[]}"#), Some(INVALID_PARAMS));
        assert_eq!(code(&mut s, &format!("{{\"id\":1,\"method\":\"{}\"}}", "x".repeat(MAX_LINE))), Some(INVALID_REQUEST));
        assert_eq!(code(&mut s, r#"{"id":null,"method":"ping"}"#), Some(INVALID_REQUEST));
        assert_eq!(code(&mut s, r#"{"id":{"a":1},"method":"ping"}"#), Some(INVALID_REQUEST));
        assert!(s.handle_line("   ").is_none());
        assert!(s.handle_line(r#"{"method":"nope"}"#).is_none(), "an unknown notification is ignored");
        assert!(s.handle_line(r#"{"jsonrpc":"2.0","id":7,"result":{}}"#).is_none(), "a client response is ignored");
    }

    #[test]
    fn serve_skips_an_oversized_line_without_holding_it() {
        let mut s = server();
        let mut input = vec![b'x'; MAX_LINE * 2];
        input.extend_from_slice(b"\n{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"ping\"}\n");
        let lines = served(&mut s, input);
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0]["error"]["code"].as_i64(), lines[1]["id"].as_i64()), (Some(INVALID_REQUEST), Some(5)));
    }

    #[test]
    fn window_commands_explain_themselves_headless() {
        let mut s = server();
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "view.zoomIn"}));
        assert!(is_error && text.contains("it needs the open window") && text.contains("glyphcraft-cli mcp --help"), "{text}");
    }

    #[test]
    fn serve_answers_line_by_line_and_survives_bad_bytes() {
        let mut s = server();
        let input: Vec<u8> = [
            &b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n"[..],
            &b"\xff\xfe\n"[..],
            &b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n"[..],
        ]
        .concat();
        let lines = served(&mut s, input);
        assert_eq!(lines.len(), 3);
        assert_eq!((lines[0]["id"].as_i64(), lines[1]["error"]["code"].as_i64(), lines[2]["id"].as_i64()), (Some(1), Some(PARSE_ERROR), Some(2)));
    }

    #[test]
    fn list_events_reports_commands_and_refusals_after_since() {
        let mut s = restricted(Policy::unrestricted().deny("glyph.remove*").unwrap());
        let (is_error, _) = tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": "ev"}}));
        assert!(!is_error);
        tool(&mut s, "list_commands", json!({}));
        let (is_error, _) = tool(&mut s, "run_command", json!({"command": "glyph.removeGlyph", "params": {"name": "ev"}}));
        assert!(is_error);
        let (is_error, text) = tool(&mut s, "list_events", json!({}));
        assert!(!is_error, "{text}");
        let page: Value = serde_json::from_str(&text).unwrap();
        let events = page["events"].as_array().unwrap();
        assert_eq!(events.len(), 2, "the query is left out: {events:?}");
        assert_eq!(
            (events[0]["kind"].as_str(), events[0]["command"].as_str(), events[0]["ok"].as_bool()),
            (Some("command"), Some("glyph.newGlyph"), Some(true))
        );
        assert_eq!(events[1]["kind"], "error");
        assert!(events[1]["message"].as_str().unwrap().contains("glyph.removeGlyph"), "{}", events[1]);
        let (_, text) = tool(&mut s, "list_events", json!({"since": page["last"]}));
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["events"], json!([]));
        let (is_error, text) = tool(&mut s, "list_events", json!({"since": "x"}));
        assert!(is_error && text.contains("since"), "{text}");
    }

    #[test]
    fn run_queries_answers_each_query_and_respects_the_policy() {
        let mut s = restricted(Policy::unrestricted().read_only(true));
        let queries = json!({"queries": [{"command": "glyph.getInfo", "params": {}}, {"command": "glyph.newGlyph", "params": {"name": "q"}}]});
        let (is_error, text) = tool(&mut s, "run_queries", queries);
        assert!(!is_error, "{text}");
        let reply: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(reply["results"][0]["ok"], true, "{reply}");
        assert_eq!(reply["results"][1]["ok"], false, "{reply}");
        assert!(reply["results"][1]["error"].as_str().unwrap().contains("read-only"), "{reply}");
        assert!(reply["revision"].is_u64(), "{reply}");
        let (is_error, _) = tool(&mut s, "run_queries", json!({"queries": "glyph.getInfo"}));
        assert!(is_error);
    }

    #[test]
    fn interaction_tools_preview_and_commit_headless() {
        let mut s = server();
        let (is_error, text) = tool(&mut s, "interaction_begin", json!({"label": "Scale"}));
        assert!(!is_error, "{text}");
        let (is_error, text) = tool(&mut s, "interaction_preview", json!({"command": "glyph.newGlyph", "params": {"name": "p.alt"}}));
        assert!(!is_error, "{text}");
        let (is_error, text) = tool(&mut s, "interaction_commit", json!({}));
        assert!(!is_error && text.contains("\"changed\":true"), "{text}");
        let (is_error, text) = tool(&mut s, "interaction_cancel", json!({}));
        assert!(is_error && text.contains("no interaction"), "{text}");
        let mut read_only = restricted(Policy::unrestricted().read_only(true));
        let (is_error, text) = tool(&mut read_only, "interaction_begin", json!({"label": "Scale"}));
        assert!(is_error && text.contains("read-only"), "{text}");
    }

    fn restricted(policy: Policy) -> Server {
        Server::with_policy(Box::new(Headless::with_document()), policy)
    }

    fn listed(s: &mut Server) -> Vec<String> {
        let (_, text) = tool(s, "list_commands", json!({}));
        let all: Value = serde_json::from_str(&text).unwrap();
        all["commands"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn read_only_refuses_changes_with_is_error() {
        let mut s = restricted(Policy::unrestricted().read_only(true));
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": "x"}}));
        assert!(is_error && text.contains("read-only"), "{text}");
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "glyph.getInfo", "params": {}}));
        assert!(!is_error, "{text}");
        // It creates the folder when missing.
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "font.features.showSnippetFolder", "params": {"folder": "snippets"}}));
        assert!(is_error && text.contains("read-only"), "{text}");
        let ids = listed(&mut s);
        assert!(ids.iter().any(|i| i == "glyph.getInfo") && !ids.iter().any(|i| i == "glyph.newGlyph"));
        let (_, text) = tool(&mut s, "inspect_document", json!({}));
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["documents"][0]["undo"], json!([]), "nothing ran");
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}));
        assert!(r["result"]["instructions"].as_str().unwrap().contains("restricted"));
    }

    #[test]
    fn deny_beats_allow_in_tools_and_batches() {
        let policy = Policy::unrestricted().allow("glyph.*").unwrap().allow("command.batch").unwrap().deny("glyph.remove*").unwrap();
        let mut s = restricted(policy);
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": "kept"}}));
        assert!(!is_error, "{text}");
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "glyph.removeGlyph", "params": {"glyphs": ["kept"]}}));
        assert!(is_error && text.contains("--deny"), "{text}");
        let (is_error, _) = tool(&mut s, "run_command", json!({"command": "font.info.set", "params": {"values": {"familyName": "X"}}}));
        assert!(is_error);
        // A batch is refused as a whole when one step is.
        let batch = json!({"command": "command.batch", "params": {"steps": [
            {"command": "glyph.newGlyph", "params": {"name": "b"}},
            {"command": "glyph.removeGlyph", "params": {"glyphs": ["kept"]}},
        ]}});
        let (is_error, text) = tool(&mut s, "run_command", batch);
        assert!(is_error && text.contains("glyph.removeGlyph"), "{text}");
        let ids = listed(&mut s);
        assert!(ids.iter().any(|i| i == "glyph.newGlyph") && !ids.iter().any(|i| i == "glyph.removeGlyph" || i == "font.info.set"));
        // Macros run steps the server cannot see.
        let (is_error, _) = tool(&mut s, "run_command", json!({"command": "script.run", "params": {}}));
        assert!(is_error);
    }

    #[test]
    fn a_restricted_server_opens_only_dialogs_whose_commands_it_allows() {
        let mut s = restricted(Policy::unrestricted().deny("file.export*").unwrap());
        let open = |s: &mut Server, params: Value| tool(s, "run_command", json!({"command": "dialog.open", "params": params}));
        for named in [json!({"command": "file.export"}), json!({"dialog": "dialog.exportMetrics"})] {
            let (is_error, text) = open(&mut s, named);
            assert!(is_error && text.contains("--deny"), "{text}");
        }
        // Its steps come from its values, so no check can be made before it runs.
        let (is_error, text) = open(&mut s, json!({"dialog": "dialog.colorPalettes"}));
        assert!(is_error && text.contains("dialog.params"), "{text}");
        let (is_error, text) = open(&mut s, json!({"dialog": "dialog.transformations", "glyphs": ["A"]}));
        assert!(!is_error, "{text}");
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["id"], "dialog.transformations");
    }

    /// A fresh folder holding `in` (the read root), `out` (the write root) and `outside`.
    fn roots(name: &str) -> (std::path::PathBuf, Option<Arc<AutomationRoots>>) {
        let dir = std::env::temp_dir().join(format!("glyphcraft-mcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["in", "out", "outside"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let roots = AutomationRoots::new(Some(&dir.join("in")), Some(&dir.join("out"))).unwrap();
        (dir, roots)
    }

    #[test]
    fn task_tools_draw_set_metrics_and_export_a_font() {
        let (dir, roots) = roots("tasks");
        let mut s = confined(Headless::with_document(), &roots);
        let triangle = json!([{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 310, "y": 700}]);
        let (is_error, text) = tool(&mut s, "draw_path", json!({"glyph": "A", "paths": [{"nodes": triangle}, {"nodes": triangle, "closed": true}]}));
        assert!(!is_error, "{text}");
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["paths"].as_array().unwrap().len(), 2);
        // A bad second path undoes the first.
        let before = tool(&mut s, "inspect_document", json!({})).1;
        let (is_error, _) = tool(&mut s, "draw_path", json!({"glyph": "A", "paths": [{"nodes": triangle}, {"nodes": [{"x": "no", "y": 0}]}]}));
        assert!(is_error);
        assert_eq!(tool(&mut s, "inspect_document", json!({})).1, before);
        let (is_error, text) = tool(&mut s, "set_metrics", json!({"unitsPerEm": 1000, "metrics": {"x-height": 500, "ascender": {"position": 750}}}));
        assert!(!is_error, "{text}");
        let (is_error, text) = tool(&mut s, "set_metrics", json!({}));
        assert!(is_error && text.contains("unitsPerEm"), "{text}");
        let (is_error, text) = tool(&mut s, "draw_path", json!({"glyph": "A", "nodes": triangle, "bogus": 1}));
        assert!(is_error && text.contains("unknown argument"), "{text}");
        // A write outside the write root is refused; inside it the font is written.
        let (is_error, text) = tool(&mut s, "export_font", json!({"destination": at(&dir, "outside/x.ttf"), "timestamp": 0}));
        assert!(is_error && text.contains("outside the write root"), "{text}");
        assert!(!dir.join("outside/x.ttf").exists());
        let (is_error, text) = tool(&mut s, "export_font", json!({"destination": at(&dir, "out/x.ttf"), "timestamp": 0}));
        assert!(!is_error, "{text}");
        let bytes = std::fs::read(dir.join("out/x.ttf")).unwrap();
        assert_eq!(bytes.get(..4), Some(&[0, 1, 0, 0][..]));
        let (is_error, text) = tool(&mut s, "open_font", json!({"path": at(&dir, "outside/none.glyphcraft")}));
        assert!(is_error && text.contains("outside the read root"), "{text}");
        let (is_error, text) = tool(&mut s, "open_font", json!({}));
        assert!(is_error && text.contains("`path`"), "{text}");
    }

    fn confined(h: Headless, roots: &Option<Arc<AutomationRoots>>) -> Server {
        Server::new(Box::new(h)).with_roots(roots.clone())
    }

    fn at(dir: &std::path::Path, name: &str) -> String {
        dir.join(name).to_str().unwrap().to_string()
    }

    #[test]
    fn reads_stay_in_the_read_root_and_writes_in_the_write_root() {
        let (dir, roots) = roots("roots");
        let mut setup = Headless::with_document();
        setup.execute("file.saveAs", &json!({"path": at(&dir, "outside/A.glyphcraft")})).unwrap();
        setup.execute("file.saveAs", &json!({"path": at(&dir, "in/A.glyphcraft")})).unwrap();
        let mut s = confined(Headless::with_document(), &roots);
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}));
        assert!(r["result"]["instructions"].as_str().unwrap_or("").contains("files are confined: read root"), "{r}");
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "file.saveAs", "params": {"path": at(&dir, "outside/x.glyphcraft")}}));
        assert!(is_error && text.contains("automation path rejected: outside the write root"), "{text}");
        assert!(!dir.join("outside/x.glyphcraft").exists());
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "file.saveAs", "params": {"path": at(&dir, "out/x.glyphcraft")}}));
        assert!(!is_error && dir.join("out/x.glyphcraft").exists(), "{text}");
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "file.save", "params": {"force": true}}));
        assert!(!is_error, "the document's own file is inside the write root: {text}");
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "file.open", "params": {"path": at(&dir, "outside/A.glyphcraft")}}));
        assert!(is_error && text.contains("outside the read root"), "{text}");
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "file.open", "params": {"path": at(&dir, "in/A.glyphcraft")}}));
        assert!(!is_error, "{text}");
        // Its own file lies in the read root, where nothing may be written.
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "file.save", "params": {"force": true}}));
        assert!(is_error && text.contains("outside the write root"), "{text}");
        // Macros run steps the server cannot see in advance; they are not even listed.
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "script.run", "params": {"macro": "missing"}}));
        assert!(is_error && text.contains("automation roots"), "{text}");
        assert!(!listed(&mut s).iter().any(|i| i == "script.run" || i == "app.recoverDocuments"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_read_root_alone_grants_no_writes() {
        let (dir, _) = roots("read-alone");
        let roots = AutomationRoots::new(Some(&dir.join("in")), None).unwrap();
        let mut s = confined(Headless::with_document(), &roots);
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "file.saveAs", "params": {"path": at(&dir, "in/x.glyphcraft")}}));
        assert!(is_error && text.contains("write authority is absent"), "{text}");
        // Without a path, an export still returns the bytes.
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "file.exportStatic", "params": {"timestamp": 0}}));
        assert!(!is_error && text.contains("dataBase64"), "{}", text.get(..300).unwrap_or(&text));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn without_roots_nothing_is_confined() {
        let (dir, _) = roots("unconfined");
        let mut s = server();
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "file.saveAs", "params": {"path": at(&dir, "outside/x.glyphcraft")}}));
        assert!(!is_error, "{text}");
        let (_, text) = tool(&mut s, "run_command", json!({"command": "script.run", "params": {"macro": "missing"}}));
        assert!(!text.contains("automation roots"), "macros are admitted: {text}");
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}));
        let instructions = r["result"]["instructions"].as_str().unwrap_or("");
        assert!(!instructions.contains("This server is restricted") && !instructions.contains("confined"), "{instructions}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Inputs that once slipped past the checks: each is refused and writes nothing.
    #[test]
    fn undeclared_and_implicit_writes_are_refused() {
        let (dir, roots) = roots("writes");
        let out = |name: &str| at(&dir, &format!("outside/{name}"));
        std::fs::write(dir.join("in/f.ttf"), b"not a font").unwrap();

        // A table file after the tag, alone or as a batch step.
        let mut s = confined(Headless::with_document(), &roots);
        let extract = json!({"font": at(&dir, "in/f.ttf"), "tables": [format!("head={}", out("head.bin"))]});
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "tables.extract", "params": extract.clone()}));
        assert!(is_error && text.contains("outside the write root"), "{text}");
        let batch = json!({"steps": [{"command": "glyph.newGlyph", "params": {"name": "b.alt"}}, {"command": "tables.extract", "params": extract}]});
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "command.batch", "params": batch}));
        assert!(is_error && text.contains("outside the write root"), "{text}");
        // A WOFF block extracted outside the roots.
        let params = json!({"font": at(&dir, "in/f.woff"), "extractMetadata": out("meta.xml")});
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "woff.decompress", "params": params}));
        assert!(is_error && text.contains("outside the write root"), "{text}");
        assert!(!dir.join("outside/head.bin").exists() && !dir.join("outside/meta.xml").exists());

        // A query that writes in place, under --read-only.
        let mut s = Server::with_policy(Box::new(Headless::with_document()), Policy::unrestricted().read_only(true)).with_roots(roots.clone());
        let params = json!({"font": at(&dir, "in/f.ttf"), "tables": ["DSIG"], "inPlace": true});
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "tables.delete", "params": params}));
        assert!(is_error && text.contains("read-only"), "{text}");
        assert_eq!(std::fs::read(dir.join("in/f.ttf")).unwrap(), b"not a font");
        assert!(!listed(&mut s).iter().any(|i| i == "tables.delete" || i == "font.dumpTables"));

        // A project whose stored file and destination lie outside the roots; a copy in the read root.
        let mut h = Headless::with_document();
        let stored = dir.join("outside/p.glyphcraftproject");
        h.execute("file.newProject", &json!({})).unwrap();
        h.execute("project.setExportDestination", &json!({"folder": out("fonts")})).unwrap();
        h.execute("project.save", &json!({"path": at(&dir, "in/q.glyphcraftproject")})).unwrap();
        h.execute("project.save", &json!({"path": stored})).unwrap();
        std::fs::remove_file(&stored).unwrap();
        let mut s = confined(h, &roots);
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "project.save", "params": {}}));
        assert!(is_error && text.contains("writes the project's file") && text.contains("outside the write root"), "{text}");
        assert!(!stored.exists());
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "project.export", "params": {}}));
        assert!(is_error && text.contains("export destination"), "{text}");
        // A project opened earlier in the same batch is checked when the export step runs.
        let batch = json!({"steps": [
            {"command": "project.open", "params": {"path": at(&dir, "in/q.glyphcraftproject")}},
            {"command": "project.export", "params": {}}
        ]});
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "command.batch", "params": batch}));
        assert!(is_error && text.contains("export destination"), "{text}");
        assert!(!dir.join("outside/fonts").exists());
        // Macros saved into the Macros folder, which is not a root.
        let save = json!({"name": "m", "steps": [{"command": "glyph.newGlyph", "params": {"name": "x"}}]});
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "script.saveActionSet", "params": save}));
        assert!(is_error && text.contains("Macros folder"), "{text}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Files a source or a project refers to are checked before they are read.
    #[test]
    fn files_a_source_or_project_refers_to_lie_inside_the_read_root() {
        let (dir, roots) = roots("references");
        // A designspace inside the read root whose source lies outside it.
        let doc = r#"<?xml version="1.0"?><designspace format="5.0"><sources><source filename="../outside/A.ufo" name="A"/></sources></designspace>"#;
        std::fs::write(dir.join("in/ds.designspace"), doc).unwrap();
        let mut s = confined(Headless::with_document(), &roots);
        let (is_error, text) = tool(&mut s, "run_command", json!({"command": "file.open", "params": {"path": at(&dir, "in/ds.designspace")}}));
        assert!(is_error && text.contains("outside the read root") && text.contains("ds.designspace") && !text.contains("A.ufo"), "{text}");

        // A project inside the read root whose linked font lies outside it.
        let mut h = Headless::with_document();
        let font = dir.join("outside/f.glyphcraft");
        h.execute("file.saveAs", &json!({"path": font})).unwrap();
        h.execute("file.newProject", &json!({})).unwrap();
        h.execute("project.linkFont", &json!({"font": font})).unwrap();
        h.execute("project.save", &json!({"path": at(&dir, "in/p.glyphcraftproject")})).unwrap();
        let mut s = confined(h, &roots);
        let (is_error, text) =
            tool(&mut s, "run_command", json!({"command": "project.open", "params": {"path": at(&dir, "in/p.glyphcraftproject")}}));
        assert!(is_error && text.contains("linked font") && text.contains("outside the read root"), "{text}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn set_level_filters_log_notifications() {
        let mut s = server();
        tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": "a1"}}));
        assert!(s.take_notifications().is_empty(), "no notifications before logging/setLevel");
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 1, "method": "logging/setLevel", "params": {"level": "warning"}}));
        assert_eq!(r["result"], json!({}));
        tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": "a2"}}));
        assert!(s.take_notifications().is_empty(), "a success is info, below warning");
        tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": "a2"}}));
        let notes: Vec<Value> = s.take_notifications().iter().map(|n| serde_json::from_str(n).unwrap()).collect();
        assert_eq!(notes.len(), 1);
        assert_eq!((notes[0]["method"].as_str(), notes[0]["params"]["level"].as_str()), (Some("notifications/message"), Some("warning")));
        ask(&mut s, json!({"jsonrpc": "2.0", "id": 2, "method": "logging/setLevel", "params": {"level": "debug"}}));
        tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": "a3"}}));
        assert_eq!(s.take_notifications().len(), 1);
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 3, "method": "logging/setLevel", "params": {"level": "loud"}}));
        assert_eq!(r["error"]["code"].as_i64(), Some(INVALID_PARAMS));
        // serve writes a request's notifications before its reply.
        let call = json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call",
            "params": {"name": "run_command", "arguments": {"command": "glyph.newGlyph", "params": {"name": "a4"}}}});
        let lines = served(&mut s, format!("{call}\n").into_bytes());
        assert_eq!((lines.len(), lines[0]["method"].as_str(), lines[1]["id"].as_i64()), (2, Some("notifications/message"), Some(9)));
    }

    #[test]
    fn every_prompt_names_commands_that_exist() {
        let mut s = server();
        let ids = listed(&mut s);
        for prompt in prompts::PROMPTS {
            for command in prompt.commands {
                assert!(ids.iter().any(|i| i == command), "prompt {} names {command}, which does not exist", prompt.name);
            }
        }
        let list = ask(&mut s, json!({"jsonrpc": "2.0", "id": 1, "method": "prompts/list"}));
        assert_eq!(list["result"]["prompts"].as_array().unwrap().len(), 5);
        let r = ask(
            &mut s,
            json!({"jsonrpc": "2.0", "id": 2, "method": "prompts/get", "params": {"name": "start_family", "arguments": {"family_name": "Fieldstone"}}}),
        );
        assert!(r["result"]["messages"][0]["content"]["text"].as_str().unwrap().contains("Fieldstone"));
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 3, "method": "prompts/get", "params": {"name": "nope"}}));
        assert_eq!(r["error"]["code"].as_i64(), Some(INVALID_PARAMS));
    }

    #[test]
    fn resources_read_a_glyph() {
        let mut s = server();
        tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": "agent"}}));
        tool(
            &mut s,
            "run_command",
            json!({"command": "path.addPath", "params": {"glyph": "agent", "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 50, "y": 80}]}}),
        );
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 1, "method": "resources/read", "params": {"uri": "glyphcraft://glyph/agent"}}));
        let content = &r["result"]["contents"][0];
        assert_eq!(content["uri"], "glyphcraft://glyph/agent");
        let body: Value = serde_json::from_str(content["text"].as_str().unwrap()).unwrap();
        assert_eq!(body["glyph"]["name"], "agent");
        assert_eq!(body["layers"][0]["shapes"].as_array().map(Vec::len), Some(1));

        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 2, "method": "resources/read", "params": {"uri": "glyphcraft://glyph/missing"}}));
        assert_eq!(r["error"]["code"].as_i64(), Some(RESOURCE_NOT_FOUND));
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 3, "method": "resources/read", "params": {"uri": "glyphcraft://command/glyph.newGlyph"}}));
        assert!(r["result"]["contents"][0]["text"].as_str().unwrap().contains("glyph.newGlyph"));
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 4, "method": "resources/read", "params": {"uri": "glyphcraft://document"}}));
        assert!(r["result"]["contents"][0]["text"].as_str().unwrap().contains("documents"));
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 5, "method": "resources/templates/list"}));
        assert_eq!(r["result"]["resourceTemplates"].as_array().map(Vec::len), Some(5));

        // A refused query refuses the resource too.
        let mut s = restricted(Policy::unrestricted().deny("glyph.*").unwrap());
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 6, "method": "resources/read", "params": {"uri": "glyphcraft://glyph/A"}}));
        assert_eq!(r["error"]["code"].as_i64(), Some(RESOURCE_NOT_FOUND));
    }

    #[test]
    fn font_resources_read_and_announce_only_their_own_changes() {
        let mut s = server();
        let read = |s: &mut Server, uri: &str| -> Value {
            let r = ask(s, json!({"jsonrpc": "2.0", "id": 1, "method": "resources/read", "params": {"uri": uri}}));
            serde_json::from_str(r["result"]["contents"][0]["text"].as_str().unwrap()).unwrap()
        };
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 1, "method": "resources/list"}));
        let uris: Vec<&str> = r["result"]["resources"].as_array().unwrap().iter().map(|x| x["uri"].as_str().unwrap()).collect();
        for uri in [
            "glyphcraft://document",
            "glyphcraft://font/info",
            "glyphcraft://masters",
            "glyphcraft://instances",
            "glyphcraft://glyphs",
            "glyphcraft://features",
        ] {
            assert!(uris.contains(&uri), "{uri} in {uris:?}");
        }
        assert!(read(&mut s, "glyphcraft://font/info")["unitsPerEm"].is_number());
        let masters = read(&mut s, "glyphcraft://masters");
        let master = masters["masters"][0].clone();
        assert!(read(&mut s, "glyphcraft://instances")["instances"].is_array());
        assert!(read(&mut s, "glyphcraft://glyphs")["glyphs"].as_array().unwrap().iter().any(|g| g["name"] == "A"));
        assert!(read(&mut s, "glyphcraft://features")["entries"].is_array());

        // Kerning by master name or id; an unknown master is not found.
        tool(&mut s, "run_command", json!({"command": "kerning.setPair", "params": {"left": "A", "right": "V", "value": -40}}));
        let by_id = format!("glyphcraft://kerning/{}", master["id"].as_str().unwrap());
        let kerning = read(&mut s, by_id.as_str());
        assert_eq!(kerning["pairs"][0]["value"], -40.0);
        assert_eq!(kerning["truncated"], false);
        let name = master["name"].as_str().unwrap().replace(' ', "%20");
        assert_eq!(read(&mut s, format!("glyphcraft://kerning/{name}").as_str())["pairs"], kerning["pairs"]);
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 2, "method": "resources/read", "params": {"uri": "glyphcraft://kerning/nope"}}));
        assert_eq!(r["error"]["code"].as_i64(), Some(RESOURCE_NOT_FOUND));

        // Completion of the master offers master names.
        let r = ask(
            &mut s,
            json!({"jsonrpc": "2.0", "id": 3, "method": "completion/complete", "params": {
                "ref": {"type": "ref/resource", "uri": "glyphcraft://kerning/{master}"}, "argument": {"name": "master", "value": ""}}}),
        );
        assert_eq!(r["result"]["completion"]["values"][0], master["name"]);

        // A subscription to the font info hears of a Font Info change; one to the masters does not.
        for (id, uri) in [(4, "glyphcraft://font/info"), (5, "glyphcraft://masters"), (6, by_id.as_str())] {
            let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": id, "method": "resources/subscribe", "params": {"uri": uri}}));
            assert_eq!(r["result"], json!({}), "{uri}: {r}");
        }
        let r = ask(&mut s, json!({"jsonrpc": "2.0", "id": 7, "method": "resources/subscribe", "params": {"uri": "glyphcraft://parameter/Axes"}}));
        assert_eq!(r["error"]["code"].as_i64(), Some(INVALID_PARAMS));
        s.take_notifications();
        let (failed, text) = tool(&mut s, "run_command", json!({"command": "font.info.set", "params": {"values": {"familyName": "Subscribed"}}}));
        assert!(!failed, "{text}");
        let updated: Vec<String> = s
            .take_notifications()
            .iter()
            .map(|n| serde_json::from_str::<Value>(n).unwrap())
            .filter(|n| n["method"] == "notifications/resources/updated")
            .map(|n| n["params"]["uri"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(updated, ["glyphcraft://font/info"]);
    }

    #[test]
    fn completion_offers_glyph_names() {
        let mut s = server();
        for name in ["agent", "agent.alt", "other"] {
            tool(&mut s, "run_command", json!({"command": "glyph.newGlyph", "params": {"name": name}}));
        }
        let complete = |s: &mut Server, reference: Value, name: &str, value: &str| {
            ask(
                s,
                json!({"jsonrpc": "2.0", "id": 1, "method": "completion/complete", "params": {"ref": reference, "argument": {"name": name, "value": value}}}),
            )
        };
        let r = complete(&mut s, json!({"type": "ref/resource", "uri": "glyphcraft://glyph/{name}"}), "name", "AG");
        assert_eq!(r["result"]["completion"]["values"], json!(["agent", "agent.alt"]));
        assert_eq!(r["result"]["completion"]["hasMore"], false);
        let r = complete(&mut s, json!({"type": "ref/prompt", "name": "build_accented_glyphs"}), "glyphs", "aacute agent.");
        assert_eq!(r["result"]["completion"]["values"], json!(["aacute agent.alt"]));
        let r = complete(&mut s, json!({"type": "ref/resource", "uri": "glyphcraft://command/{id}"}), "id", "glyph.newG");
        assert_eq!(r["result"]["completion"]["values"], json!(["glyph.newGlyph"]));
        let r = complete(&mut s, json!({"type": "ref/prompt", "name": "kern_pair_list"}), "pairs", "A");
        assert_eq!(r["result"]["completion"]["total"], 0);
        let r = complete(&mut s, json!({"type": "ref/resource", "uri": "glyphcraft://nope/{x}"}), "x", "");
        assert_eq!(r["error"]["code"].as_i64(), Some(INVALID_PARAMS));
    }
}
