//! `selection.describe`: the Info box's glyph box, selection box and stroke values as one query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn describe(s: &mut Session, p: Value) -> Value {
    s.query("selection.describe", &p).unwrap_or_else(|e| panic!("selection.describe: {e}"))
}

/// `H` 600 wide, `O` 500 wide, both with a rectangle.
fn session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "H", "nodes": rect(50.0, 0.0, 550.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "O", "nodes": rect(30.0, 0.0, 470.0, 700.0)}));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["H"], "value": 600}));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["O"], "value": 500}));
    s
}

#[test]
fn glyph_box_reports_metrics_and_mixed_values_over_several_glyphs() {
    let mut s = session();
    let one = describe(&mut s, json!({"glyph": "H"}));
    let b = &one["glyphBox"];
    assert_eq!(b["fields"]["width"]["value"], json!(600.0), "{one}");
    assert_eq!(b["fields"]["left"]["value"], json!(50.0), "{one}");
    assert_eq!(b["fields"]["left"]["state"], json!("number"), "{one}");
    assert_eq!(b["mixed"], json!([]));
    assert!(one["selection"].is_null(), "nothing selected, no selection box");

    let two = describe(&mut s, json!({"glyph": "H", "glyphs": ["H", "O"]}));
    let b = &two["glyphBox"];
    assert_eq!(b["glyphs"], json!(["H", "O"]), "{two}");
    assert!(b["mixed"].as_array().unwrap().contains(&json!("width")), "widths 600 and 500 differ: {two}");
    assert!(b["fields"]["width"]["value"].is_null(), "{two}");
}

#[test]
fn one_node_reports_its_coordinates_and_a_box_its_size() {
    let mut s = session();
    let node = describe(&mut s, json!({"glyph": "H", "points": [[0, 2]]}));
    let sel = &node["selection"];
    assert_eq!(sel["kind"], json!("node"), "{node}");
    assert_eq!((sel["x"].as_f64(), sel["y"].as_f64()), (Some(550.0), Some(700.0)), "{node}");
    assert_eq!((sel["selected"].as_u64(), sel["total"].as_u64()), (Some(1), Some(4)), "{node}");

    let whole = describe(&mut s, json!({"glyph": "H", "shapes": [0]}));
    let sel = &whole["selection"];
    assert_eq!(sel["kind"], json!("box"), "{whole}");
    assert_eq!((sel["width"].as_f64(), sel["height"].as_f64()), (Some(500.0), Some(700.0)), "{whole}");
}

#[test]
fn stroked_paths_report_their_width_and_caps_and_mark_what_differs() {
    let mut s = session();
    run(&mut s, "path.addRectangle", json!({"glyph": "H", "x": 700, "y": 0, "width": 100, "height": 100}));
    run(&mut s, "path.setStroke", json!({"glyph": "H", "shapes": [0], "width": 30, "join": "round", "capStart": "square"}));
    let one = describe(&mut s, json!({"glyph": "H", "shapes": [0]}));
    let st = &one["stroke"];
    assert_eq!(st["stroked"], json!(true), "{one}");
    assert_eq!(st["width"], json!(30.0), "{one}");
    assert_eq!(st["join"], json!("round"), "{one}");
    assert_eq!(st["capStart"], json!("square"), "{one}");
    assert_eq!(st["anyClosed"], json!(true));

    // The second path has no stroke: nothing is shared.
    let both = describe(&mut s, json!({"glyph": "H", "shapes": [0, 1]}));
    assert_eq!(both["stroke"]["stroked"], json!(true), "{both}");
    assert!(both["stroke"]["width"].is_null(), "{both}");
}

