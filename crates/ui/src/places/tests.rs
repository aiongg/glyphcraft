//! Behaviour of the window with places, driven the way a person or an agent does: keys, the pointer, requests.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Axis, Instance, Layer};
use serde_json::{Value, json};

use super::*;
use crate::testing::TestApp;

/// n, o, h and an n with a part, drawn at Light and Bold on a weight axis; h follows the left side of n. The sides
/// differ from letter to letter and from weight to weight.
fn font() -> Session {
    let mut s = Session::with_document();
    for (name, code, x, width) in [("n", "006E", 50, 400), ("o", "006F", 40, 420), ("h", "0068", 50, 390), ("H", "0048", 80, 500)] {
        s.execute("path.addRectangle", &json!({"glyph": name, "x": x, "y": 0, "width": width, "height": 500})).unwrap();
        s.execute("glyph.setUnicodes", &json!({"glyphs": [name], "unicodes": [code]})).unwrap();
        s.execute("spacing.setWidth", &json!({"glyphs": [name], "value": x + width + 30})).unwrap();
    }
    s.edit("a second weight", |font| {
        Arc::make_mut(&mut font.axes).push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        Arc::make_mut(&mut font.instances).push(Instance { name: "Medium".into(), location: vec![500.0], ..Instance::default() });
        let mut bold = font.default_master()?.clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        bold.location = vec![900.0];
        let masters = Arc::make_mut(&mut font.masters);
        if let Some(light) = masters.first_mut() {
            light.location = vec![100.0];
        }
        masters.push(bold);
        let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
        for name in names {
            let mut g = font.glyph_mut(&name)?;
            let mut layer = g.layers.first().cloned().unwrap_or_else(|| Layer::new("m02", 500.0));
            layer.id = "m02".into();
            layer.master = "m02".into();
            layer.width += 60.0;
            g.layers.push(layer);
        }
        Ok(())
    })
    .unwrap();
    for master in masters(&s) {
        s.execute("spacing.setLeftSidebearing", &json!({"glyphs": ["h"], "layer": master, "value": "=n"})).unwrap();
    }
    s
}

fn masters(s: &Session) -> Vec<String> {
    s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect()
}

/// The window with places over [`font`], in Space at n.
fn window() -> TestApp {
    let mut t = TestApp::with(font());
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    go(&mut t, json!({"place": "space", "glyph": "n"}));
    t
}

fn go(t: &mut TestApp, params: Value) {
    t.ok("engine.execute", json!({"command": "places.go", "params": params}));
    t.frames(3);
}

fn key(t: &mut TestApp, key: &str, mods: Value) {
    let mut params = mods;
    params["key"] = json!(key);
    t.ok("ui.key", params);
    t.frames(2);
}

/// The left side and the width of a letter at a weight.
fn sides(t: &TestApp, glyph: &str, master: usize) -> (f64, f64) {
    let font = t.app.session.font().unwrap();
    let id = &font.masters[master].id;
    let glyph = font.glyph(glyph).unwrap();
    let box_ = craft::behavior::kurbo::Shape::bounding_box(&font.outline_of(glyph, id).unwrap());
    (box_.x0, glyph.layer(id).unwrap().width)
}

fn steps(t: &TestApp) -> usize {
    t.app.session.active().unwrap().history.undo.len()
}

#[test]
fn every_place_has_its_own_id_and_key() {
    for (i, a) in PLACES.iter().enumerate() {
        for b in PLACES.iter().skip(i + 1) {
            assert_ne!(a.id, b.id);
            assert!(a.key.is_none() || a.key != b.key, "{} and {}", a.id, b.id);
        }
        assert!(def(a.id).is_some());
    }
}

#[test]
fn a_run_of_arrows_moves_the_side_and_its_followers_as_one_step() {
    let mut t = window();
    let (n, h, before) = (sides(&t, "n", 0), sides(&t, "h", 0), steps(&t));
    let bold = sides(&t, "n", 1);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({"shift": true}));
    key(&mut t, "Tab", json!({}));
    // One unit, then five: the left side moves out, so the room and the width grow by six.
    assert_eq!(sides(&t, "n", 0), (n.0 + 6.0, n.1 + 6.0));
    assert_eq!(sides(&t, "h", 0), (h.0 + 6.0, h.1 + 6.0), "h follows n");
    assert_eq!(sides(&t, "n", 1), bold, "the other weight stays");
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert_eq!((sides(&t, "n", 0), sides(&t, "h", 0)), (n, h));
}

#[test]
fn undo_during_a_run_of_arrows_takes_that_run_back() {
    let mut t = window();
    let (n, before) = (sides(&t, "n", 0), steps(&t));
    key(&mut t, "ArrowLeft", json!({}));
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert_eq!((sides(&t, "n", 0), steps(&t)), (n, before));
}

#[test]
fn a_weight_between_the_drawings_moves_every_drawing_it_is_made_of() {
    let mut t = window();
    let (light, bold) = (sides(&t, "n", 0), sides(&t, "n", 1));
    go(&mut t, json!({"place": "space", "glyph": "n", "weight": 1}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Tab", json!({}));
    assert_eq!(sides(&t, "n", 0).0, light.0 + 1.0);
    assert_eq!(sides(&t, "n", 1).0, bold.0 + 1.0);
}

/// The first element whose name starts with `name`.
fn element(t: &mut TestApp, name: &str) -> String {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let found = all["elements"].as_array().unwrap().iter().find(|e| e["label"].as_str().is_some_and(|n| n.starts_with(name)));
    found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].as_str().unwrap().to_string()
}

#[test]
fn a_typed_number_sets_the_side_and_a_typed_letter_is_followed() {
    let mut t = window();
    let id = element(&mut t, "Left side 50");
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "70"}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "h", 0).0), (70.0, 70.0));

    let id = element(&mut t, "Left side 70");
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "= o + 5"}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "h", 0).0), (45.0, 45.0), "n follows o, and h goes on following n");
}

#[test]
fn an_open_change_shows_in_both_places_and_is_one_step() {
    let mut t = window();
    go(&mut t, json!({"place": "space", "second": true}));
    let before = steps(&t);
    assert_eq!(t.app.places.as_ref().unwrap().second.as_ref().unwrap().focus.glyph.as_ref(), "n");
    key(&mut t, "ArrowLeft", json!({}));
    let shown = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        let doc = std::rc::Rc::clone(places.doc.as_ref().unwrap());
        shared::store::View { doc, weight: 0, store: std::rc::Rc::clone(&places.store) }.get("n").left()
    };
    assert_eq!(shown(&t), 51.0, "the open change is what every place draws");
    key(&mut t, "Tab", json!({}));
    assert_eq!((shown(&t), steps(&t)), (51.0, before + 1));
}

#[test]
fn a_font_with_one_drawing_has_no_place_for_weights() {
    let ids = |t: &TestApp| t.app.places.as_ref().unwrap().shown().map(|d| d.id).collect::<Vec<_>>();
    assert!(ids(&window()).contains(&"weights"));
    let mut t = TestApp::new();
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    assert!(!ids(&t).contains(&"weights"));
}

#[test]
fn an_arrangement_is_kept_under_a_name_and_comes_back() {
    let mut t = window();
    go(&mut t, json!({"place": "draw", "second": true}));
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"saveAs": "Two"}}));
    let two = t.ok("ui.inspect", json!({}))["places"]["window"].clone();
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"window": {}}}));
    t.frames(2);
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["second"], Value::Null);
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"name": "Two"}}));
    t.frames(2);
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["window"], two);
}
