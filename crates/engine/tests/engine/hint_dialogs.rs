//! H11.small.2: the hinting dialogs' logic as queries: TT zone rows and their controls, Review Hints stepping, the
//! default preview instance and the TrueType debugger's rules.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn zones_list_shows_the_rows_of_two_masters_and_the_controls_map_to_commands() {
    let mut s = Session::with_document();
    let out = run(&mut s, "font.master.duplicate", json!({"masters": ["m01"]}));
    let second = out["masters"][0]["id"].as_str().unwrap().to_string();
    run(&mut s, "hint.tt.addZone", json!({"master": "m01", "name": "smallcap", "position": 560, "size": 12}));
    let main = run(&mut s, "hint.tt.zonesList", json!({"master": "m01"}));
    let other = run(&mut s, "hint.tt.zonesList", json!({"master": second}));
    assert_eq!(main["main"], json!(true));
    assert_eq!(other["main"], json!(false));
    for list in [&main, &other] {
        assert!(list["entries"].as_array().unwrap().iter().any(|e| e["name"] == json!("smallcap") && e["position"] == json!(560.0)), "{list}");
        assert_eq!(list["columns"].as_array().unwrap().len(), 2, "one Delta column per master");
    }
    let row = main["entries"].as_array().unwrap().iter().position(|e| e["name"] == json!("smallcap")).unwrap();

    let add = run(&mut s, "hint.tt.zoneEdit", json!({"master": "m01", "control": "add"}));
    assert_eq!(add["command"], json!("hint.tt.addZone"));
    assert_eq!(add["params"]["size"], json!(16.0));
    let delta = run(&mut s, "hint.tt.zoneEdit", json!({"master": "m01", "control": "delta", "entry": row, "column": 1, "ppm": 12}));
    assert_eq!(delta["command"], json!("hint.tt.setZone"));
    assert_eq!(delta["params"]["deltas"], json!({ second.clone(): {"12": "up"} }), "an empty cell's next value is up");
    let off_main = run(&mut s, "hint.tt.zoneEdit", json!({"master": second, "control": "delta", "entry": row, "column": 1, "ppm": 12}));
    assert_eq!(off_main["command"], Value::Null, "deltas are set on the main master only");
    let same = run(&mut s, "hint.tt.zoneEdit", json!({"master": "m01", "control": "name", "entry": row, "value": " smallcap "}));
    assert_eq!(same["command"], Value::Null);
}

#[test]
fn review_state_steps_through_one_direction_without_wrapping() {
    let mut s = Session::with_document();
    run(&mut s, "hint.ps.addHorizontalHint", json!({"glyph": "A", "origin": 100, "size": 50}));
    run(&mut s, "hint.ps.addVerticalHint", json!({"glyph": "A", "origin": 20, "size": 40}));
    run(&mut s, "hint.ps.addHorizontalHint", json!({"glyph": "A", "origin": 300, "size": 60}));
    let first = run(&mut s, "hint.ps.reviewState", json!({"glyph": "A"}));
    assert_eq!(first["direction"], json!("horizontal"));
    assert_eq!(first["count"], json!(2));
    assert_eq!(first["total"], json!(3));
    assert_eq!(first["current"], json!(0));
    assert_eq!(first["next"], json!(2), "the next horizontal hint skips the vertical one");
    assert_eq!(first["previous"], Value::Null);
    let last = run(&mut s, "hint.ps.reviewState", json!({"glyph": "A", "hint": 2}));
    assert_eq!(last["at"], json!(2));
    assert_eq!(last["origin"], json!(300.0));
    assert_eq!(last["size"], json!(60.0));
    assert_eq!(last["next"], Value::Null, "no hint after the last");
    assert!(s.execute("hint.ps.reviewState", &json!({"glyph": "A", "hint": 1, "direction": "horizontal"})).is_err());
}

#[test]
fn default_preview_instance_is_the_first_exported_static_instance() {
    let mut s = Session::with_document();
    let r = run(&mut s, "font.defaultPreviewInstance", json!({"glyphs": ["a", "b", ".notdef"]}));
    assert_eq!(r["sample"], json!({"text": "ab", "leftOut": 1}));
}

#[test]
fn debug_plan_restarts_on_a_new_size_and_caps_breakpoints() {
    let mut s = Session::with_document();
    let r = run(&mut s, "hint.tt.debugPlan", json!({"state": {"glyph": "a", "ppem": 12, "step": 5, "running": true}, "ppem": 13, "action": "into"}));
    assert_eq!(r["run"]["action"], json!("start"));
    assert_eq!(r["run"]["step"], json!(0));
    let r = run(&mut s, "hint.tt.debugPlan", json!({"state": {"glyph": "a", "step": 5, "running": true}, "action": "over"}));
    assert_eq!(r["run"]["action"], json!("over"));
    assert_eq!(r["run"]["step"], json!(5));
    let r = run(&mut s, "hint.tt.debugPlan", json!({"state": {"glyph": "a", "breakpoints": [9, 3], "running": true}, "toggleBreakpoint": 5}));
    assert_eq!(r["state"]["breakpoints"], json!([3, 5, 9]));
    assert_eq!(r["run"], Value::Null, "a toggle alone runs nothing");
    let full: Vec<u64> = (0..10_000).collect();
    let r = run(&mut s, "hint.tt.debugPlan", json!({"state": {"glyph": "a", "breakpoints": full, "running": true}, "toggleBreakpoint": 20_000}));
    assert_eq!(r["state"]["breakpoints"].as_array().unwrap().len(), 10_000, "at most 10,000 breakpoints");
    assert!(s.execute("hint.tt.debugPlan", &json!({"ppem": 401})).is_err());
    let r = run(&mut s, "hint.tt.debugPlan", json!({"state": {"glyph": "a", "running": true}, "action": "stop"}));
    assert_eq!(r["clear"], json!(true));
}
