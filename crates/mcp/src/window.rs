//! The open window of an app whose person lets agents in (Settings › AI Agents).
//!
//! It is reached as `--control` is, but signed in with the window's token, and a call is made of `call.start`,
//! `call.wait` and `call.cancel` (`docs/control-protocol.md`): the suite's server gives each request one reply within a
//! minute, and a command may take longer, says how far it is and can be cancelled.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use craft_automation::client::ControlClient;
use glyphcraft_engine::work;
use serde_json::{Value, json};

use crate::backend::{Backend, READS, matching};

/// The largest request the window's server reads, less what the client puts around it.
const MAX_REQUEST: usize = (1 << 20) - 4096;
/// How long the window may be silent about a call. It gives one up by itself after a minute.
const SILENCE: Duration = Duration::from_secs(120);
/// How long to wait before asking again: at first, and at most.
const PAUSE: (Duration, Duration) = (Duration::from_millis(2), Duration::from_millis(100));

pub struct Window {
    client: ControlClient,
    port: u16,
    token: String,
}

impl Window {
    /// Signs in to the window that takes agents on `port`. One that can't prove it holds the token is not used.
    pub fn connect(port: u16, token: &str) -> Result<Window, String> {
        Ok(Window { client: sign_in(port, token)?, port, token: token.to_string() })
    }

    /// Calls `method` of the window and waits for its reply, passing on its progress and a cancel.
    pub fn call(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        if work::cancelled() {
            return Err("cancelled".into());
        }
        let start = json!({"method": method, "params": params});
        if start.to_string().len() > MAX_REQUEST {
            return Err(format!("`{method}`: the request is larger than 1 MiB, the most the window reads at once; send it in parts"));
        }
        // The server closes a connection nobody used for a while. Nothing was asked on it yet, so another one will do.
        if !self.client.is_usable() {
            self.client = sign_in(self.port, &self.token)?;
        }
        let call = self.client.call("call.start", start)?.get("call").cloned().unwrap_or(Value::Null);
        let (mut heard, mut progress, mut cancelled, mut pause) = (Instant::now(), Value::Null, false, PAUSE.0);
        loop {
            if work::cancelled() && !std::mem::replace(&mut cancelled, true) {
                // Whether that worked shows in the reply.
                let _ = self.client.call("call.cancel", json!({"call": call}));
            }
            let mut state = self
                .client
                .call("call.wait", json!({"call": call}))
                .map_err(|e| format!("lost the window while it ran `{method}`, which may have been done: {e}"))?;
            if state.get("done").and_then(Value::as_bool) == Some(true) {
                let mut reply = state.get_mut("reply").map(Value::take).unwrap_or_default();
                if reply.get("ok").and_then(Value::as_bool) != Some(true) {
                    return Err(reply.get("error").and_then(Value::as_str).unwrap_or("the window reported an error without a message").to_string());
                }
                // It is done: a cancel came too late.
                if work::cancelled() && !READS.contains(&method) {
                    work::keep();
                }
                return Ok(reply.get_mut("result").map(Value::take).unwrap_or_default());
            }
            let now = state.get_mut("progress").map(Value::take).unwrap_or_default();
            if now != progress {
                let number = |key: &str| now.get(key).and_then(Value::as_u64).unwrap_or(0);
                work::relay(number("done"), number("total"), now.get("message").and_then(Value::as_str).unwrap_or(""));
                (heard, progress) = (Instant::now(), now);
            }
            if heard.elapsed() >= SILENCE {
                return Err(format!("the window said nothing about `{method}` for {} seconds; it may still run", SILENCE.as_secs()));
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(PAUSE.1);
        }
    }
}

fn sign_in(port: u16, token: &str) -> Result<ControlClient, String> {
    ControlClient::connect_challenged(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), token).map_err(|e| e.to_string())
}

impl Backend for Window {
    fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.call("engine.execute", &json!({"command": command, "params": params}))
    }
    fn commands(&mut self, pattern: Option<&str>) -> Result<Value, String> {
        self.call("engine.commands", &json!({})).map(|all| matching(all, pattern))
    }
    fn inspect(&mut self) -> Result<Value, String> {
        self.call("document.inspect", &json!({}))
    }
    fn describe(&self) -> String {
        "the open GlyphCraft window".into()
    }
    fn has_app(&self) -> bool {
        true
    }
    fn control(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.call(method, params)
    }
}
