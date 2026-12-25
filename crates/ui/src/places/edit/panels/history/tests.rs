//! The panel History as a person uses it, and what it says of a step.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Component, Shape};
use serde_json::{Value, json};

use super::Step;
use crate::places::kit::Icon;
use crate::places::shared::doc::Doc;
use crate::places::testing::{font, go, masters, started, steps};
use crate::testing::TestApp;

/// The lowest button called just `name`: the bar at the top has an Undo too.
fn press(t: &mut TestApp, name: &str) {
    let all = t.ok("ui.elements", json!({"role": "button", "limit": 2000}));
    let all = all["elements"].as_array().unwrap();
    let named = all.iter().filter(|e| e["label"] == name && e["enabled"] == true);
    let lowest = named.max_by(|a, b| a["rect"][1].as_f64().unwrap().total_cmp(&b["rect"][1].as_f64().unwrap()));
    let id = lowest.unwrap_or_else(|| panic!("no `{name}` in {all:?}"))["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
}

fn undone(t: &TestApp) -> usize {
    t.app.session.active().unwrap().history.redo.len()
}

#[test]
fn a_press_on_a_step_goes_there_and_clearing_keeps_the_font() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n", "tool": "select"}));
    run(&mut t, "edit.clearHistory", json!({}));
    // Three steps whose names tell them apart.
    run(&mut t, "spacing.setWidth", json!({"glyphs": ["n"], "value": 610}));
    run(&mut t, "path.addRectangle", json!({"glyph": "o", "x": 10, "y": 20, "width": 30, "height": 40}));
    run(&mut t, "glyph.setNote", json!({"glyphs": ["h"], "note": "look"}));
    let labels: Vec<Arc<str>> = t.app.session.active().unwrap().history.undo.iter().map(|step| Arc::clone(&step.label)).collect();
    let name = |nth: usize| crate::app::names::step(&labels[nth]).into_owned();
    run(&mut t, "window.togglePanel", json!({"panel": "edit.history", "show": true}));
    t.frames(4);

    press(&mut t, &name(0));
    assert_eq!((steps(&t), undone(&t)), (1, 2), "the step one pressed is the last one that stands");
    press(&mut t, "Open");
    assert_eq!((steps(&t), undone(&t)), (0, 3));
    press(&mut t, &name(1));
    assert_eq!((steps(&t), undone(&t)), (2, 1), "one that was undone comes back with those before it");
    press(&mut t, "Undo");
    assert_eq!((steps(&t), undone(&t)), (1, 2));
    press(&mut t, "Redo");
    assert_eq!((steps(&t), undone(&t)), (2, 1));

    let count = |t: &TestApp| t.app.session.font().unwrap().glyph("n").unwrap().layers.len();
    let drawings = count(&t);
    press(&mut t, "New Version");
    assert_eq!((count(&t), steps(&t)), (drawings + 2, 3), "a version in each of the two masters, in one step");
    let before = Arc::clone(&t.app.session.active().unwrap().font);
    press(&mut t, "Clear History");
    press(&mut t, "Cancel");
    assert_eq!((steps(&t), undone(&t)), (3, 0), "Cancel keeps every step");
    press(&mut t, "Clear History");
    press(&mut t, "Clear");
    assert_eq!((steps(&t), undone(&t)), (0, 0));
    assert!(Arc::ptr_eq(&t.app.session.active().unwrap().font, &before));
}

/// What the newest step of `s` shows.
fn newest(s: &mut Session) -> Step {
    let read = Doc::read(s, None).unwrap();
    let doc = s.active().unwrap();
    let step = doc.history.undo.last().unwrap();
    Step::of(&step.label, (&step.font, &doc.font), &read)
}

#[test]
fn a_step_shows_the_glyph_or_the_pair_it_changed() {
    let mut s = font();
    let names = |step: &Step| step.names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    s.edit("a glyph built of n", |font| {
        font.add_glyph("built", vec![], 500.0)?;
        let part = Shape::Component(Component::new("n", 0.0, 0.0));
        font.glyph_mut("built")?.layers.iter_mut().for_each(|layer| layer.shapes.push(part.clone()));
        Ok(())
    })
    .unwrap();
    s.edit("Set Width", |font| {
        for name in ["n", "built"] {
            font.glyph_mut(name)?.layers.iter_mut().for_each(|layer| layer.width += 10.0);
        }
        Ok(())
    })
    .unwrap();
    let step = newest(&mut s);
    assert_eq!((names(&step), step.count.as_str(), step.icon), (vec!["n".to_string()], "", Icon::SideLeft), "not what is built of n");
    s.execute("glyph.setNote", &json!({"glyphs": ["o", "h"], "note": "look"})).unwrap();
    let step = newest(&mut s);
    assert_eq!((names(&step), step.count.as_str()), (vec![], "2"));

    // The second of two pairs of n gets another value; its first side is the group of n.
    s.execute("kerning.setRightGroup", &json!({"glyphs": ["n"], "group": "stem"})).unwrap();
    let light = masters(&s)[0].clone();
    for (second, value) in [("h", -10.0), ("o", -20.0), ("o", -30.0)] {
        s.edit("kern", |font| {
            Arc::make_mut(&mut font.kerning).ltr.set(&light, "@MMK_L_stem", second, value);
            Ok(())
        })
        .unwrap();
    }
    let step = newest(&mut s);
    assert_eq!((names(&step), step.icon), (vec!["n".to_string(), "o".to_string()], Icon::Kerning));
}
