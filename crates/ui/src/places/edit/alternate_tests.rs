//! Make Alternate in the window: the form shows in the place of its letter, the set that would hide it goes off in that line, and
//! undo and redo change the line too.

use std::sync::Arc;

use craft::host::{Host, ManualJobs};
use craft::ui::testing::Frames;
use serde_json::{Value, json};

use super::texts::RECORD;
use crate::app::{APP, GlyphCraftApp};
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
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "o/n.ss01 h", "size": 60.0}]}})).unwrap();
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

/// Edit over "hno" in an app that builds fonts beside the window, as on the desktop.
fn beside_the_window() -> (TestApp, Arc<ManualJobs>) {
    let mut s = font();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "hno", "size": 60.0}]}})).unwrap();
    let jobs = Arc::new(ManualJobs::new());
    let i18n = crate::app::tongue::only(Vec::new());
    let host = Host::builder(APP).jobs(Arc::<ManualJobs>::clone(&jobs)).i18n(Arc::new(i18n)).lang(craft::i18n::Lang::EN).build();
    let mut t = TestApp::over(Frames::new(), GlyphCraftApp::with_edit_tab(s, Arc::new(host)));
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    built(&mut t, &jobs);
    go(&mut t, json!({"place": "edit", "glyph": "h", "fit": false}));
    built(&mut t, &jobs);
    (t, jobs)
}

/// Lets the builds that wait, and those they lead to, finish.
fn built(t: &mut TestApp, jobs: &ManualJobs) {
    for _ in 0..6 {
        t.frames(2);
        jobs.run_all();
    }
    t.frames(4);
}

/// The font with the new glyph comes some passes after the command.
#[test]
fn the_form_waits_for_the_font_that_has_it() {
    let (mut t, jobs) = beside_the_window();
    make(&mut t);
    assert_eq!(line(&t).1, ["ss01"], "it is not given up while the font is built");
    built(&mut t, &jobs);
    assert_eq!((held(&t).as_str(), line(&t)), ("h.ss01", ("hno".to_string(), vec!["ss01".to_string()])), "{}", t.app.status);
    chord(&mut t, "z");
    built(&mut t, &jobs);
    assert_eq!((held(&t).as_str(), line(&t).1.len()), ("h", 0));
}

/// The rule of the set stands before calt, which makes the h of an n: the set never meets an h there. The line stays as it was,
/// and Edit goes to the form.
#[test]
fn where_the_letter_does_not_become_the_form_edit_goes_to_it() {
    let mut s = font();
    for (tag, code) in [("ss01", "sub o by H;"), ("calt", "sub n by h;")] {
        s.execute("font.features.addFeature", &json!({"tag": tag, "code": code})).unwrap();
    }
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "non", "size": 60.0}]}})).unwrap();
    let mut t = TestApp::with(s);
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": "h", "fit": false}));
    t.frames(4);
    assert_eq!(held(&t), "h");
    make(&mut t);
    assert_eq!(held(&t), "h.ss01", "{}", t.app.status);
    assert!(line(&t).1.is_empty(), "the set stays off");
}
