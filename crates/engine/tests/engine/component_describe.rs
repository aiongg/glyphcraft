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

/// Two components at different places: the shared fields hold their value, the others are null.
#[test]
fn component_describe_shows_shared_values_and_null_where_components_differ() {
    let mut s = smart_session();
    let r = run(&mut s, "component.describe", json!({"glyph": "A", "shapes": [0, 2]}));
    let b = &r["component"];
    assert_eq!((b["components"].clone(), b["base"].clone()), (json!([0, 2]), json!("_part.bar")));
    assert_eq!((b["x"].clone(), b["y"].as_f64(), b["scaleX"].as_f64()), (Value::Null, Some(0.0), Some(100.0)));
    assert_eq!((b["xFree"].clone(), b["editable"].clone(), b["smart"].clone()), (json!(true), json!(true), json!([0, 2])));
    // A mixed base reads as null; a list without components gives no box; the background is refused.
    let r = run(&mut s, "component.describe", json!({"glyph": "A", "shapes": [0, 1]}));
    assert_eq!((r["component"]["base"].clone(), r["component"]["smart"].clone()), (Value::Null, json!([0])));
    let r = run(&mut s, "component.describe", json!({"glyph": "_part.bar"}));
    assert_eq!(r["component"], Value::Null);
    assert!(s.execute("component.describe", &json!({"glyph": "A", "side": "background"})).is_err());
}

/// The smart rows, the handle the `Width` anchor makes and the sizes the box knobs set; a locked component has no
/// handle.
#[test]
fn smart_describe_gives_rows_handles_and_sizes_and_none_for_a_locked_component() {
    let mut s = smart_session();
    run(&mut s, "smartComponent.setValue", json!({"glyph": "A", "component": 2, "property": "Width", "value": 400}));
    let r = run(&mut s, "smart.describe", json!({"glyph": "A", "shapes": [0, 1, 2]}));
    assert_eq!(r["components"], json!([0, 2]));
    let row = &r["rows"][0];
    assert_eq!((row["name"].clone(), row["value"].clone(), row["components"].clone()), (json!("Width"), Value::Null, json!([0, 2])));
    assert_eq!(r["handles"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(r["sizes"], json!([]), "sizes only for one component alone");

    let r = run(&mut s, "smart.describe", json!({"glyph": "A", "shapes": [0]}));
    let h = &r["handles"][0];
    assert_eq!((h["shape"].clone(), h["at"]["x"].as_f64(), h["atMax"]["x"].as_f64()), (json!(0), Some(210.0), Some(610.0)));
    let w = &r["sizes"][0]["width"];
    assert_eq!((w["sizeAtMin"].as_f64(), w["sizeAtMax"].as_f64()), (Some(200.0), Some(600.0)));
    assert_eq!(r["sizes"][0]["height"], Value::Null);

    s.edit("lock", |font| {
        let mut a = font.glyph_mut("A")?;
        if let Some(Shape::Component(c)) = a.layer_mut("m01").unwrap().shapes.get_mut(0) {
            c.info.locked = true;
        }
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "smart.describe", json!({"glyph": "A", "shapes": [0]}));
    assert_eq!((r["handles"].clone(), r["rows"].as_array().map(Vec::len)), (json!([]), Some(1)));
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

/// A cap's scale, alignment and Fit read back as `capComponent.set*` set them, by hint and by one of its nodes.
#[test]
fn corner_describe_reads_a_caps_scale_and_alignment_back() {
    let mut s = cap_session();
    run(&mut s, "capComponent.add", json!({"glyph": "l", "points": [[0, 3], [0, 2]], "cap": "_cap.flag"}));
    run(&mut s, "capComponent.setScale", json!({"glyph": "l", "caps": [0], "scaleX": 50, "scaleY": 120}));
    run(&mut s, "capComponent.setAlignment", json!({"glyph": "l", "caps": [0], "mode": "right"}));
    run(&mut s, "capComponent.setFit", json!({"glyph": "l", "caps": [0], "fit": false}));
    let r = run(&mut s, "corner.describe", json!({"glyph": "l", "hints": [0]}));
    let cap = &r["cap"];
    assert_eq!((cap["caps"].clone(), cap["name"].clone(), cap["exists"].clone()), (json!([0]), json!("_cap.flag"), json!(true)));
    assert_eq!((cap["scale"][0].as_f64(), cap["scale"][1].as_f64()), (Some(50.0), Some(120.0)));
    assert_eq!((cap["mode"].clone(), cap["fit"].clone()), (json!("right"), json!(false)));
    assert_eq!((r["corner"].clone(), r["segment"].clone(), r["brush"].clone()), (Value::Null, Value::Null, Value::Null));
    // Either of its two nodes finds it; another node does not.
    for node in [2, 3] {
        assert_eq!(run(&mut s, "corner.describe", json!({"glyph": "l", "points": [[0, node]]}))["cap"], *cap);
    }
    assert_eq!(run(&mut s, "corner.describe", json!({"glyph": "l", "points": [[0, 0]]}))["cap"], Value::Null);
    assert!(s.execute("corner.describe", &json!({"glyph": "l", "hints": [5]})).is_err());
}
