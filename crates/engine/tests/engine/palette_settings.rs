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
fn get_returns_what_set_wrote_and_a_refused_change_keeps_it() {
    let mut s = Session::with_document();
    let steps = s.doc().unwrap().history.undo.len();
    run(&mut s, "transform.setOrigin", json!({"mode": "reference", "point": [10, 20], "boxPoint": "left", "metric": "xHeight"}));
    run(&mut s, "transform.setSettings", json!({"scaleX": 50, "rotate": 45, "slant": -5}));
    run(&mut s, "transform.setScaleLock", json!({}));
    let wrote = json!({
        "origin": {"mode": "reference", "boxPoint": "left", "metric": "xHeight", "point": [10.0, 20.0]},
        "scale": {"x": 50.0, "y": 110.0, "locked": false},
        "rotateAngle": 45.0,
        "slantAngle": -5.0,
    });
    assert_eq!(settings(&mut s), wrote);
    for (id, bad) in [
        ("transform.setOrigin", json!({})),
        ("transform.setOrigin", json!({"boxPoint": "middle"})),
        ("transform.setOrigin", json!({"mode": "reference", "point": null})),
        ("transform.setOrigin", json!({"point": [1]})),
        ("transform.setSettings", json!({"scaleX": 20, "scaleY": 0})),
        ("transform.setSettings", json!({"slant": 90})),
        ("transform.setSettings", json!({"rotate": 3601})),
        ("infoBox.setReferencePoint", json!({"point": "middle"})),
    ] {
        assert!(s.execute(id, &bad).is_err(), "{id} {bad}");
    }
    assert_eq!(settings(&mut s), wrote);
    run(&mut s, "transform.setOrigin", json!({"point": null}));
    assert_eq!((&settings(&mut s)["origin"]["mode"], &settings(&mut s)["origin"]["point"]), (&json!("box"), &Value::Null));
    run(&mut s, "transform.setOrigin", json!({"point": [1, 2]}));
    assert_eq!(settings(&mut s)["origin"]["mode"], "reference", "a placed point is the origin");
    run(&mut s, "transform.setOrigin", json!({"boxPoint": "top"}));
    assert_eq!(settings(&mut s)["origin"]["mode"], "reference");
    run(&mut s, "transform.setOrigin", json!({"mode": "box", "point": [3, 4]}));
    assert_eq!((&settings(&mut s)["origin"]["mode"], &settings(&mut s)["origin"]["point"]), (&json!("box"), &json!([3.0, 4.0])));
    run(&mut s, "infoBox.setReferencePoint", json!({"point": "topRight"}));
    run(&mut s, "infoBox.setSizeLock", json!({}));
    assert_eq!(options(&mut s)["infoBox"], json!({"referencePoint": "topRight", "sizeLocked": true, "imageSizeLocked": true}));
    run(&mut s, "infoBox.setSizeLock", json!({"image": true}));
    assert_eq!(options(&mut s)["infoBox"], json!({"referencePoint": "topRight", "sizeLocked": true, "imageSizeLocked": false}));
    assert_eq!(s.doc().unwrap().history.undo.len(), steps);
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
