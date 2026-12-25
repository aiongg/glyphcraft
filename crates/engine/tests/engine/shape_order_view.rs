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

#[test]
fn two_masters_list_their_shapes_in_matching_order_counted_from_one() {
    let mut s = session();
    let out = view(&mut s);
    let layers = out["layers"].as_array().unwrap();
    assert_eq!(layers.len(), 2);
    for l in layers {
        let kinds: Vec<_> = l["shapes"].as_array().unwrap().iter().map(|sh| (sh["index"].as_u64().unwrap(), sh["kind"].as_str().unwrap())).collect();
        assert_eq!(kinds, [(1, "path"), (2, "path"), (3, "path")]);
        assert_eq!(l["total"], 3);
    }
    assert_eq!((layers[0]["layer"].as_str(), layers[1]["layer"].as_str()), (Some("thin"), Some("black")));
    // Reordering the layer shows in the view: the index in the view is the engine's index plus one.
    s.execute("glyph.setShapeOrder", &json!({"glyph": "e", "layer": "thin", "order": [2, 0, 1]})).unwrap();
    let out = view(&mut s);
    let first = &out["layers"][0]["shapes"][0];
    assert_eq!(first["index"], 1);
    assert_eq!(first["contours"][0]["points"][0], json!([200.0, 0.0]));
}

#[test]
fn an_open_path_has_an_open_outline() {
    let mut s = session();
    let out = view(&mut s);
    let line = &out["layers"][0]["shapes"][1];
    assert_eq!(line["closed"], false);
    assert_eq!(line["contours"], json!([{"closed": false, "points": [[0.0, 0.0], [300.0, 100.0]]}]));
    assert_eq!(out["layers"][0]["bounds"], json!([0.0, 0.0, 300.0, 700.0]));
}

#[test]
fn an_unknown_glyph_is_refused() {
    let mut s = session();
    assert!(s.query("glyph.shapeOrderView", &json!({"glyph": "nope"})).is_err());
}

/// A file may hold a master's intermediate layer before the master's own; the view lists the master's first.
#[test]
fn a_masters_layer_comes_before_its_intermediate_layers() {
    let mut s = session();
    s.edit("brace", |f| {
        let mut brace = layer("thin", vec![rect(0.0, 200.0)]);
        brace.id = "brace".into();
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        f.glyph_mut("e")?.layers.insert(0, brace);
        Ok(())
    })
    .unwrap();
    let out = view(&mut s);
    let ids: Vec<&str> = out["layers"].as_array().unwrap().iter().map(|l| l["layer"].as_str().unwrap()).collect();
    assert_eq!(ids, ["thin", "brace", "black"]);
}
