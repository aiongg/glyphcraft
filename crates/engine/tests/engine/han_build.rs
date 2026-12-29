//! 5.5.1: Create Composite builds Han characters from the components the font has.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Review, Shape};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The components of a glyph: the glyph, the share its strokes take, and its box.
fn components(s: &Session, glyph: &str) -> Vec<(String, f64, [f64; 4])> {
    let font = s.font().unwrap();
    let layer = font.glyph(glyph).unwrap().layers.first().unwrap();
    let parts = layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c) } else { None });
    parts
        .map(|c| {
            let drawn = font.glyph(&c.glyph).unwrap().layers.first().unwrap().shapes.len();
            assert!(drawn > 0, "{} is not drawn", c.glyph);
            // The box of the drawing, scaled and moved as the component is.
            let ink = c.affine().transform_rect_bbox(glyphcraft_geom::Shape::bounding_box(&font.outline(&c.glyph, &layer.master).unwrap()));
            (c.glyph.to_string(), c.scale_strokes(), [ink.x0, ink.y0, ink.x1, ink.y1])
        })
        .collect()
}

#[test]
fn a_grove_is_built_of_two_trees_and_a_reviewed_one_stays() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.addGlyphs", json!({"text": "uni6728 uni6728.left uni6797 uni68EE"}));
    for tree in ["uni6728", "uni6728.left"] {
        run(&mut s, "path.addPath", json!({"glyph": tree, "nodes": rect(80.0, -60.0, 920.0, 820.0)}));
    }
    let before = s.font().unwrap().clone();
    let out = run(&mut s, "glyph.createComposite", json!({"glyphs": ["uni6797", "uni68EE"]}));
    assert_eq!(out["notComposed"], json!([]), "{out}");
    let grove = components(&s, "uni6797");
    assert_eq!(grove.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["uni6728.left", "uni6728"]);
    let em = f64::from(s.font().unwrap().units_per_em);
    for (name, share, [x0, y0, x1, y1]) in &grove {
        assert_eq!(*share, 30.0, "{name}");
        assert!(*x0 >= 0.0 && *x1 <= em && *y0 >= -0.2 * em && *y1 <= em, "{name}: {x0} {y0} {x1} {y1}");
    }
    assert!(grove[0].2[0] < grove[1].2[0] && grove[0].2[2] < grove[1].2[2]);
    assert_eq!(s.font().unwrap().glyph("uni6797").unwrap().info.review(), Some(Review::ToReview));
    // One undo takes back every character.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyphs.len(), before.glyphs.len());
    assert!(["uni6797", "uni68EE"].iter().all(|name| s.font().unwrap().glyph(name).unwrap().layers[0].shapes.is_empty()));
    run(&mut s, "edit.redo", json!({}));

    s.edit("reviewed", |f| {
        f.glyph_mut("uni6797")?.info.set_review(Some(Review::Reviewed));
        Ok(())
    })
    .unwrap();
    let reviewed = s.font().unwrap().glyph("uni6797").unwrap().clone();
    let out = run(&mut s, "glyph.createComposite", json!({"glyphs": ["uni6797", "uni68EE"]}));
    assert_eq!(out["kept"], json!(["uni6797"]), "{out}");
    assert_eq!(s.font().unwrap().glyph("uni6797").unwrap(), &reviewed);
}
