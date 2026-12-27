//! The Info box and Smart Component queries (H.comp.1): `component.describe`, `corner.describe` and `smart.describe`.
//! The functions behind them are in `glyphcraft_components::describe`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Font, Glyph, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// `_part.bar`, a smart glyph with a Width property from 200 to 600: its master layer holds a 200 × 100 rectangle and
/// an anchor `Width` at (200, 50), its layer `Wide` a 600 × 100 rectangle and the anchor at (600, 50). `A` holds
/// components of `_part.bar` at (10, 0) and (40, 0) (shapes 0 and 2) and one of `B` (shape 1). Automatic alignment is
/// off, so the components stay where they are placed.
fn smart_session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        std::sync::Arc::make_mut(&mut font.info).settings.disables_automatic_alignment = Some(true);
        let mut part = Glyph::new("_part.bar");
        for (id, name, width) in [("m01", None, 200.0), ("wide", Some("Wide"), 600.0)] {
            let mut l = Layer::new("m01", 600.0);
            l.id = id.into();
            l.info.name = name.map(str::to_string);
            l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, width, 100.0)));
            l.anchors.push(Anchor::new("Width", width, 50.0));
            part.layers.push(l);
        }
        font.glyphs.push(part);
        let mut a = font.glyph_mut("A")?;
        let l = a.layer_mut("m01").unwrap();
        l.shapes.push(Shape::Component(Component::new("_part.bar", 10.0, 0.0)));
        l.shapes.push(Shape::Component(Component::new("B", 0.0, 0.0)));
        l.shapes.push(Shape::Component(Component::new("_part.bar", 40.0, 0.0)));
        Ok(())
    })
    .unwrap();
    run(&mut s, "smartGlyph.addProperty", json!({"glyph": "_part.bar", "name": "Width", "min": 200, "max": 600}));
    run(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "m01", "property": "Width", "pole": "min"}));
    run(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "Wide", "property": "Width", "pole": "max"}));
    s
}

/// `_cap.flag` (an origin cap) and `l`, an 80-unit stem.
fn cap_session() -> Session {
    let mut font = Font::new("Caps");
    let lines =
        |closed: bool, points: &[(f64, f64)]| Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()));
    let glyphs = [
        ("_cap.flag", lines(false, &[(0.0, 20.0), (-40.0, -30.0), (100.0, -30.0), (100.0, 20.0)]), 100.0),
        ("l", lines(true, &[(100.0, 0.0), (180.0, 0.0), (180.0, 700.0), (100.0, 700.0)]), 280.0),
    ];
    for (name, shape, width) in glyphs {
        // A new font already has `l`.
        if font.glyph(name).is_none() {
            font.add_glyph(name, Vec::new(), width).unwrap();
        }
        let mut g = font.glyph_mut(name).unwrap();
        let l = g.layer_mut("m01").unwrap();
        l.shapes = vec![shape];
        l.width = width;
        if name == "_cap.flag" {
            l.anchors.push(Anchor::new("origin", 0.0, 0.0));
        }
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}
