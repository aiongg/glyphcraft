//! Make Alternate in the window: the form shows in the place of its letter, the set that would hide it goes off in that line, and
//! undo and redo change the line too.

use std::sync::Arc;

use craft::host::{Host, ManualJobs};
use craft::ui::testing::Frames;
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use super::texts::RECORD;
use crate::app::{APP, GlyphCraftApp};
use crate::places::testing::{chord, font, go, key, press, rect, steps};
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
    t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false).to_string()
}

/// How many texts Edit has.
fn texts(t: &TestApp) -> usize {
    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    state["texts"]["texts"].as_array().unwrap().len()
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

/// Properties keeps the chip on the letter while the form is off, in the same place, so that a second press there switches it on.
#[test]
fn properties_switches_the_form_off_and_on() {
    let mut t = at("hno");
    make(&mut t);
    let chip = rect(&mut t, "Stylistic Set 1").center();
    press(&mut t, "Stylistic Set 1");
    t.frames(4);
    assert_eq!((held(&t).as_str(), line(&t).1.len()), ("h", 0));
    assert!(rect(&mut t, "Stylistic Set 1").contains(chip), "the chip moved away");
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

/// Edit over `text`, at its letter h, in an app that builds fonts beside the window, as on the desktop.
fn beside_the_window(text: &str, mut s: Session) -> (TestApp, Arc<ManualJobs>) {
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": text, "size": 60.0}]}})).unwrap();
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

/// The font with the new glyph comes some passes after the command, and after redo. Until then Edit does not look for the glyph
/// elsewhere.
#[test]
fn the_form_waits_for_the_font_that_has_it() {
    let (mut t, jobs) = beside_the_window("hno", font());
    let before = texts(&t);
    make(&mut t);
    assert_eq!(line(&t).1, ["ss01"], "it is not given up while the font is built");
    built(&mut t, &jobs);
    assert_eq!((held(&t).as_str(), line(&t)), ("h.ss01", ("hno".to_string(), vec!["ss01".to_string()])), "{}", t.app.status);
    chord(&mut t, "z");
    built(&mut t, &jobs);
    assert_eq!((held(&t).as_str(), line(&t).1.len()), ("h", 0));
    key(&mut t, "z", json!({"cmd": true, "shift": true}));
    built(&mut t, &jobs);
    assert_eq!((held(&t).as_str(), line(&t)), ("h.ss01", ("hno".to_string(), vec!["ss01".to_string()])), "redo shows it in its line");
    assert_eq!(texts(&t), before, "and in no other");
}

/// Who goes on with another glyph before the font with the redone one is there stays with that.
#[test]
fn a_glyph_picked_while_a_redone_form_waits_stays() {
    let (mut t, jobs) = beside_the_window("hno", font());
    make(&mut t);
    built(&mut t, &jobs);
    chord(&mut t, "z");
    built(&mut t, &jobs);
    let before = texts(&t);
    key(&mut t, "z", json!({"cmd": true, "shift": true}));
    t.frames(4);
    press(&mut t, "o");
    assert_eq!((held(&t).as_str(), line(&t).0.as_str()), ("o", "ono"), "it takes the place of the held letter");
    built(&mut t, &jobs);
    assert_eq!((held(&t).as_str(), line(&t).0.as_str(), texts(&t)), ("o", "ono", before), "{}", t.app.status);
}

/// A font whose set 1 never meets an h in "non": its rule stands before calt, which makes the h of an n.
fn hidden() -> Session {
    let mut s = font();
    for (tag, code) in [("ss01", "sub o by H;"), ("calt", "sub n by h;")] {
        s.execute("font.features.addFeature", &json!({"tag": tag, "code": code})).unwrap();
    }
    s
}

/// The line stays as it was, and Edit goes to the form, once the font that has it is there. Whatever one does until then
/// changes nothing about that.
#[test]
fn where_the_letter_does_not_become_the_form_edit_goes_to_it() {
    let kern = |t: &mut TestApp| {
        t.ok("engine.execute", json!({"command": "kerning.setPair", "params": {"left": "n", "right": "o", "value": -30}}));
    };
    let twice = |t: &mut TestApp| {
        chord(t, "z");
        key(t, "z", json!({"cmd": true, "shift": true}));
    };
    #[allow(clippy::type_complexity)]
    let meanwhile: [(&str, &dyn Fn(&mut TestApp)); 3] = [("nothing", &|_| {}), ("another step", &kern), ("undo and redo", &twice)];
    for (what, act) in meanwhile {
        let (mut t, jobs) = beside_the_window("non", hidden());
        assert_eq!(held(&t), "h", "{what}");
        make(&mut t);
        assert_eq!(line(&t).1, ["ss01"], "{what}: it waits for the font");
        act(&mut t);
        built(&mut t, &jobs);
        assert_eq!(held(&t), "h.ss01", "{what}: {}", t.app.status);
        assert!(line(&t).1.is_empty(), "{what}: the set stays off");
    }
}
