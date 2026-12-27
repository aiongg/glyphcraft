//! `console.parse` and `console.complete`: the Command Console's input line as queries.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

fn session() -> Session {
    let mut s = Session::new();
    s.add_document(Font::new("Console"), None).unwrap();
    s
}

fn parse(s: &mut Session, line: &str) -> Value {
    s.query("console.parse", &json!({ "line": line })).unwrap()
}

fn complete(s: &mut Session, params: Value) -> Value {
    s.query("console.complete", &params).unwrap()
}

fn texts(out: &Value, kind: &str) -> Vec<String> {
    out["items"].as_array().unwrap().iter().filter(|i| i["kind"] == kind).map(|i| i["text"].as_str().unwrap().to_string()).collect()
}
