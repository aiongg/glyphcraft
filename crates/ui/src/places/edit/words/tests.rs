//! The panel Text as a person uses it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use egui::vec2;
use serde_json::{Value, json};

use super::{joined, unfinished};
use crate::places::testing::{chord, enter, go, keep, kept, press, started};
use crate::testing::TestApp;

const FIELD: &str = "Text or /name";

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
    assert_eq!(&*places.first.focus.glyph, glyph, "held {when}; texts {texts}, the old window at {:?}", t.app.view.glyph);
}

fn state(t: &mut TestApp) -> Value {
    t.ok("ui.inspect", json!({}))["places"]["window"]["first"]["states"]["edit"].clone()
}

/// The person's texts on the canvas, without the one in the strip.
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

/// Enter offers what the field has, and the beginning of a name takes the first letter called so.
#[test]
fn a_text_and_a_name_from_the_field_go_to_the_canvas() {
    let mut t = panel("n");
    let before = texts(&mut t);
    enter(&mut t, FIELD, "hoho");
    assert_eq!(texts(&mut t), before, "the person's texts stay");
    press_only(&mut t, "Keep");
    assert!(texts(&mut t).contains("hoho"));

    let mut t = panel("n");
    enter(&mut t, FIELD, "/n.a");
    press_only(&mut t, "Keep");
    assert!(texts(&mut t).contains("/n.alt "));
}

/// The held letter stands for the placeholder of a sample, and stays held.
#[test]
fn a_sample_shows_the_held_letter() {
    let mut t = panel("h");
    press(&mut t, "nnhnn oohoo");
    assert_eq!(&*t.app.places.as_ref().unwrap().first.focus.glyph, "h");
    press_only(&mut t, "Keep");
    assert!(texts(&mut t).contains("nnhnn oohoo"));
}

/// A text is kept on the computer, or in the font, where it is an undo step.
#[test]
fn a_text_is_kept_on_the_computer_or_in_the_font() {
    let mut t = panel("n");
    enter(&mut t, FIELD, "hoho");
    press_only(&mut t, "Keep this text");
    assert_eq!(state(&mut t)["textPanel"]["own"], json!(["hoho"]));
    assert_eq!(kept(&t, super::RECORD), Value::Null);

    keep(&mut t, "Kept in this font");
    enter(&mut t, FIELD, "nono");
    press_only(&mut t, "Keep this text");
    assert_eq!(kept(&t, super::RECORD), json!({"1": "nono"}));
    chord(&mut t, "z");
    assert_eq!(kept(&t, super::RECORD), Value::Null);
}

#[test]
fn a_name_is_open_until_its_space_and_words_share_a_row() {
    assert_eq!(["ab", "a/", "a/b.s", "/a b", "/a /c"].map(unfinished), [None, Some(""), Some("b.s"), None, Some("c")]);
    let words: Vec<String> = ["ten letter", "and ten more", "next"].map(String::from).to_vec();
    assert_eq!(joined(&words), ["ten letter and ten more", "next"]);
}
