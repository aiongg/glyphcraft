//! Long calls of agents in the open window (`docs/control-protocol.md`, "Agents in the open window").
//!
//! The suite's control server gives each request one reply, within a minute. A command that runs longer, says how far
//! it is and can be cancelled is a call of three methods instead, which this thread answers by itself, also while the
//! window's thread runs the command:
//! - `call.start {method, params}` → `{call}` starts it,
//! - `call.wait {call}` → `{done: false, progress}`, or `{done: true, reply}` once, never waiting,
//! - `call.cancel {call}` → `{cancelled}`.
//!
//! Every other request goes on to the window as it came.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use craft::automation::control::{ControlRequest, Dispatch, REPLY_DEADLINE};
use glyphcraft_kit::engine::work::Token;
use serde_json::{Value, json};

use super::{Incoming, reply};

/// The methods answered beside the window's thread.
pub const CALLS: &[&str] = &["call.cancel", "call.start", "call.wait"];

/// Most calls kept at once.
const MOST_CALLS: usize = 64;
/// A call nobody asked about for this long is forgotten.
const FORGOTTEN: Duration = Duration::from_secs(300);

struct Call {
    token: Arc<Token>,
    dispatch: Dispatch,
    replies: Receiver<Value>,
    progress: Value,
    /// The reply, once it came.
    reply: Option<Value>,
    /// When it started, or last said how far it is.
    heard: Instant,
    asked: Instant,
}

impl Call {
    /// Takes in what the window sent.
    fn look(&mut self, now: Instant) {
        while self.reply.is_none() {
            match self.replies.try_recv() {
                Ok(line) if line.get("ok").is_none() => {
                    self.progress = line.get("progress").cloned().unwrap_or(Value::Null);
                    self.heard = now;
                }
                Ok(answer) => self.reply = Some(answer),
                Err(TryRecvError::Disconnected) => self.reply = Some(reply(Err("the window dropped the request".into()))),
                Err(TryRecvError::Empty) => {
                    // As on the `--control` channel: a minute without a word ends the wait.
                    if now.saturating_duration_since(self.heard) >= REPLY_DEADLINE {
                        self.reply = Some(reply(Err(self.dispatch.give_up())));
                    }
                    return;
                }
            }
        }
    }
}

/// The calls under way. A number is never used twice.
#[derive(Default)]
struct Calls {
    last: u64,
    calls: BTreeMap<u64, Call>,
}

impl Calls {
    /// Answers `call.*`; `send` hands a request to the window and is false once it is gone.
    fn answer(&mut self, method: &str, params: &Value, now: Instant, send: impl FnOnce(Incoming) -> bool) -> Result<Value, String> {
        if method == "call.start" {
            return self.start(params, now, send);
        }
        let number =
            params.get("call").and_then(Value::as_u64).ok_or_else(|| format!("{method}: `call` (the number call.start gave) is required"))?;
        let call =
            self.calls.get_mut(&number).ok_or_else(|| format!("{method}: there is no call {number}: its reply was given, or nobody asked for it"))?;
        call.asked = now;
        if method == "call.cancel" {
            return Ok(json!({"cancelled": call.token.cancel()}));
        }
        call.look(now);
        match call.reply.take() {
            Some(answer) => {
                self.calls.remove(&number);
                Ok(json!({"done": true, "reply": answer}))
            }
            None => Ok(json!({"done": false, "progress": call.progress})),
        }
    }

    fn start(&mut self, params: &Value, now: Instant, send: impl FnOnce(Incoming) -> bool) -> Result<Value, String> {
        let method = params.get("method").and_then(Value::as_str).ok_or("call.start: `method` (the method to call) is required")?;
        if CALLS.contains(&method) || method == "control.cancel" {
            return Err(format!("call.start: `{method}` answers at once: send it by itself"));
        }
        self.calls.retain(|_, call| now.saturating_duration_since(call.asked) < FORGOTTEN);
        if self.calls.len() >= MOST_CALLS {
            for call in self.calls.values_mut() {
                call.look(now);
            }
            // The oldest that is over makes room.
            let over = self.calls.iter().find(|(_, call)| call.reply.is_some()).map(|(number, _)| *number);
            let over = over.ok_or_else(|| format!("call.start: {MOST_CALLS} calls are running: wait for one of them"))?;
            self.calls.remove(&over);
        }
        let (request, replies) = ControlRequest::new(method, params.get("params").cloned().unwrap_or(Value::Null));
        let request = request.with_deadline();
        let (token, dispatch) = (Token::new(), request.dispatch.clone());
        if !send(Incoming::call(request, Arc::clone(&token))) {
            return Err(CLOSED.into());
        }
        self.last = self.last.saturating_add(1);
        let call = Call { token, dispatch, replies, progress: Value::Null, reply: None, heard: now, asked: now };
        self.calls.insert(self.last, call);
        Ok(json!({"call": self.last}))
    }
}

/// The answer to a request that comes after the person let agents in no more.
const CLOSED: &str = "agents may not use this window any more";

/// Takes the requests of the suite's server to the window until `stop` is set, the window is gone or the server is.
pub(super) fn forward(requests: &Receiver<ControlRequest>, to_ui: &Sender<Incoming>, ctx: &egui::Context, stop: &AtomicBool) {
    let mut calls = Calls::default();
    while let Ok(request) = requests.recv() {
        if stop.load(Ordering::Acquire) {
            let _ = request.reply.send(reply(Err(CLOSED.into())));
            return;
        }
        let send = |incoming| {
            let sent = to_ui.send(incoming).is_ok();
            // The server woke the window before this thread had the request.
            ctx.request_repaint();
            sent
        };
        if !CALLS.contains(&request.method.as_str()) {
            if !send(Incoming::plain(request)) {
                return;
            }
            continue;
        }
        // The window looks at whether agents are still let in, also when it is at rest.
        ctx.request_repaint();
        // Claimed before it is answered, or the server could withdraw a call that starts.
        if request.dispatch.start() {
            let _ = request.reply.send(reply(calls.answer(&request.method, &request.params, Instant::now(), send)));
        }
    }
}
