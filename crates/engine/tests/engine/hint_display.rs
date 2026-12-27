//! `hint.displayItems` (H3.q.4): the hint layers Edit View draws, as a query in font units.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{AlignmentZone, Path, Shape};
use serde_json::{Value, json};

/// Glyph `I` on master `m01`: bars from (100, 0) to (180, 700) and from (300, 0) to (380, 700),
/// drawn as `Path::rect` draws them (bottom left first, anticlockwise); zones at the baseline and at 700.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyph_mut("I")?.layer_mut("m01").unwrap().shapes =
            vec![Shape::Path(Path::rect(100.0, 0.0, 180.0, 700.0)), Shape::Path(Path::rect(300.0, 0.0, 380.0, 700.0))];
        for m in Arc::make_mut(&mut font.masters).iter_mut() {
            m.zones = vec![AlignmentZone { pos: 0.0, size: -10.0 }, AlignmentZone { pos: 700.0, size: 10.0 }];
        }
        Ok(())
    })
    .unwrap();
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn tt_display_items_place_badges_at_the_instructed_points_with_their_numbers() {
    let mut s = session();
    run(&mut s, "hint.tt.snapPoint", json!({"glyph": "I", "nodes": [[0, 0]]}));
    run(&mut s, "hint.tt.addStemHint", json!({"glyph": "I", "nodes": [[0, 0], [0, 3]]}));
    let r = run(&mut s, "hint.displayItems", json!({"glyph": "I", "kind": "tt"}));
    assert!(r.get("pixels").is_none(), "no pixels without ppem");
    let numbers = run(&mut s, "hint.tt.getPointIndexes", json!({"glyph": "I"}));
    let nodes = r["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 8, "every on-curve node of both bars");
    for n in nodes {
        let (path, node) = (n["path"].as_u64().unwrap() as usize, n["node"].as_u64().unwrap() as usize);
        assert_eq!(n["point"], numbers["paths"][path][node], "{n}");
    }
    assert_eq!(r["pointCount"], numbers["count"]);
    let ins = r["instructions"].as_array().unwrap();
    assert_eq!(ins.len(), 2);
    let snap = &ins[0];
    assert_eq!((&snap["type"], &snap["direction"]), (&json!("snap"), &json!("vertical")));
    assert_eq!(snap["target"], json!([100.0, 0.0]));
    assert_eq!(snap["targetPoint"], numbers["paths"][0][0]);
    assert_eq!(snap["badge"], json!({"at": [100.0, 0.0], "side": "left", "slot": 0}));
    assert_eq!(snap["selection"], json!({"instructions": [0]}));
    let stem = &ins[1];
    assert_eq!(stem["type"], "stem");
    assert_eq!((&stem["target"], &stem["targetNode"]), (&json!([100.0, 700.0]), &json!([0, 3])));
    assert_eq!(stem["references"], json!([[100.0, 0.0]]));
    assert_eq!(stem["badge"]["at"], json!([100.0, 350.0]), "halfway along the arrow from origin to target");
}

#[test]
fn ps_badge_labels_write_numbers_as_fields_do() {
    let mut s = session();
    run(&mut s, "hint.ps.addHorizontalHint", json!({"glyph": "I", "origin": 100.256, "size": 20.5}));
    let r = run(&mut s, "hint.displayItems", json!({"glyph": "I", "kind": "ps"}));
    assert_eq!(r["hints"][0]["badge"]["label"], "100.26 / 20.5", "at most two decimals, no trailing zeros");
}

/// The x values of the points of `contour` (`[x, y, onCurve]` lists).
fn xs(contour: &Value) -> Vec<f64> {
    contour.as_array().unwrap().iter().map(|p| p[0].as_f64().unwrap()).collect()
}
