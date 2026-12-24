//! The panel Layers, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_engine::cmd::is_drawing_layer;
use serde_json::json;

use super::Layers;
use crate::places::testing::{chord, found, go, press, started, steps};
use crate::testing::TestApp;

fn at_n() -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t
}

fn drawings(t: &TestApp) -> usize {
    t.app.session.font().unwrap().glyph("n").unwrap().layers.len()
}

#[test]
fn a_new_version_is_kept_in_every_master_and_new_layer_adds_one_to_draw_on() {
    let mut t = at_n();
    let (before, done) = (drawings(&t), steps(&t));
    press(&mut t, "New Version");
    assert_eq!((drawings(&t), steps(&t)), (before + 2, done + 1));
    assert!(found(&mut t, "Version 1").is_some(), "it is listed under the drawing");
    press(&mut t, "New Layer");
    t.frames(6);
    let font = t.app.session.font().unwrap();
    let layer = font.glyph("n").unwrap().layers.iter().find(|l| is_drawing_layer(l)).unwrap();
    assert!(layer.shapes.is_empty());
    assert!(found(&mut t, "Layer 1").is_some() && found(&mut t, "Background").is_some());
    press(&mut t, "Delete Layer");
    chord(&mut t, "z");
    chord(&mut t, "z");
    chord(&mut t, "z");
    assert_eq!(drawings(&t), before);
}

#[test]
fn what_stands_behind_is_read_back_only_as_far_as_it_makes_sense() {
    let mut layers = Layers::default();
    layers.restore(&json!({"behind": [{"letter": "o"}, {"from": {"file": 3}}, {"from": {"style": "Bold"}, "edge": "up"}]}));
    let kept = json!({"behind": [{"from": {"style": "Bold"}, "letter": null, "on": true, "tint": 0, "edge": "left", "offset": 0.0, "fill": false, "opacity": 60.0, "group": null}]});
    assert_eq!(layers.save(), kept);
}
