//! `layer.displayAids` (H.draw.3): the aids of a layer as data.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Glyph, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

const K: f64 = 55.228_474_98;

fn quarter_glyph() -> Glyph {
    let mut g = Glyph::new("quarter");
    let mut l = Layer::new("m01", 300.0);
    l.id = "m01".into();
    let nodes = vec![
        Node::new(100.0, 0.0, NodeKind::Line),
        Node::new(100.0, K, NodeKind::OffCurve),
        Node::new(K, 100.0, NodeKind::OffCurve),
        Node::new(0.0, 100.0, NodeKind::Curve),
    ];
    l.shapes.push(Shape::Path(Path::new(false, nodes)));
    g.layers.push(l);
    g
}

fn aids(s: &mut Session, names: Value) -> Vec<Value> {
    let r = s.execute("layer.displayAids", &json!({"glyph": "quarter", "aids": names})).unwrap();
    r["aids"].as_array().unwrap().clone()
}
