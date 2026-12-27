//! `glyph.shapeOrderView`: the Shape Order view as a query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Layer, Master, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

fn rect(x0: f64, w: f64) -> Shape {
    Shape::Path(Path::rect(x0, 0.0, x0 + w, 700.0))
}

fn open_line() -> Shape {
    Shape::Path(Path::new(false, vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(300.0, 100.0, NodeKind::Line)]))
}

fn layer(master: &str, shapes: Vec<Shape>) -> Layer {
    let mut l = Layer::new(master, 500.0);
    l.id = master.into();
    l.shapes = shapes;
    l
}

fn session() -> Session {
    let mut f = Font::new("Order");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(
        [("thin", 100.0), ("black", 900.0)]
            .iter()
            .map(|(id, w)| Master { id: (*id).into(), name: (*id).into(), location: PerAxis::as_read(vec![*w]), ..Master::default() })
            .collect(),
    );
    let mut e = Glyph::new("e");
    e.layers = vec![
        layer("thin", vec![rect(0.0, 100.0), open_line(), rect(200.0, 30.0)]),
        layer("black", vec![rect(0.0, 300.0), open_line(), rect(400.0, 30.0)]),
    ];
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(e)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn view(s: &mut Session) -> Value {
    s.query("glyph.shapeOrderView", &json!({"glyph": "e"})).unwrap()
}
