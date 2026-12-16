//! `glyph.setAnchorsForAllMasters` across several glyphs and masters (H5.test.5). The node commands
//! "in All Masters" are covered with their skipped layers in `match_layers.rs`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Layer, Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn font_json(s: &Session) -> Value {
    serde_json::to_value(s.doc().unwrap().font.as_ref()).unwrap()
}

/// Glyphs `A`, `B` and `C` with a rectangle on the masters `m01` and `m02`; `C` only has it on `m01`.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("fixture", |f: &mut Font| {
        let mut m = f.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        Arc::make_mut(&mut f.masters).push(m);
        for name in ["A", "B", "C"] {
            let mut g = f.glyph_mut(name)?;
            g.layers[0].shapes.push(Shape::Path(Path::rect(100.0, 0.0, 500.0, 700.0)));
            if name != "C" {
                let mut l = Layer::new("m02", 600.0);
                l.shapes.push(Shape::Path(Path::rect(100.0, 0.0, 500.0, 700.0)));
                g.layers.push(l);
            }
        }
        Ok(())
    })
    .unwrap();
    s
}

fn anchor_names(s: &Session, glyph: &str, layer: &str) -> Vec<String> {
    let g = s.font().unwrap().glyph(glyph).unwrap();
    g.layers.iter().find(|l| l.id == layer).map(|l| l.anchors.iter().map(|a| a.name.clone()).collect()).unwrap_or_default()
}

#[test]
fn set_anchors_for_all_masters_covers_every_glyph_and_master_in_one_undo_step() {
    let mut s = session();
    let before = font_json(&s);
    run(&mut s, "glyph.toggleLocked", json!({"glyph": "B", "locked": true}));
    let locked = font_json(&s);
    let r = run(&mut s, "glyph.setAnchorsForAllMasters", json!({"glyphs": ["A", "B", "C"]}));
    assert_eq!(r["glyphs"], json!(["A", "C"]), "{r}");
    assert_eq!(r["skipped"][0]["glyph"], "B", "{r}");
    assert!(r["added"].as_u64().unwrap() >= 6, "at least top and bottom on three layers: {r}");
    for layer in ["m01", "m02"] {
        let names = anchor_names(&s, "A", layer);
        assert!(names.contains(&"top".to_string()) && names.contains(&"bottom".to_string()), "A {layer}: {names:?}");
        assert!(anchor_names(&s, "B", layer).is_empty(), "the locked glyph is untouched on {layer}");
    }
    assert!(!anchor_names(&s, "C", "m01").is_empty(), "C has its one master layer set");
    assert_eq!(anchor_names(&s, "A", "m01"), anchor_names(&s, "A", "m02"), "the masters get the same set");
    // Running it again adds nothing to a layer that has the defaults.
    let done = font_json(&s);
    let again = run(&mut s, "glyph.setAnchorsForAllMasters", json!({"glyph": "A"}));
    assert_eq!(again["added"], 0, "{again}");
    assert_eq!(font_json(&s), done);
    // One undo takes back the run that added the anchors (a run that changed nothing may leave a step of its own).
    for _ in 0..2 {
        if font_json(&s) != locked {
            run(&mut s, "edit.undo", json!({}));
        }
    }
    assert_eq!(font_json(&s), locked, "undo takes the anchors back");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font_json(&s), before);
}

#[test]
fn set_anchors_for_all_masters_refuses_a_locked_glyph_named_alone_and_a_layer_choice() {
    let mut s = session();
    run(&mut s, "glyph.toggleLocked", json!({"glyph": "A", "locked": true}));
    let before = font_json(&s);
    let e = s.execute("glyph.setAnchorsForAllMasters", &json!({"glyph": "A"})).unwrap_err().to_string();
    assert!(e.contains("locked") || e.contains('A'), "{e}");
    let e = s.execute("glyph.setAnchorsForAllMasters", &json!({"glyph": "C", "layer": "m01"})).unwrap_err().to_string();
    assert!(e.contains("every master layer"), "{e}");
    let e = s.execute("glyph.setAnchorsForAllMasters", &json!({"glyph": "Nope"})).unwrap_err().to_string();
    assert!(!e.is_empty());
    assert_eq!(font_json(&s), before, "a refused command changes nothing");
}
