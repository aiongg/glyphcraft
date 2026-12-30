//! The first thing on a layer the glyph does not have in that master yet.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Path, Shape};
use glyphcraft_testkit::snapshot;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// The layer comes with what is put on it, and goes with it in one Undo.
#[test]
fn the_first_thing_makes_the_layer_and_one_undo_takes_both() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyph_mut("A")?.layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        font.glyph_mut("B")?.layers.clear();
        Ok(())
    })
    .unwrap();
    let copied = run(&mut s, "edit.copy", json!({"glyph": "A", "shapes": [0]}))["json"].clone();
    let nodes = json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 50, "y": 200}]);
    let before = snapshot(&s);
    let first = [
        ("path.addPath", json!({"nodes": nodes})),
        ("edit.paste", json!({"json": copied})),
        ("glyph.addComponent", json!({"component": "A"})),
        ("anchor.add", json!({"name": "top", "x": 50, "y": 500})),
        ("guide.add", json!({"x": 100, "angle": 90})),
        ("annotation.add", json!({"type": "text", "position": [10, 20]})),
    ];
    for (command, mut params) in first {
        params["glyph"] = json!("B");
        params["layer"] = json!("m01");
        run(&mut s, command, params);
        let made = s.font().unwrap().glyph("B").unwrap().layers.iter().map(|layer| (layer.id.clone(), layer.width)).collect::<Vec<_>>();
        assert_eq!(made, [("m01".to_owned(), 600.0)], "{command}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(snapshot(&s), before, "{command}");
    }
}
