//! Make Alternate in the window: the form shows in the place of its letter, the set that would hide it goes off in that line, and
//! undo and redo change the line too.

use serde_json::{Value, json};

use super::texts::RECORD;
use crate::places::testing::{chord, font, go, key, press, steps};
use crate::testing::TestApp;

const MAKE: &str = "glyph.makeAlternate";

/// Edit over the letters n, o, h and H, at the first letter of `text`.
fn at(text: &str) -> TestApp {
    let mut s = font();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": text, "size": 60.0}]}})).unwrap();
    let mut t = TestApp::with(s);
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": text.chars().next().unwrap().to_string(), "fit": false}));
    t.frames(4);
    t
}

fn make(t: &mut TestApp) {
    t.ok("ui.menu.invoke", json!({"command": MAKE}));
    t.frames(6);
}

fn held(t: &TestApp) -> String {
    t.app.places.as_ref().unwrap().glyph_of(false).to_string()
}

/// The first text: its words and its features.
fn line(t: &TestApp) -> (String, Vec<String>) {
    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    let text = &state["texts"]["texts"][0];
    let features = text["features"].as_array().unwrap().iter().filter_map(Value::as_str).map(str::to_string).collect();
    (text["text"].as_str().unwrap().to_string(), features)
}

#[test]
fn the_form_shows_in_the_line_and_undo_gives_the_letter_back() {
    let mut t = at("hno");
    let before = steps(&t);
    make(&mut t);
    assert_eq!((held(&t).as_str(), steps(&t)), ("h.ss01", before + 1), "{}", t.app.status);
    assert_eq!(line(&t), ("hno".to_string(), vec!["ss01".to_string()]), "the words stay, the set goes on");
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!((held(&t).as_str(), line(&t).1.len()), ("h", 0));
    key(&mut t, "z", json!({"cmd": true, "shift": true}));
    t.frames(4);
    assert_eq!((held(&t).as_str(), line(&t).1), ("h.ss01", vec!["ss01".to_string()]), "redo shows it");
}

/// The first set changes the letter before the second one can.
#[test]
fn a_second_form_switches_off_the_set_that_hides_it() {
    let mut t = at("hno");
    make(&mut t);
    make(&mut t);
    assert_eq!((held(&t).as_str(), line(&t).1), ("h.ss02", vec!["ss02".to_string()]), "{}", t.app.status);
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!((held(&t).as_str(), line(&t).1), ("h.ss01", vec!["ss01".to_string()]), "undo brings the first one back");
}

/// Properties keeps the chip on the letter while the form is off.
#[test]
fn properties_switches_the_form_off_and_on() {
    let mut t = at("hno");
    make(&mut t);
    press(&mut t, "Stylistic Set 1");
    t.frames(4);
    assert_eq!((held(&t).as_str(), line(&t).1.len()), ("h", 0));
    press(&mut t, "Stylistic Set 1");
    t.frames(4);
    assert_eq!((held(&t).as_str(), line(&t).1), ("h.ss01", vec!["ss01".to_string()]));
}

/// A form that was put into the line by itself is no letter to the rule of the next one.
#[test]
fn a_form_in_the_line_gives_its_place_to_the_letter() {
    let mut s = font();
    s.execute(MAKE, &json!({"glyphs": ["n"]})).unwrap();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "o/n.ss01/h", "size": 60.0}]}})).unwrap();
    let mut t = TestApp::with(s);
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": "n.ss01", "fit": false}));
    t.frames(4);
    let before = line(&t);
    assert!(before.0.contains("n.ss01"), "{before:?}");
    make(&mut t);
    assert_eq!((held(&t).as_str(), line(&t)), ("n.ss02", ("onh".to_string(), vec!["ss02".to_string()])), "{}", t.app.status);
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!(line(&t), before);
}
