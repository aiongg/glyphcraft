//! The Layers panel, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_engine::imagery::{Rgba8, to_png};
use serde_json::json;

use super::Layers;
use crate::places::testing::{chord, enter, found, go, press, started, steps};
use crate::testing::TestApp;

fn at_n() -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t
}

fn drawings(t: &TestApp) -> usize {
    t.app.session.font().unwrap().glyph("n").unwrap().layers.len()
}

fn sketched(t: &TestApp) -> usize {
    let font = t.app.session.font().unwrap();
    let layer = font.glyph("n").unwrap().layer(&font.masters[0].id).unwrap();
    layer.info.background.as_ref().map_or(0, |b| b.shapes.len())
}

/// How many rows and letters are called `name`.
fn named(t: &mut TestApp, name: &str) -> usize {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name).count()
}

#[test]
fn a_version_is_kept_in_every_weight_as_one_step() {
    let mut t = at_n();
    let (before, done) = (drawings(&t), steps(&t));
    press(&mut t, "Keep version");
    assert_eq!((drawings(&t), steps(&t)), (before + 2, done + 1));
    chord(&mut t, "z");
    assert_eq!(drawings(&t), before);
}

#[test]
fn the_drawing_goes_into_the_sketch_and_the_sketch_is_emptied() {
    let mut t = at_n();
    press(&mut t, "Copy to background");
    assert_eq!(sketched(&t), 1);
    press(&mut t, "Empty background");
    assert_eq!(sketched(&t), 0);
    chord(&mut t, "z");
    assert_eq!(sketched(&t), 1);
}

#[test]
fn a_color_layer_is_added_in_one_step_and_leaves_the_drawing() {
    let mut t = at_n();
    let (before, done) = (drawings(&t), steps(&t));
    press(&mut t, "New layer");
    press(&mut t, "Add color layer");
    let font = t.app.session.font().unwrap();
    let glyph = font.glyph("n").unwrap();
    assert_eq!((glyph.layers.len(), steps(&t)), (before + 2, done + 1), "one in each weight");
    assert_eq!(glyph.layers.iter().filter(|l| l.info.attrs.color_palette.is_some()).count(), 2);
    assert!(glyph.layer(&font.masters[0].id).unwrap().info.attrs.is_empty());
}

#[test]
fn letters_typed_behind_change_nothing_in_the_font_and_are_kept() {
    let mut t = at_n();
    let (done, listed) = (steps(&t), named(&mut t, "h"));
    enter(&mut t, "Add glyphs", "oh");
    assert_eq!(steps(&t), done);
    let saved = json!({"behind": [
        {"from": "here", "letter": "o", "on": true, "tint": 0, "edge": "stem"},
        {"from": "here", "letter": "h", "on": true, "tint": 1, "edge": "stem"},
    ]});
    let mut again = Layers::default();
    again.restore(&saved);
    assert_eq!(again.save(), saved);
    // They stay when one goes to the next letter.
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    assert!(named(&mut t, "h") > listed);
}

#[test]
fn a_lost_picture_is_said_only_at_its_own_letter() {
    let mut t = at_n();
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-lost-picture-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bytes = to_png(&Rgba8 { width: 4, height: 4, pixels: vec![0xff; 64] }).unwrap();
    for name in ["n", "o"] {
        let file = dir.join(format!("{name}.png"));
        std::fs::write(&file, &bytes).unwrap();
        let params = json!({"files": [file.to_string_lossy()], "glyphs": [name]});
        t.ok("engine.execute", json!({"command": "glyph.addImage", "params": params}));
    }
    std::fs::remove_file(dir.join("n.png")).unwrap();
    // The drawings of both letters have the same layer id, and the font stays as it is between them.
    for (letter, lost) in [("o", 0), ("n", 1), ("o", 0)] {
        go(&mut t, json!({"place": "edit", "glyph": letter}));
        assert_eq!(usize::from(found(&mut t, "File missing").is_some()), lost, "{letter}");
        assert_eq!(named(&mut t, "Trace to outlines"), 1 - lost, "{letter}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn what_is_kept_is_read_back_only_as_far_as_it_makes_sense() {
    let mut layers = Layers::default();
    layers.restore(&json!({"behind": [{"letter": "o"}, {"from": {"file": 3}}, {"from": "weights", "edge": "up"}]}));
    assert_eq!(layers.save(), json!({"behind": [{"from": "weights", "letter": null, "on": true, "tint": 0, "edge": "left"}]}));
}
