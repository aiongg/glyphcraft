//! Change, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::time::Duration;

use serde_json::{Value, json};

use crate::places::testing::{chord, element, enter, go, key, masters, rect, sides, started, steps, written};
use crate::testing::TestApp;

/// Change, with the ready change `ready` on n and o.
fn change(ready: &str) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "change", "ready": ready, "names": ["n", "o"]}));
    t
}

fn there(t: &mut TestApp, name: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    all["elements"].as_array().unwrap().iter().any(|e| e["label"].as_str().is_some_and(|n| n.starts_with(name)))
}

fn click(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
}

/// Presses the button called `button` and waits until the change is made; it is worked out on another thread.
fn press(t: &mut TestApp, button: &str) {
    click(t, button);
    for _ in 0..600 {
        if there(t, "Show them in Glyphs") {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
        t.frames(2);
    }
    element(t, "Show them in Glyphs");
}

fn width(t: &TestApp, glyph: &str, master: usize) -> f64 {
    sides(t, glyph, master).1
}

fn place(t: &mut TestApp) -> Value {
    t.ok("ui.inspect", json!({}))["places"]["first"]["place"].clone()
}

#[test]
fn several_letters_change_at_every_weight_as_one_step_and_not_before_the_button() {
    let mut t = change("sides");
    let (n, bold, h, before) = (width(&t, "n", 0), width(&t, "n", 1), width(&t, "H", 0), steps(&t));
    t.frames(10);
    assert_eq!((width(&t, "n", 0), steps(&t)), (n, before), "seeing it changes nothing");
    press(&mut t, "Change 2 letters");
    assert_eq!((width(&t, "n", 0), width(&t, "n", 1), width(&t, "H", 0)), (n + 20.0, bold + 20.0, h));
    assert_eq!(steps(&t), before + 1);
    chord(&mut t, "z");
    assert_eq!((width(&t, "n", 0), width(&t, "n", 1)), (n, bold));
}

#[test]
fn a_letter_that_is_left_out_stays_and_a_typed_number_counts() {
    let mut t = change("sides");
    let (n, o) = (width(&t, "n", 0), width(&t, "o", 0));
    enter(&mut t, "Left", "30");
    // The first press takes the first letter, the second one the letter after it.
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "x", json!({}));
    press(&mut t, "Change 1 letter");
    assert_eq!((width(&t, "n", 0), width(&t, "o", 0)), (n + 40.0, o));
}

#[test]
fn copies_get_the_ending_and_the_originals_stay() {
    let mut t = change("ending");
    let (n, before) = (width(&t, "n", 0), steps(&t));
    enter(&mut t, "Name ending", "ss01");
    press(&mut t, "Make 2 letters");
    let font = t.app.session.font().unwrap();
    assert!(font.glyph("n.ss01").is_some() && font.glyph("o.ss01").is_some());
    assert_eq!((width(&t, "n", 0), steps(&t)), (n, before + 1));
    // What is there is never drawn over.
    go(&mut t, json!({"place": "change", "ready": "ending", "names": ["n", "h"]}));
    assert!(there(&mut t, "Make 1 letter"));
}

#[test]
fn raised_and_lowered_letters_are_made_at_every_weight() {
    let mut t = started();
    go(&mut t, json!({"place": "change", "ready": "smallFigures", "names": ["n"]}));
    press(&mut t, "Make 2 letters");
    let font = t.app.session.font().unwrap();
    for name in ["n.sups", "n.subs"] {
        let glyph = font.glyph(name).unwrap();
        assert!(masters(&t.app.session).iter().all(|m| glyph.layer(m).is_some()), "{name}");
    }
}

#[test]
fn the_settings_come_back_and_odd_ones_are_put_right() {
    let mut place = super::Change::default();
    crate::places::Place::restore(&mut place, &json!({"ready": "slant", "size": 1e9}));
    let used = json!({"slant": {"steps": [{"kind": "slant", "a": 14.0}]}, "size": 7});
    crate::places::Place::take_work(&mut place, "change.used", &used);
    let kept = crate::places::frame::work::whole("change", &place);
    assert_eq!((&kept["ready"], &kept["used"]["slant"]["steps"][0]["a"], &kept["size"]), (&json!("slant"), &json!(14.0), &json!(240.0)));
}

#[test]
fn enter_opens_the_letter_in_edit() {
    let mut t = change("sides");
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "Enter", json!({}));
    t.frames(3);
    assert_eq!(place(&mut t), json!("edit"));
}

#[test]
fn a_letter_that_is_not_drawn_stands_pale_among_those_that_change() {
    let mut t = started();
    go(&mut t, json!({"place": "change", "ready": "sides", "names": ["n", "q"]}));
    t.frames(4);
    let cell = rect(&mut t, "q");
    let q = |t: &TestApp| written(t, cell).iter().filter(|w| *w == "q").count();
    assert_eq!(q(&t), 2, "the letter and its name: {:?}", written(&t, cell));
}
