//! `glyphcraft-cli run --session`: the control channel's requests as JSON lines on standard input,
//! answered on standard output, on the session the run opened. End of input ends it.

use std::cell::RefCell;
use std::io::{BufRead, Read};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::events::ListQuery;
use glyphcraft_engine::file_access::AutomationRoots;
use glyphcraft_engine::work::Token;
use glyphcraft_mcp::control::{Control, MAX_LINE};
use glyphcraft_mcp::{Backend, Headless, Policy, Server};
use serde_json::{Value, json};

use crate::io::{Failure, Outcome, out};

/// The run's session, shared with the code that saves and exports it once the requests end.
pub type Host = Rc<RefCell<Headless>>;

/// A [`Backend`] that runs on the shared session.
struct Shared(Host);

impl Backend for Shared {
    fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.0.borrow_mut().execute(command, params)
    }
    fn commands(&mut self, pattern: Option<&str>) -> Result<Value, String> {
        self.0.borrow_mut().commands(pattern)
    }
    fn inspect(&mut self) -> Result<Value, String> {
        self.0.borrow_mut().inspect()
    }
    fn describe(&self) -> String {
        self.0.borrow().describe()
    }
    fn query(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.0.borrow_mut().query(command, params)
    }
    fn events(&mut self, query: &ListQuery) -> Result<Value, String> {
        self.0.borrow_mut().events(query)
    }
    fn clear_events(&mut self) -> Result<Value, String> {
        self.0.borrow_mut().clear_events()
    }
    fn record_error(&mut self, message: &str) {
        self.0.borrow_mut().record_error(message);
    }
    fn has_edit(&self) -> bool {
        true
    }
    fn edit(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.0.borrow_mut().edit(method, params)
    }
    fn interaction(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.0.borrow_mut().interaction(method, params)
    }
}

/// Answers the requests on standard input, one reply line each, until end of input. `roots`
/// confine the files the requests read and write.
pub fn serve(host: &Host, roots: Option<Arc<AutomationRoots>>) -> Outcome {
    // An editing session like the app's: changed glyphs get Last Changed stamps.
    host.borrow_mut().0.set_clock(Some(glyphcraft_engine::clock::system_clock()));
    let server = Server::with_policy(Box::new(Shared(Rc::clone(host))), Policy::unrestricted()).with_roots(roots);
    let mut control = Control::new(server);
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    loop {
        let mut line = Vec::new();
        let read = (&mut input)
            .take(MAX_LINE.saturating_add(1))
            .read_until(b'\n', &mut line)
            .map_err(|e| Failure::Input(format!("cannot read standard input: {e}")))?;
        if read == 0 {
            // A preview or a drag nobody committed is not saved or exported; without one this answers an error.
            let _ = control.answer("interaction.cancel", &Value::Null, Token::new(), None);
            return Ok(());
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        if line.len() as u64 > MAX_LINE {
            out(&refusal(Value::Null, &format!("a request is one line of at most {MAX_LINE} bytes; ending the session")).to_string())?;
            return Err(Failure::Input(format!("a request on standard input is longer than {MAX_LINE} bytes")));
        }
        out(&answer(&mut control, &line).to_string())?;
    }
}

/// The reply to one request line: `{id, ok, result}` or `{id, ok: false, error}`. A request is
/// `{id, method, params}` as on the control channel, or `{id, command, params}`, which runs
/// `command` as `engine.execute` does.
fn answer(control: &mut Control, line: &[u8]) -> Value {
    let request = std::str::from_utf8(line).ok().and_then(|text| serde_json::from_str::<Value>(text).ok());
    let Some(request) = request.filter(Value::is_object) else {
        return refusal(Value::Null, "a request is one line holding a JSON object with a string `method` or `command`");
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let (method, params) = if let Some(method) = request.get("method").and_then(Value::as_str) {
        (method.to_string(), params)
    } else if let Some(command) = request.get("command").and_then(Value::as_str) {
        ("engine.execute".to_string(), json!({"command": command, "params": params}))
    } else {
        return refusal(id, "a request needs a string `method` or `command`");
    };
    let mut reply = control.answer(&method, &params, Token::new(), None);
    if let Some(fields) = reply.as_object_mut() {
        fields.insert("id".into(), id);
    }
    reply
}

fn refusal(id: Value, why: &str) -> Value {
    json!({"id": id, "ok": false, "error": why})
}
