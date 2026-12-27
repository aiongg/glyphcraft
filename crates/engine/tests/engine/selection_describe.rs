//! `selection.describe`: the Info box's glyph box, selection box and stroke values as one query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn describe(s: &mut Session, p: Value) -> Value {
    s.query("selection.describe", &p).unwrap_or_else(|e| panic!("selection.describe: {e}"))
}

/// `H` 600 wide, `O` 500 wide, both with a rectangle.
fn session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "H", "nodes": rect(50.0, 0.0, 550.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "O", "nodes": rect(30.0, 0.0, 470.0, 700.0)}));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["H"], "value": 600}));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["O"], "value": 500}));
    s
}
