//! The number fields of the places, set by an agent that listed them once (`ui.set {element, value}`). A field that is open
//! for typing shows another element than at rest and keeps its id; the Tab that ends one opens the next.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use serde_json::{Value, json};

use super::testing::{font, go, started};
use crate::testing::native::NativeApp;

/// The field for a number called `name` in `all`, at rest or open for typing, in the main window or in another one.
fn number(all: &Value, name: &str, main: bool) -> Value {
    let is = |e: &&Value| e["label"] == name && (e["role"] == "spinButton" || e["role"] == "textInput") && (e["window"] == "main") == main;
    all["elements"].as_array().unwrap().iter().find(is).unwrap_or_else(|| panic!("no number `{name}` in {all}")).clone()
}

#[test]
fn numbers_side_by_side_are_set_by_the_ids_they_had_at_first() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    let list = json!({"limit": 2000});
    let all = t.ok("ui.elements", list.clone());
    let [size, lead] = ["Size", "Line spacing"].map(|name| number(&all, name, true));
    t.ok("ui.set", json!({"element": size["id"], "value": 21}));
    t.frames(4);
    let all = t.ok("ui.elements", list.clone());
    assert_eq!(number(&all, "Size", true)["value"], "21");
    let open = number(&all, "Line spacing", true);
    assert_eq!((&open["role"], &open["focused"], &open["id"]), (&json!("textInput"), &json!(true), &lead["id"]), "Tab opened it");

    t.ok("ui.set", json!({"element": lead["id"], "value": "150"}));
    t.frames(4);
    let all = t.ok("ui.elements", list);
    for (name, was, value) in [("Size", &size, "21"), ("Line spacing", &lead, "150")] {
        let now = number(&all, name, true);
        assert_eq!((&now["role"], &now["value"], &now["id"]), (&json!("spinButton"), &json!(value), &was["id"]), "{name}");
    }
}

#[test]
fn the_number_beside_a_slider_is_set_again_and_again() {
    let mut t = started();
    go(&mut t, json!({"place": "glyphs"}));
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let id = number(&all, "Glyph size", true)["id"].clone();
    for value in ["60", "90"] {
        t.ok("ui.set", json!({"element": id, "value": value}));
        t.frames(4);
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        assert_eq!(number(&all, "Glyph size", true)["value"], value);
    }
}

/// Font Info is a window of the system, with lists of its own. Its fields show no number where the masters differ.
#[test]
fn numbers_that_differ_are_set_in_a_window_beside_the_font() {
    let mut t = NativeApp::places();
    t.app.session = font();
    for (name, value) in [("hheaAscender", 910), ("hheaDescender", -210)] {
        let params = json!({"scope": "master", "targets": ["m02"], "name": name, "value": value, "addMissing": true});
        t.app.session.execute("font.customParameters.set", &params).unwrap();
    }
    t.frames(3);
    t.ok("engine.execute", json!({"command": "font.info", "params": {"page": "lines"}}));
    t.frames(6);
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let fields = ["Ascender", "Descender"].map(|name| number(&all, name, false));
    for (field, value) in fields.iter().zip([930, -240]) {
        assert_eq!(field["value"], "", "the masters differ: {field}");
        t.ok("ui.set", json!({"element": field["id"], "value": value}));
        t.frames(4);
    }
    let lines = |name: &str| t.app.session.font().unwrap().masters.iter().map(|m| format!("{:?}", m.params.get(name))).collect::<Vec<_>>();
    for (name, value) in [("hheaAscender", "930"), ("hheaDescender", "-240")] {
        assert!(lines(name).iter().all(|now| now.contains(value)), "{name}: {:?}", lines(name));
    }
}
