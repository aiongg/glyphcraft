//! Glyphs put into a background as components: where they stand, and that an export never sees them.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Shape;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The bytes of a TTF of the font as it is.
fn export(s: &mut Session, name: &str) -> Vec<u8> {
    let out = std::env::temp_dir().join(format!("glyphcraft-background-{name}-{}.ttf", std::process::id()));
    run(s, "font.compile", json!({ "formats": ["ttf"], "destination": out, "timestamp": 0 }));
    let bytes = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    bytes
}

fn shapes(s: &Session, glyph: &str, behind: bool) -> Vec<Shape> {
    let layer = &s.font().unwrap().glyph(glyph).unwrap().layers[0];
    if behind { layer.info.background.as_ref().map(|b| b.shapes.clone()).unwrap_or_default() } else { layer.shapes.clone() }
}

fn session() -> Session {
    let mut s = Session::with_document();
    for name in ["n", "o"] {
        run(&mut s, "path.addPath", json!({ "glyph": name, "nodes": rect(50.0, 0.0, 450.0, 500.0) }));
    }
    s
}

#[test]
fn components_in_a_background_leave_the_export_as_it_is() {
    let mut s = session();
    // A glyph that only a background uses.
    run(&mut s, "glyph.newGlyph", json!({ "name": "only.behind" }));
    run(&mut s, "path.addPath", json!({ "glyph": "only.behind", "nodes": rect(0.0, 0.0, 100.0, 100.0) }));
    let without = export(&mut s, "without");
    run(&mut s, "glyph.addComponent", json!({ "glyph": "n", "side": "background", "components": ["o", "only.behind"] }));
    assert_eq!(shapes(&s, "n", true).len(), 2);
    assert_eq!(export(&mut s, "with"), without);
}

#[test]
fn a_background_takes_glyphs_side_by_side_and_itself_as_paths() {
    let mut s = session();
    let front = shapes(&s, "n", false);
    let width = s.font().unwrap().glyph("o").unwrap().layers[0].width;
    let reply = run(&mut s, "glyph.addComponent", json!({ "glyph": "n", "side": "background", "components": ["o", "n"] }));
    assert_eq!(shapes(&s, "n", false), front);
    let behind = shapes(&s, "n", true);
    assert!(matches!(&behind[0], Shape::Component(c) if c.glyph == "o"));
    let Shape::Path(path) = &behind[1] else { panic!("n in the background of n goes in as paths") };
    assert_eq!(path.nodes[0].x, 50.0 + width);
    assert_eq!(reply["shapes"], json!([0, 1]));
    // Decompose in the background leaves the front alone.
    run(&mut s, "component.decompose", json!({ "glyph": "n", "side": "background", "components": [0] }));
    assert_eq!(shapes(&s, "n", false), front);
    assert!(shapes(&s, "n", true).iter().all(|shape| matches!(shape, Shape::Path(_))));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert!(shapes(&s, "n", true).is_empty());
}
