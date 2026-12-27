//! Draw Freehand (`path.drawFreehand`): a line drawn by hand becomes a path, and goes on from the end of one.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_model::{Path, Shape};
use glyphcraft_testkit::snapshot;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn paths(s: &Session) -> Vec<Path> {
    let font = s.font().unwrap();
    let master = font.default_master().unwrap().id.clone();
    let shapes = &font.glyph("A").unwrap().layer(&master).unwrap().shapes;
    shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path.clone()) } else { None }).collect()
}

fn on_curve(path: &Path) -> Vec<(f64, f64, bool)> {
    path.nodes.iter().filter(|n| n.on_curve()).map(|n| (n.x, n.y, n.smooth)).collect()
}

#[test]
fn a_line_drawn_by_hand_becomes_a_path_and_goes_on_from_an_end() {
    let mut s = Session::with_document();
    // Over a half circle and straight back to the start.
    let arch = (0..=100).map(|i| (std::f64::consts::PI * f64::from(i) / 100.0).sin_cos()).map(|(y, x)| json!([100.0 - 100.0 * x, 100.0 * y]));
    let way: Vec<Value> = arch.chain((1..=50).map(|i| json!([200.0 - 4.0 * f64::from(i), 0.0]))).collect();
    let drawn = run(&mut s, "path.drawFreehand", json!({"glyph": "A", "way": way}));
    assert_eq!((&drawn["closed"], &drawn["shape"]), (&json!(true), &json!(0)), "{drawn}");
    let nodes = on_curve(&paths(&s)[0]);
    assert!(nodes.len() <= 8, "few nodes: {nodes:?}");
    for corner in [(0.0, 0.0, false), (200.0, 0.0, false)] {
        assert!(nodes.contains(&corner), "a sharp turn stays a corner: {nodes:?}");
    }
    assert!(nodes.iter().any(|&(x, y, smooth)| smooth && (x - 100.0).abs() <= 4.0 && (y - 100.0).abs() <= 2.0), "a node at the top: {nodes:?}");
    run(&mut s, "edit.undo", json!({}));
    assert!(paths(&s).is_empty(), "one undo step");

    // On from the first node of an open path, which keeps its direction, and from there to its other end.
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}]}));
    let longer = run(&mut s, "path.drawFreehand", json!({"glyph": "A", "way": [[1, 1], [0, 50], [0, 100]], "continue": [0, 0]}));
    let path = paths(&s).pop().unwrap();
    let nodes = on_curve(&path);
    assert_eq!((nodes[0], nodes[nodes.len() - 1], path.closed), ((0.0, 100.0, false), (100.0, 0.0, false), false), "{longer}");
    assert!(nodes.contains(&(0.0, 0.0, false)), "{nodes:?}");
    let last = path.nodes.len() - 1;
    let closed = run(&mut s, "path.drawFreehand", json!({"glyph": "A", "way": [[100, 0], [60, 50], [3, 98]], "continue": [0, last]}));
    assert_eq!(closed["closed"], true);
    let all = paths(&s);
    assert!(all.len() == 1 && all[0].closed && on_curve(&all[0])[0] == (0.0, 100.0, false), "{all:?}");

    let before = snapshot(&s);
    let many: Vec<Value> = (0..10_001).map(|i| json!([i, 0])).collect();
    for wrong in
        [json!({"way": many}), json!({"way": [[0, 0]]}), json!({"way": [[0, 0], [9, "x"]]}), json!({"way": [[0, 0], [9, 9]], "continue": [0, 0]})]
    {
        let mut params = wrong;
        params["glyph"] = json!("A");
        assert!(s.execute("path.drawFreehand", &params).is_err());
        assert_eq!(snapshot(&s), before, "a refused call changes nothing");
    }
}
