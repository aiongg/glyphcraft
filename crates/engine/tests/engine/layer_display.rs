//! `layer.display` (H.comp.2): component states, placeholders and the expanded outline of a stroked path.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Alignment, Component, Glyph, Layer, Path, Shape};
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

#[test]
fn layer_display_reports_component_states_and_placeholders() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyphs.push(rect_glyph("base", 200.0));
        let mut blank = Glyph::new("blank");
        let mut l = Layer::new("m01", 300.0);
        l.id = "m01".into();
        blank.layers.push(l);
        font.glyphs.push(blank);
        let mut loopy = Glyph::new("loopy");
        let mut l = Layer::new("m01", 300.0);
        l.id = "m01".into();
        l.shapes.push(Shape::Component(Component::new("loopy", 0.0, 0.0)));
        loopy.layers.push(l);
        font.glyphs.push(loopy);
        let mut host = Glyph::new("host");
        let mut l = Layer::new("m01", 600.0);
        l.id = "m01".into();
        for (name, x, y, alignment) in [
            ("base", 0.0, 0.0, Alignment::Default),
            ("base", 50.0, 20.0, Alignment::Disabled),
            ("nowhere", 0.0, 0.0, Alignment::Default),
            ("blank", 0.0, 0.0, Alignment::Default),
            ("loopy", 0.0, 0.0, Alignment::Default),
            ("base", 0.0, 40.0, Alignment::Horizontal),
        ] {
            let mut c = Component::new(name, x, y);
            c.info.alignment = alignment;
            l.shapes.push(Shape::Component(c));
        }
        host.layers.push(l);
        font.glyphs.push(host);
        Ok(())
    })
    .unwrap();
    let r = display(&mut s, "host");
    assert_eq!(state_of(&r, 0).0, json!("aligned"));
    assert_eq!(state_of(&r, 1).0, json!("manual"));
    assert_eq!(state_of(&r, 2), (json!("placeholder"), json!("missing")));
    assert_eq!(state_of(&r, 3), (json!("placeholder"), json!("empty")));
    assert_eq!(state_of(&r, 4), (json!("placeholder"), json!("circular")));
    assert_eq!(state_of(&r, 5).0, json!("horizontal"));
    let missing = r["components"].as_array().unwrap().iter().find(|c| c["shape"] == 2).unwrap();
    assert_eq!(missing["box"].as_array().unwrap().len(), 4);
    assert_eq!(missing["outline"], json!(""));
}

#[test]
fn layer_display_expands_a_stroked_open_path() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyphs.push(rect_glyph("stroked", 200.0));
        Ok(())
    })
    .unwrap();
    let plain = display(&mut s, "stroked");
    assert_eq!(plain["source"], Value::Null);
    s.execute("path.setStroke", &json!({"glyph": "stroked", "shapes": [0], "width": 40})).unwrap();
    let r = display(&mut s, "stroked");
    assert!(r["source"].is_string(), "the paths as drawn stay available");
    assert_ne!(r["outline"], r["source"]);
    assert_ne!(r["outline"], plain["outline"]);
    assert!(r["lines"].as_array().is_some_and(|l| !l.is_empty()));
}
