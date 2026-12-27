//! Edit View's on/off switches in the session (P12.surfaces.15): the commands that flip them, the queries that follow
//! them, their events, and what they leave alone (the document, undo, a failed batch, a running drag).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::view_state::{SWITCH_COMMANDS, ViewSwitches};
use glyphcraft_engine::{Session, find_command};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn options(s: &mut Session) -> Value {
    s.query("view.getDisplayOptions", &json!({})).unwrap()
}

fn checked(s: &mut Session, command: &str) -> Value {
    let bar = s.query("menus.bar", &json!({})).unwrap();
    let rows = bar["menus"].as_array().unwrap().iter().flat_map(|m| m["rows"].as_array().unwrap().clone());
    rows.into_iter().find(|r| r["command"] == command).unwrap_or_else(|| panic!("{command} has a row"))["checked"].clone()
}

/// Two crossing rectangles on `A`, with a cubic curve beside them: extra nodes, node marks and curve aids to show.
fn drawn() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 100, "y": 0, "width": 200, "height": 300}));
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 200, "y": 100, "width": 300, "height": 50}));
    let curve = json!([
        {"x": 0, "y": 400}, {"x": 40, "y": 400, "type": "offcurve"}, {"x": 90, "y": 450, "type": "offcurve"}, {"x": 90, "y": 500, "type": "curve"},
    ]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": curve}));
    s
}

#[test]
fn a_failed_batch_puts_the_switches_back() {
    let mut s = drawn();
    let steps = json!([
        {"command": "view.showNodes", "params": {"on": false}},
        {"command": "view.showMetricsBeam", "params": {"y": 120}},
        {"command": "path.addRectangle", "params": {"glyph": "nowhere", "x": 0, "y": 0, "width": 1, "height": 1}},
    ]);
    assert!(s.execute("command.batch", &json!({"steps": steps})).is_err());
    let now = options(&mut s);
    assert_eq!((&now["nodes"], &now["metricsBeam"], &now["metricsBeamY"]), (&json!(true), &json!(false), &Value::Null));
}

/// A drag goes on while a switch is flipped, and a switch command cannot be its preview.
#[test]
fn switches_flip_during_an_interaction() {
    let mut s = drawn();
    s.begin("Move").unwrap();
    s.preview("path.addRectangle", &json!({"glyph": "A", "x": 0, "y": 0, "width": 10, "height": 10})).unwrap();
    run(&mut s, "view.showNodes", json!({}));
    assert!(s.execute("path.addRectangle", &json!({"glyph": "A", "x": 0, "y": 0, "width": 10, "height": 10})).is_err());
    assert!(s.preview("view.showNodes", &json!({})).is_err());
    assert_eq!(s.interaction(), Some("Move"));
    assert!(s.commit().unwrap());
    assert!(!s.view_switches().nodes);
}
