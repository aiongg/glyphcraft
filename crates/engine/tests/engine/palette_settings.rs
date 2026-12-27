//! The Info box, Transformations and Fit Curve settings in the session (P12.outlines.6).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::Value as Plist;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn options(s: &mut Session) -> Value {
    s.query("view.getDisplayOptions", &json!({})).unwrap()
}

fn settings(s: &mut Session) -> Value {
    s.query("transform.getSettings", &json!({})).unwrap()
}

#[test]
fn the_fit_curve_range_is_written_to_the_font_only_when_it_has_the_parameter() {
    let mut s = Session::with_document();
    assert_eq!(options(&mut s)["fitCurveRange"], json!([48.0, 74.0]));
    let steps = s.doc().unwrap().history.undo.len();
    run(&mut s, "fitCurve.setRange", json!({"min": 0.5, "max": 200}));
    assert_eq!(options(&mut s)["fitCurveRange"], json!([1.0, 100.0]), "held to 1..100");
    assert!(s.execute("fitCurve.setRange", &json!({})).is_err());
    assert_eq!(s.doc().unwrap().history.undo.len(), steps);
    assert!(s.font().unwrap().info.params.get("Fit Curve Panel Settings").is_none());

    s.edit("param", |font| {
        Arc::make_mut(&mut font.info).params.set("Fit Curve Panel Settings", Plist::String("40, 60".into()));
        Ok(())
    })
    .unwrap();
    assert_eq!(options(&mut s)["fitCurveRange"], json!([40.0, 60.0]));
    run(&mut s, "fitCurve.setRange", json!({"max": 70}));
    assert_eq!(options(&mut s)["fitCurveRange"], json!([40.0, 70.0]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(options(&mut s)["fitCurveRange"], json!([40.0, 60.0]));

    // Both fields changed one after the other, the first past the second's old value.
    run(&mut s, "fitCurve.setRange", json!({"min": 80}));
    assert_eq!(options(&mut s)["fitCurveRange"], json!([80.0, 60.0]));
    run(&mut s, "fitCurve.setRange", json!({"max": 90}));
    assert_eq!(options(&mut s)["fitCurveRange"], json!([80.0, 90.0]));
}
