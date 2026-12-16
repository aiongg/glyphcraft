//! The Info box's kerning part as a query: `editView.kerningContext`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn query(s: &mut Session, id: &str, p: Value) -> Value {
    s.query(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A and V with groups A (right) and V (left); the group pair @A–@V is −50. W has no groups.
fn session(exception: bool) -> Session {
    let mut f = Font::new("Kern");
    // A new font may already have W; only its existence matters.
    f.add_glyph("W", vec![], 800.0).ok();
    for (glyph, right, left) in [("A", Some("A"), None), ("V", None, Some("V"))] {
        let mut g = f.glyph_mut(glyph).unwrap();
        g.kern_groups.right = right.map(str::to_string);
        g.kern_groups.left = left.map(str::to_string);
    }
    let table = &mut Arc::make_mut(&mut f.kerning).ltr;
    table.set("m01", "@MMK_L_A", "@MMK_R_V", -50.0);
    if exception {
        table.set("m01", "A", "V", -80.0);
    }
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    run(&mut s, "editView.setText", json!({"glyphs": ["A", "V", "W"]}));
    run(&mut s, "editView.setCursor", json!({"index": 1}));
    s
}

#[test]
fn a_group_pair_reports_the_group_value_and_the_edited_side() {
    let mut s = session(false);
    let out = query(&mut s, "editView.kerningContext", json!({"textMode": true}));
    assert_eq!((out["glyph"].as_str(), out["direction"].as_str(), out["index"].as_u64()), (Some("V"), Some("ltr"), Some(1)));
    let left = &out["edges"][0];
    assert_eq!((left["edge"].as_str(), left["neighbour"].as_str(), left["own"].as_str()), (Some("left"), Some("A"), Some("right")));
    let pair = &left["pair"];
    assert_eq!((pair["value"].as_f64(), pair["kind"].as_str(), pair["step"].as_str()), (Some(-50.0), Some("group"), Some("groupGroup")));
    assert_eq!((pair["locks"]["left"].as_str(), pair["locks"]["right"].as_str()), (Some("closed"), Some("closed")));
    assert_eq!(pair["editSides"], json!({"left": "@A", "right": "@V"}));
    // V–W: no pair applies, and W has no group.
    let right = &out["edges"][1]["pair"];
    assert_eq!((right["value"].is_null(), right["kind"].is_null(), right["locks"]["right"].as_str()), (true, true, Some("ungrouped")));
    // In text mode the glyph before the edited one comes with the command that sets its group.
    assert_eq!(out["preceding"]["left"], "A");
    assert_eq!(out["precedingGroupCommand"], "kerning.setRightGroup");
    let plain = query(&mut s, "editView.kerningContext", json!({}));
    assert!(plain["preceding"].is_null(), "the preceding glyph belongs to text mode");
}

#[test]
fn an_exception_wins_and_reports_its_open_locks() {
    let mut s = session(true);
    let out = query(&mut s, "editView.kerningContext", json!({}));
    let pair = &out["edges"][0]["pair"];
    assert_eq!((pair["value"].as_f64(), pair["kind"].as_str()), (Some(-80.0), Some("exception")));
    assert_eq!((pair["locks"]["left"].as_str(), pair["locks"]["right"].as_str()), (Some("open"), Some("open")));
    assert_eq!(pair["editSides"], json!({"left": "A", "right": "V"}));
}

#[test]
fn no_neighbour_means_no_pair_and_a_text_without_a_glyph_is_refused() {
    let mut s = session(false);
    run(&mut s, "editView.setCursor", json!({"index": 0}));
    let out = query(&mut s, "editView.kerningContext", json!({}));
    assert_eq!(out["glyph"], "A");
    assert!(out["edges"][0]["neighbour"].is_null() && out["edges"][0]["pair"].is_null());
    assert!(s.query("editView.kerningContext", &json!({"tab": "9"})).is_err());
}
