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
