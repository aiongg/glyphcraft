//! The panel Layers, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_engine::cmd::is_drawing_layer;
use serde_json::json;

use super::special::version_name;
use super::{Layers, is_version, name_of};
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
    let versions: Vec<String> =
        t.app.session.font().unwrap().glyph("n").unwrap().layers.iter().filter(|l| is_version(l)).map(|l| name_of(l).to_string()).collect();
    let kept = versions.last().unwrap();
    assert_eq!(versions.iter().filter(|name| *name == kept).count(), 2, "one name in both masters: {versions:?}");
    assert!(kept.starts_with("Version ") && found(&mut t, kept).is_some(), "{kept} is listed under the drawing");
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

#[test]
fn versions_kept_in_one_minute_are_told_apart() {
    let mut names: Vec<String> = Vec::new();
    for when in [Some("22 Dec 14:05"), Some("22 Dec 14:05"), Some("22 Dec 14:05"), Some("22 Dec 14:06"), None, None] {
        let name = version_name("Version {when}", when, |name| names.iter().any(|n| n == name));
        names.push(name);
    }
    let told = ["Version 22 Dec 14:05", "Version 22 Dec 14:05 (2)", "Version 22 Dec 14:05 (3)", "Version 22 Dec 14:06", "Version 1", "Version 2"];
    assert_eq!(names, told);
}

#[test]
fn the_sign_of_a_component_row_lists_the_glyphs_that_use_the_base() {
    let mut t = at_n();
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "component": "o"}}));
    t.frames(4);
    let named = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "n").count()
    };
    let before = named(&mut t);
    press(&mut t, "Show Glyphs Using o");
    t.frames(4);
    assert!(named(&mut t) > before, "n is listed under the tree");
}
