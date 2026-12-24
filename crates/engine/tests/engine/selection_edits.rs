//! `selection.setHandleVector` and `selection.setBoxSize`: the Info box's handle and box fields.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// `A` with one closed path: a line from (0, 0) to (100, 0), then a curve to (0, 100) whose first handle, point 2,
/// sits at (100, 30): 30 units straight up from its node (100, 0).
fn session() -> Session {
    let mut s = Session::with_document();
    let nodes = json!([
        {"x": 0, "y": 0}, {"x": 100, "y": 0},
        {"x": 100, "y": 30, "type": "offcurve"}, {"x": 60, "y": 100, "type": "offcurve"}, {"x": 0, "y": 100, "type": "curve"},
    ]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nodes, "closed": true}));
    s
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn info(s: &mut Session, p: Value) -> Value {
    s.query("selection.getInfo", &p).unwrap_or_else(|e| panic!("selection.getInfo {p}: {e}"))
}

#[test]
fn a_handle_length_keeps_its_direction_and_dx_moves_it_from_its_node() {
    let mut s = session();
    let out = run(&mut s, "selection.setHandleVector", json!({"glyph": "A", "handle": [0, 2], "length": 100}));
    assert_eq!(out["node"], json!([0, 1]), "{out}");
    let h = info(&mut s, json!({"glyph": "A", "points": [[0, 2]]}))["handle"].clone();
    assert!(near(h["x"].as_f64().unwrap(), 100.0) && near(h["y"].as_f64().unwrap(), 100.0), "straight up, 100 long: {h}");
    run(&mut s, "selection.setHandleVector", json!({"glyph": "A", "handle": [0, 2], "dx": -40}));
    let h = info(&mut s, json!({"glyph": "A", "points": [[0, 2]]}))["handle"].clone();
    assert!(near(h["dx"].as_f64().unwrap(), -40.0) && near(h["dy"].as_f64().unwrap(), 100.0), "dY kept: {h}");
    assert!(s.execute("selection.setHandleVector", &json!({"glyph": "A", "handle": [0, 1], "length": 10})).is_err(), "an on-curve node");
    assert!(s.execute("selection.setHandleVector", &json!({"glyph": "A", "handle": [0, 2], "length": -1})).is_err());
    assert!(s.execute("selection.setHandleVector", &json!({"glyph": "A", "handle": [0, 2], "length": 5, "dx": 1})).is_err());
}

#[test]
fn doubling_the_box_width_scales_200_percent_about_the_reference_point() {
    let mut s = session();
    let all = json!([[0, 0], [0, 1], [0, 2], [0, 3], [0, 4]]);
    let out = run(&mut s, "selection.setBoxSize", json!({"glyph": "A", "points": all, "width": 200, "referencePoint": "right"}));
    assert_eq!(out["scale"]["x"], 200.0, "{out}");
    assert_eq!(out["scale"]["y"], 100.0, "the lock is open: the height stays");
    let box_ = info(&mut s, json!({"glyph": "A", "points": all, "referencePoint": "bottomRight"}));
    assert_eq!(box_["width"].as_f64().unwrap(), 200.0, "{box_}");
    assert_eq!(box_["height"].as_f64().unwrap(), 100.0);
    assert_eq!(box_["x"].as_f64().unwrap(), 100.0, "the right edge stays where it was: {box_}");
    let locked = run(&mut s, "selection.setBoxSize", json!({"glyph": "A", "points": all, "height": 50, "lock": true}));
    assert_eq!(locked["width"].as_f64().unwrap(), 100.0, "the lock halves the width too: {locked}");
    assert!(s.execute("selection.setBoxSize", &json!({"glyph": "A", "points": all, "width": 10, "height": 10, "lock": true})).is_err());
}

#[test]
fn a_size_of_zero_brings_points_to_one_line_and_leaves_shapes_alone() {
    for (side, reference, held) in [("width", "bottomLeft", 0), ("width", "right", 1), ("height", "top", 1), ("height", "bottom", 0)] {
        let mut s = Session::with_document();
        run(&mut s, "path.addPath", json!({"glyph": "I", "nodes": [{"x": 10, "y": 20}, {"x": 60, "y": 90}, {"x": 200, "y": 300}]}));
        let points = json!([[0, 0], [0, 1]]);
        let (key, other) = if side == "width" { ("x", "y") } else { ("y", "x") };
        let at = |s: &mut Session, n: usize, key: &str| info(s, json!({"glyph": "I", "points": [[0, n]]}))[key].as_f64().unwrap();
        let (to, kept) = (at(&mut s, held, key), at(&mut s, 1, other));
        let undo = s.active().unwrap().history.undo.len();
        let out = run(&mut s, "selection.setBoxSize", json!({"glyph": "I", "points": points, side: 0, "lock": true, "referencePoint": reference}));
        assert_eq!(out[side].as_f64(), Some(0.0), "{side} {reference}: {out}");
        assert_eq!((at(&mut s, 0, key), at(&mut s, 1, key), at(&mut s, 1, other)), (to, to, kept), "{side} {reference}");
        assert_eq!(s.active().unwrap().history.undo.len(), undo + 1);
        assert!(s.execute("selection.setBoxSize", &json!({"glyph": "I", "shapes": [0], side: 0})).is_err(), "a shape is not flattened");
        assert!(s.execute("selection.setBoxSize", &json!({"glyph": "I", "points": points, "width": 0, "height": 5})).is_err());
    }
}