/// Several glyphs chosen in the text beside a selection in the edited glyph: the glyph box shows what the glyphs
/// share, the selection box and the strokes the selection. A segment names its path as a node does.
#[test]
fn glyphs_of_a_text_selection_go_with_a_selection_in_the_edited_glyph() {
    let mut s = session();
    let out = describe(&mut s, json!({"glyph": "H", "glyphs": ["H", "O"], "points": [[0, 0]]}));
    assert_eq!(out["glyphBox"]["glyphs"], json!(["H", "O"]), "{out}");
    assert_eq!(out["selection"]["kind"], json!("node"), "{out}");
    assert_eq!(out["stroke"]["paths"], json!([0]), "{out}");
    let segment = describe(&mut s, json!({"glyph": "H", "segments": [[0, 1]]}));
    assert_eq!(segment["stroke"]["paths"], json!([0]), "{segment}");
}

/// A selection of two kinds of object (a node and an anchor, a path and an anchor) is measured as one box over both;
/// two nodes give their distance; one handle gives its offset from its node.
#[test]
fn mixed_selections_are_one_box_and_a_handle_is_measured_from_its_node() {
    let mut s = session();
    run(&mut s, "anchor.add", json!({"glyph": "H", "name": "top", "x": 300, "y": 800}));

    let mixed = describe(&mut s, json!({"glyph": "H", "points": [[0, 0]], "anchors": ["top"]}));
    let sel = &mixed["selection"];
    assert_eq!(sel["kind"], json!("box"), "a node and an anchor: {mixed}");
    assert_eq!((sel["width"].as_f64(), sel["height"].as_f64()), (Some(250.0), Some(800.0)), "from (50, 0) to (300, 800): {mixed}");
    assert_eq!((sel["selected"].as_u64(), sel["total"].as_u64()), (Some(1), Some(4)), "{mixed}");
    assert!(sel["distance"].is_null(), "only two nodes have a distance: {mixed}");
    assert_eq!(mixed["stroke"]["paths"], json!([0]), "the node's path: {mixed}");

    let whole = describe(&mut s, json!({"glyph": "H", "shapes": [0], "anchors": ["top"]}));
    let sel = &whole["selection"];
    assert_eq!(sel["kind"], json!("box"), "{whole}");
    assert_eq!((sel["width"].as_f64(), sel["height"].as_f64()), (Some(500.0), Some(800.0)), "the rectangle and the anchor above it: {whole}");
    assert_eq!(sel["selected"].as_u64(), Some(0), "no points named: {whole}");

    let two = describe(&mut s, json!({"glyph": "H", "points": [[0, 0], [0, 2]]}));
    let sel = &two["selection"];
    assert_eq!(sel["kind"], json!("box"), "{two}");
    let length = sel["distance"].as_f64().unwrap();
    assert!((length - 500f64.hypot(700.0)).abs() < 1e-9, "{two}");

    let line = |x: f64, y: f64| json!({"x": x, "y": y});
    let off = |x: f64, y: f64| json!({"x": x, "y": y, "type": "offcurve"});
    let curve = |x: f64, y: f64| json!({"x": x, "y": y, "type": "curve"});
    run(
        &mut s,
        "path.addPath",
        json!({"glyph": "O", "nodes": [line(0.0, 0.0), off(0.0, 100.0), off(100.0, 200.0), curve(200.0, 200.0), line(200.0, 0.0)]}),
    );
    let handle = describe(&mut s, json!({"glyph": "O", "points": [[1, 1]]}));
    let sel = &handle["selection"];
    assert_eq!(sel["kind"], json!("handle"), "{handle}");
    assert_eq!((sel["x"].as_f64(), sel["y"].as_f64()), (Some(0.0), Some(100.0)), "{handle}");
    assert_eq!((sel["dx"].as_f64(), sel["dy"].as_f64(), sel["length"].as_f64()), (Some(0.0), Some(100.0), Some(100.0)), "{handle}");
    assert_eq!((sel["selected"].as_u64(), sel["total"].as_u64()), (Some(1), Some(9)), "4 nodes of the rectangle and 5 of the curve: {handle}");
}
