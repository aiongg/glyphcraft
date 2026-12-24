//! What tests of places share: a small font, the window over it, and the ways to act. A test of one place stands in that
//! place's folder (`space/tests.rs` is the example).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Axis, Font, Instance, Layer};
use serde_json::{Value, json};

use crate::testing::TestApp;

/// n, o, h and an n with a part, drawn at Light and Bold on a weight axis; h follows the left side of n. The sides
/// differ from letter to letter and from weight to weight.
pub fn font() -> Session {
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

/// A font whose letters are the characters `drawn`, each a box, and `empty`, each with nothing in it.
pub fn font_of(drawn: &[u32], empty: &[u32]) -> Session {
    let shapes = font().font().unwrap().glyph("n").unwrap().layers[0].shapes.clone();
    let mut font = Font::new("Test");
    font.glyphs = Default::default();
    for (i, code) in drawn.iter().chain(empty).enumerate() {
        let name = if *code > 0xFFFF { format!("u{code:X}") } else { format!("uni{code:04X}") };
        font.add_glyph(&name, vec![*code], 500.0).unwrap();
        if i < drawn.len() {
            font.glyph_mut(&name).unwrap().layers[0].shapes = shapes.clone();
        }
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

/// The characters of a language, by its script and id: `thai/th`.
pub fn characters(key: &str) -> Vec<u32> {
    let sets = glyphcraft_engine::glyph_data::language_sets().unwrap();
    let set = sets.iter().find(|l| format!("{}/{}", l.script, l.id) == key).unwrap_or_else(|| panic!("no language {key}"));
    set.characters.iter().copied().filter(|c| char::from_u32(*c).is_some_and(|c| !c.is_whitespace() && !c.is_control())).collect()
}

pub fn masters(s: &Session) -> Vec<String> {
    s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect()
}

/// The window as `glyphcraft --new-window` opens it, over [`font`], in Space at n: no tab of the old window is open.
pub fn started() -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = font();
    t.frames(2);
    go(&mut t, json!({"place": "space", "glyph": "n"}));
    t
}

/// The window with places over [`font`], in Space at n, with a tab of the old window open behind it.
pub fn window() -> TestApp {
    let mut t = TestApp::with(font());
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    go(&mut t, json!({"place": "space", "glyph": "n"}));
    t
}

pub fn go(t: &mut TestApp, params: Value) {
    t.ok("engine.execute", json!({"command": "places.go", "params": params}));
    t.frames(3);
}

pub fn key(t: &mut TestApp, key: &str, mods: Value) {
    let mut params = mods;
    params["key"] = json!(key);
    t.ok("ui.key", params);
    t.frames(2);
}

/// The left side and the width of a letter at a weight.
pub fn sides(t: &TestApp, glyph: &str, master: usize) -> (f64, f64) {
    let font = t.app.session.font().unwrap();
    let id = &font.masters[master].id;
    let glyph = font.glyph(glyph).unwrap();
    let box_ = craft::behavior::kurbo::Shape::bounding_box(&font.outline_of(glyph, id).unwrap());
    (box_.x0, glyph.layer(id).unwrap().width)
}

pub fn steps(t: &TestApp) -> usize {
    t.app.session.active().unwrap().history.undo.len()
}

/// Presses a key with Cmd (Ctrl), as [`key`].
pub fn chord(t: &mut TestApp, name: &str) {
    key(t, name, json!({"cmd": true}));
}

/// Types into the field whose name starts with `field`, after a click on it, and enters it.
pub fn enter(t: &mut TestApp, field: &str, text: &str) {
    let id = element(t, field);
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
}

/// What the window says over its bottom line.
pub fn said(t: &mut TestApp) -> Value {
    t.ok("ui.inspect", json!({}))["places"]["said"].clone()
}

/// The first element whose name starts with `name`.
pub fn element(t: &mut TestApp, name: &str) -> String {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let found = all["elements"].as_array().unwrap().iter().find(|e| e["label"].as_str().is_some_and(|n| n.starts_with(name)));
    found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].as_str().unwrap().to_string()
}

/// Presses the first control whose name starts with `name`.
pub fn press(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Picks where a set or a text is kept, in the choice that stands furthest to the left: `In this font` or
/// `On this computer`.
pub fn keep(t: &mut TestApp, shelf: &str) {
    let all = t.ok("ui.elements", json!({"limit": 5000}));
    let mut choices: Vec<&Value> = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Kept").collect();
    choices.sort_by(|a, b| a["rect"][0].as_f64().unwrap().total_cmp(&b["rect"][0].as_f64().unwrap()));
    let id = choices.first().unwrap_or_else(|| panic!("nothing to choose in {all}"))["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    press(t, shelf);
}

/// What the font keeps under `name` in its record; `null` when nothing.
pub fn kept(t: &TestApp, name: &str) -> Value {
    glyphcraft_engine::font_record::get(t.app.session.font().unwrap(), name).map_or(Value::Null, |(_, value)| value)
}
