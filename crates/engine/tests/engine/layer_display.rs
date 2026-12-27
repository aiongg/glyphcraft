//! `layer.display` (H.comp.2, H11.disp.1): component states, placeholders, the expanded outline of a stroked path,
//! node marks and component fills; `anchor.markCloud`; the selection frame of `selection.describe`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Glyph, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

fn display(s: &mut Session, glyph: &str) -> Value {
    s.execute("layer.display", &json!({"glyph": glyph})).unwrap_or_else(|e| panic!("layer.display {glyph}: {e}"))
}

fn state_of(r: &Value, shape: usize) -> (Value, Value) {
    let c = r["components"].as_array().unwrap().iter().find(|c| c["shape"] == shape).unwrap();
    (c["state"].clone(), c["placeholder"].clone())
}

fn rect_glyph(name: &str, w: f64) -> Glyph {
    let mut g = Glyph::new(name);
    let mut l = Layer::new("m01", 600.0);
    l.id = "m01".into();
    l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, w, 100.0)));
    g.layers.push(l);
    g
}

fn line(x: f64, y: f64) -> Node {
    Node::new(x, y, NodeKind::Line)
}

/// With the font parameter `unfilledLoops`, Fill Preview leaves out a loop of any size.
#[test]
fn unfilled_loops_are_left_out_of_the_fill() {
    let mut s = Session::with_document();
    let nodes: Vec<_> = [(0, 0), (100, 0), (100, 250), (250, 100), (0, 100)].iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
    s.execute("path.addPath", &json!({"glyph": "A", "nodes": nodes})).unwrap();
    let shown = |s: &mut Session| s.execute("layer.display", &json!({"glyph": "A"})).unwrap();
    assert!(shown(&mut s)["fill"].is_null(), "the loop is part of the shape");
    s.edit("setup", |font| {
        let param = glyphcraft_engine::model::Param::new("unfilledLoops", glyphcraft_engine::model::plist::Value::Bool(true));
        std::sync::Arc::make_mut(&mut font.info).params.0.push(param);
        Ok(())
    })
    .unwrap();
    let v = shown(&mut s);
    let fill = v["fill"].as_str().unwrap_or_else(|| panic!("{v}"));
    assert!(!fill.contains("250") && v["outline"].as_str().unwrap().contains("250"), "{v}");
}
