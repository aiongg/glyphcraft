//! The session's event log (`docs/control-protocol.md` § Events): commands, documents opened, saved and closed,
//! hosts' errors, the `since` window and the ring's limit.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use glyphcraft_engine::events::{EVENT_RING, MAX_EVENT_TEXT, since_param};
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
            "document" => format!("document {} {}", e["action"].as_str().unwrap(), e["title"].as_str().unwrap()),
            other => format!("{other} {}", e["message"].as_str().unwrap_or_default()),
        })
        .collect()
}

#[test]
fn commands_and_documents_are_recorded_in_order_and_queries_are_left_out() {
    let dir = folder("order");
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Ev"}));
    run(&mut s, "commands.list", json!({}));
    run(&mut s, "glyph.newGlyph", json!({"name": "one"}));
    let path = dir.join("Ev.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path.to_string_lossy()}));
    run(&mut s, "file.save", json!({}));
    run(&mut s, "file.close", json!({}));

    let page = s.events(0);
    assert_eq!(
        summary(&page.events),
        [
            "command file.new true",
            "document opened Untitled",
            "command glyph.newGlyph true",
            "command file.saveAs true",
            "document saved Ev",
            "command file.save true",
            "document saved Ev",
            "command file.close true",
            "document closed Ev",
        ]
    );
    let seqs: Vec<u64> = page.events.iter().map(|e| e["seq"].as_u64().unwrap()).collect();
    assert_eq!(seqs, (1..=9).collect::<Vec<_>>(), "numbered from 1 without gaps");
    assert_eq!((page.last, page.dropped), (9, false));
    assert_eq!(page.events[4]["path"], json!(path.display().to_string()));
    assert_eq!(page.events[4]["document"], page.events[1]["document"], "the same document id throughout");
    assert!(page.events[7]["revision"].is_null(), "no active document after the close");
    let _ = std::fs::remove_dir_all(&dir);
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

#[test]
fn since_reads_only_newer_events_and_overflow_says_events_were_dropped() {
    let mut s = Session::with_document();
    for i in 0..(EVENT_RING + 5) {
        s.record_error(&format!("e{i}"));
    }
    let all = s.events(0);
    assert_eq!(all.events.len(), EVENT_RING);
    assert!(all.dropped, "the first five left the ring");
    assert_eq!(all.events[0]["seq"], 6);
    assert_eq!(all.events[0]["message"], "e5");
    let recent = s.events(EVENT_RING as u64);
    assert_eq!((recent.events.len(), recent.dropped), (5, false));
    let none = s.events(all.last);
    assert!(none.events.is_empty() && !none.dropped);

    assert_eq!(s.clear_events(), EVENT_RING);
    run(&mut s, "glyph.newGlyph", json!({"name": "after"}));
    let page = s.events(all.last);
    assert_eq!(page.events.len(), 1);
    assert_eq!(page.events[0]["seq"], json!(all.last + 1), "numbers keep counting after a clear");
}

#[test]
fn texts_are_cut_and_since_is_checked() {
    let mut s = Session::with_document();
    s.record_error(&"x".repeat(MAX_EVENT_TEXT * 2));
    assert_eq!(s.events(0).events[0]["message"].as_str().unwrap().len(), MAX_EVENT_TEXT);

    assert_eq!(since_param(&Value::Null).unwrap(), 0);
    assert_eq!(since_param(&json!({"since": 7})).unwrap(), 7);
    assert!(since_param(&json!({"since": -1})).is_err());
    assert!(since_param(&json!({"since": "3"})).is_err());
    assert!(since_param(&json!([1])).is_err());
}

#[test]
fn documents_opened_outside_commands_and_committed_interactions_are_seen() {
    let mut s = Session::new();
    s.add_document(glyphcraft_engine::model::Font::new("Direct"), None).unwrap();
    s.begin("Add").unwrap();
    s.preview("glyph.newGlyph", &json!({"name": "p1"})).unwrap();
    assert!(s.commit().unwrap());

    let events = s.events(0).events;
    assert_eq!(summary(&events), ["document opened Untitled", "command glyph.newGlyph true"]);
    assert_eq!(events[1]["revision"], json!(s.doc().unwrap().revision));

    // Steps a command runs are its own business: a batch is one event.
    let before = s.events(0).last;
    run(
        &mut s,
        "command.batch",
        json!({"steps": [{"command": "glyph.newGlyph", "params": {"name": "b1"}}, {"command": "glyph.newGlyph", "params": {"name": "b2"}}]}),
    );
    assert_eq!(summary(&s.events(before).events), ["command command.batch true"]);
}

/// `document.inspect` gives each document the id its events carry and what a UI needs to show it (H8.ctl.3).
#[test]
fn inspect_gives_document_ids_and_what_a_ui_needs() {
    let dir = folder("inspect");
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Ins"}));
    let opened = s.events(0).events.into_iter().find(|e| e["kind"] == "document" && e["action"] == "opened").unwrap();
    let r = s.inspect();
    let doc = &r["documents"][0];
    assert_eq!(doc["id"], opened["document"], "{r}");
    assert_eq!((doc["viewOnly"].as_bool(), doc["format"].as_str()), (Some(false), Some("glyphcraft")), "{r}");
    assert_eq!((doc["canUndo"].as_bool(), doc["canRedo"].as_bool()), (Some(false), Some(false)), "{r}");
    assert!(doc["face"].is_null() && r["interaction"].is_null(), "{r}");
    assert_eq!(r["projects"], json!([]));
    assert!(r["activeProject"].is_null());

    run(&mut s, "glyph.newGlyph", json!({"name": "one"}));
    assert_eq!(s.inspect()["documents"][0]["canUndo"], true);
    run(&mut s, "edit.undo", json!({}));
    let r = s.inspect();
    assert_eq!((r["documents"][0]["canUndo"].as_bool(), r["documents"][0]["canRedo"].as_bool()), (Some(false), Some(true)), "{r}");

    // A running interaction names its label and document.
    s.begin("Drag").unwrap();
    let r = s.inspect();
    assert_eq!(r["interaction"], json!({"label": "Drag", "document": opened["document"]}), "{r}");
    s.cancel().unwrap();
    assert!(s.inspect()["interaction"].is_null());

    // A project is listed as project.list lists it.
    run(&mut s, "file.newProject", json!({}));
    let r = s.inspect();
    let listed = run(&mut s, "project.list", json!({}));
    assert_eq!(r["projects"], listed["projects"]);
    assert_eq!(r["activeProject"], listed["active"]);

    // A compiled font opens view-only.
    let ttf = dir.join("Ins.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
    run(&mut s, "file.open", json!({"path": ttf}));
    let r = s.inspect();
    let compiled = r["documents"].as_array().unwrap().iter().find(|d| d["active"] == true).unwrap();
    assert_eq!((compiled["viewOnly"].as_bool(), compiled["format"].as_str()), (Some(true), Some("binary")), "{r}");
    assert_ne!(compiled["id"], opened["document"]);
    std::fs::remove_dir_all(&dir).unwrap();
}
