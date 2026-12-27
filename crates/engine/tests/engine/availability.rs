//! `commands.availability`: the menu bar's greyed-out rows as a query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

fn session() -> Session {
    let mut s = Session::new();
    s.add_document(Font::new("Avail"), None).unwrap();
    s
}

fn entry(s: &mut Session, params: Value, id: &str) -> Value {
    let out = s.query("commands.availability", &params).unwrap();
    out["commands"].as_array().unwrap().iter().find(|c| c["id"] == id).cloned().unwrap_or_else(|| panic!("{id} is listed"))
}
