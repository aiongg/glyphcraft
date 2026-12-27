//! The session's event log (`docs/control-protocol.md` § Events): a failed command.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

#[test]
fn a_failed_command_is_recorded_with_the_revision_it_left() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "dup"}));
    let revision = s.doc().unwrap().revision;
    assert!(s.execute("glyph.newGlyph", &json!({"name": "dup"})).is_err());
    assert!(s.execute("no.such.command", &json!({})).is_err());

    let events = s.events(1).events;
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0]["command"], "glyph.newGlyph");
    assert_eq!(events[0]["ok"], false);
    assert_eq!(events[0]["revision"], json!(revision), "a failed command leaves the revision as it was");
    assert_eq!((events[1]["command"].as_str(), events[1]["ok"].as_bool()), (Some("no.such.command"), Some(false)));
}
