//! The interpolation curve of a node as a query: hoi.describe.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::{EngineError, Session};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Masters at weight 400 and 700; glyph `A` a rectangle that moves and widens from the first to the second.
/// Returns the session and the two layer ids.
fn two_masters() -> (Session, String, String) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght"}));
    run(&mut s, "font.master.add", json!({}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": {"wght": 400}}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": {"wght": 700}}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (layer, x, width) in [(&ids[0], 0, 100), (&ids[1], 40, 300)] {
        run(&mut s, "path.addRectangle", json!({"glyph": "A", "layer": layer, "x": x, "y": 0, "width": width, "height": 500}));
    }
    (s, ids[0].clone(), ids[1].clone())
}

fn graph(r: &Value) -> Vec<(f64, f64)> {
    r["graph"]["points"].as_array().unwrap().iter().map(|p| (p[0].as_f64().unwrap(), p[1].as_f64().unwrap())).collect()
}

#[test]
fn a_linear_node_gives_the_diagonal_and_a_curved_node_gives_knobs_and_a_bent_graph() {
    let (mut s, light, bold) = two_masters();
    let r = run(&mut s, "hoi.describe", json!({"glyph": "A", "layer": light, "node": [0, 1]}));
    assert_eq!((r["kind"].clone(), r["axis"].clone(), r["upperLayer"].clone()), (json!("linear"), json!("wght"), json!(bold)), "{r}");
    assert_eq!(r["knobs"], json!([]));
    assert!(graph(&r).iter().all(|(x, y)| (x - y).abs() < 1e-9), "{r}");

    run(&mut s, "hoi.setControlPoints", json!({"glyph": "A", "layer": light, "points": [[0, 1]], "axis": "wght", "positions": [[900.0, -700.0]]}));
    let r = run(&mut s, "hoi.describe", json!({"glyph": "A", "layer": light, "node": [0, 1], "axis": "wght"}));
    assert_eq!((r["kind"].clone(), r["knobs"][0].clone()), (json!("intermediatePoint"), json!([900.0, -700.0])), "{r}");
    assert!(graph(&r).iter().any(|(x, y)| (x - y).abs() > 0.01), "a non-linear graph: {r}");

    run(&mut s, "hoi.setInterpolationType", json!({"glyph": "A", "layer": light, "points": [[0, 1]], "axis": "wght", "type": "handles"}));
    let r = run(&mut s, "hoi.describe", json!({"glyph": "A", "layer": light, "node": [0, 1]}));
    assert_eq!((r["kind"].clone(), r["knobs"].as_array().unwrap().len()), (json!("handles"), 2), "{r}");
}

#[test]
fn a_node_with_no_layer_above_is_refused_with_the_reason() {
    let (mut s, _light, bold) = two_masters();
    match s.execute("hoi.describe", &json!({"glyph": "A", "layer": bold, "node": [0, 1]})) {
        Err(EngineError::BadParams { message, .. }) => assert!(message.contains("no layer above"), "{message}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert!(s.execute("hoi.describe", &json!({"glyph": "A", "node": [0, 1], "axis": "zzzz"})).is_err());
}
