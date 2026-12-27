//! The TrueType Instructor's view state and the interpolation axis in the session (H11.view.2): the commands that set
//! them, the queries and commands that take their defaults from them, their events, and what they leave alone.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::hinting::{Direction, tt_instructions};
use glyphcraft_engine::model::{Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn instructor(s: &mut Session) -> Value {
    s.query("view.getDisplayOptions", &json!({})).unwrap()["instructor"].clone()
}

/// `I` with two rectangles.
fn drawn() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)), Shape::Path(Path::rect(300.0, 0.0, 400.0, 700.0))];
        Ok(())
    })
    .unwrap();
    s
}

fn directions(s: &Session) -> Vec<Direction> {
    let layer = s.font().unwrap().glyph("I").unwrap().layer("m01").unwrap();
    tt_instructions(layer).unwrap().into_iter().map(|(_, t)| t.direction).collect()
}

#[test]
fn new_instructions_take_the_direction_unless_one_is_given() {
    let mut s = drawn();
    run(&mut s, "hint.tt.toggleDirection", json!({}));
    run(&mut s, "hint.tt.snapPoint", json!({"glyph": "I", "nodes": [[0, 0]]}));
    run(&mut s, "hint.tt.snapPoint", json!({"glyph": "I", "nodes": [[0, 1]], "direction": "vertical"}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(directions(&s), [Direction::Horizontal]);
    assert_eq!(instructor(&mut s)["direction"], "horizontal", "undo leaves the view state");
    assert!(s.execute("hint.tt.toggleDirection", &json!({"direction": "diagonal"})).is_err());
}
