//! The session's event log (`docs/control-protocol.md` § Events): commands, documents opened, saved and closed,
//! the active document, hosts' errors, the `since` window and the ring's limit.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use glyphcraft_engine::events::{EVENT_RING, ListQuery, MAX_EVENT_TEXT, list_query, since_param};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-events-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Each event as `kind` plus its command or document action, for comparing order.
fn summary(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|e| match e["kind"].as_str().unwrap() {
            "command" => format!("command {} {}", e["command"].as_str().unwrap(), e["ok"]),
            "document" => format!("document {} {}", e["action"].as_str().unwrap(), e["title"].as_str().unwrap_or("-")),
            "interaction" => format!("interaction {}", e["action"].as_str().unwrap()),
            "settings" => format!("settings {}", e["keys"]),
            other => format!("{other} {}", e["message"].as_str().unwrap_or_default()),
        })
        .collect()
}

#[test]
fn a_failed_command_is_recorded_with_its_error_and_the_revision_it_left() {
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
    assert!(events[0]["error"].as_str().unwrap().contains("already exists"), "{}", events[0]);
    assert_eq!((events[1]["command"].as_str(), events[1]["ok"].as_bool()), (Some("no.such.command"), Some(false)));
    assert!(events[1]["error"].as_str().unwrap().contains("unknown command"));
}

/// The `changes` of the newest event.
fn last_changes(s: &mut Session) -> Value {
    let events = s.events(0).events;
    events.last().unwrap()["changes"].clone()
}
