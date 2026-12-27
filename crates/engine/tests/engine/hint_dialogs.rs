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
