//! `shortcuts.resolve`: the command a key combination runs, by the user's and the built-in shortcuts and where it is
//! pressed.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn resolve(s: &mut Session, params: Value) -> Value {
    s.query("shortcuts.resolve", &params).unwrap_or_else(|e| panic!("shortcuts.resolve {params}: {e}"))
}
