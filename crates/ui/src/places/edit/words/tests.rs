//! The panel Text as a person uses it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use egui::vec2;
use serde_json::{Value, json};

use super::unfinished;
use crate::places::testing::{chord, element, enter, go, kept, press, started};
use crate::testing::TestApp;

const FIELD: &str = "Text or /glyph name";

/// Edit at `glyph` with the panel open, in a window high enough for all of it.
fn panel(glyph: &str) -> TestApp {
    let mut t = started();
    t.frames.screen(vec2(1440.0, 2400.0));
    t.app.session.execute("glyph.newGlyph", &json!({"name": "n.alt"})).unwrap();
    go(&mut t, json!({"place": "edit", "glyph": glyph}));
    holds(&mut t, glyph, "in Edit");
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.text", "show": true}}));
    holds(&mut t, glyph, "when the panel was asked for");
    t.frames(6);
    holds(&mut t, glyph, "with the panel open");
    t
}

fn holds(t: &mut TestApp, glyph: &str, when: &str) {
    let texts = texts(t);
    let places = t.app.places.as_ref().unwrap();
    assert_eq!(&*places.glyph_of(&t.app.view.state, false), glyph, "held {when}; texts {texts}, the old window at {:?}", t.app.view.tab().glyph);
}

fn state(t: &mut TestApp) -> Value {
    t.ok("ui.inspect", json!({}))["places"]["window"]["first"]["states"]["edit"].clone()
}

/// The texts on the canvas, with the offered one.
fn texts(t: &mut TestApp) -> String {
    state(t)["texts"].to_string()
}

/// Presses the control called exactly `name`.
fn press_only(t: &mut TestApp, name: &str) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let found = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == name);
    let id = found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Enter adds a line with what the field has, and the beginning of a name takes the first letter called so.
#[test]
fn a_text_and_a_name_from_the_field_go_to_the_canvas() {
    let mut t = panel("n");
    enter(&mut t, FIELD, "hoho");
    assert!(texts(&mut t).contains("hoho"));

    let mut t = panel("n");
    enter(&mut t, FIELD, "/n.a");
    assert!(texts(&mut t).contains("/n.alt "));
}

/// The held letter stands for the placeholder of a sample, and stays held.
#[test]
fn a_sample_shows_the_held_letter() {
    let mut t = panel("h");
    press_only(&mut t, "Texts");
    press_only(&mut t, "Sample texts");
    press(&mut t, "nnhnn oohoo");
    assert_eq!(&*t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false), "h");
    assert!(texts(&mut t).contains("nnhnn oohoo"));
}

/// A text is kept on this computer. One the font has stands with it, and deleting that is an undo step.
#[test]
fn a_text_is_kept_and_deleted() {
    let mut t = panel("n");
    t.ok("engine.execute", json!({"command": "font.record.set", "params": {"name": super::RECORD, "value": {"1": "nono"}}}));
    let id = element(&mut t, FIELD);
    t.ok("ui.click", json!({"element": id}));
    t.ok("ui.text", json!({"text": "hoho"}));
    t.frames(3);
    press_only(&mut t, "Add to My Texts");
    assert_eq!(state(&mut t)["textPanel"]["own"], json!(["hoho"]));
    press_only(&mut t, "nono");
    assert!(texts(&mut t).contains("nono"), "a press adds a line");
    press_only(&mut t, "Delete Text");
    assert_eq!(kept(&t, super::RECORD), Value::Null);
    chord(&mut t, "z");
    assert_eq!(kept(&t, super::RECORD), json!({"1": "nono"}));
}

/// Every line of a file is a text, but for those that are there.
#[test]
fn a_file_brings_a_text_for_each_line() {
    let mut t = panel("n");
    let path = std::env::temp_dir().join(format!("glyphcraft-texts-{}.txt", std::process::id()));
    std::fs::write(&path, "hoho\n\n nono \r\nhoho\n").unwrap();
    go(&mut t, json!({"place": "edit", "importTexts": path.to_string_lossy()}));
    std::fs::remove_file(&path).unwrap();
    assert_eq!(state(&mut t)["textPanel"]["own"], json!(["hoho", "nono"]));
}

#[test]
fn a_name_is_open_until_its_space() {
    assert_eq!(["ab", "a/", "a/b.s", "/a b", "/a /c"].map(unfinished), [None, Some(""), Some("b.s"), None, Some("c")]);
}
