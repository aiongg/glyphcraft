//! The panel Pairs, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::cell::RefCell;

use serde_json::{Value, json};

use super::{kern, run, started};
use crate::places::testing::{chord, element, enter, font, found, key, masters, press, said, steps};
use crate::testing::TestApp;

thread_local! {
    static HELD: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Shows the pairs of the choice `which`.
fn list(t: &mut TestApp, which: &str) {
    press(t, "Which pairs");
    press(t, which);
}

/// Presses the row whose name starts with `row`, with the keys `held`.
fn row(t: &mut TestApp, row: &str, held: Value) {
    let mut params = held;
    params["element"] = json!(element(t, row));
    t.ok("ui.click", params);
    t.frames(4);
}

/// n, h and H beside o, each kerned by another value at Light.
fn kerned() -> TestApp {
    let mut t = started(font(), "n", "o");
    for (left, value) in [("n", -10), ("h", -20), ("H", -30)] {
        run(&mut t, "kerning.setPair", json!({"left": left, "right": "o", "value": value}));
    }
    list(&mut t, "All pairs");
    t
}

fn values(t: &TestApp, master: usize) -> [Option<f64>; 3] {
    ["n", "h", "H"].map(|left| kern(t, left, "o", master))
}

#[test]
fn the_arrows_and_a_typed_value_go_to_every_chosen_pair() {
    let mut t = kerned();
    row(&mut t, "no ", json!({}));
    row(&mut t, "ho ", json!({"cmd": true}));
    let before = steps(&t);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({}));
    row(&mut t, "Ho ", json!({"cmd": true}));
    assert_eq!(values(&t, 0), [Some(-20.0), Some(-30.0), Some(-30.0)], "each as far from where it was");
    assert_eq!(steps(&t), before + 1);
    enter(&mut t, "Value of pairs", "-45");
    assert_eq!(values(&t, 0), [Some(-45.0); 3]);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(values(&t, 0), [Some(-20.0), Some(-30.0), Some(-30.0)]);
    assert_eq!(values(&t, 1), [None; 3], "only at the held weight");
}

#[test]
fn delete_with_alt_takes_the_chosen_pairs_out_of_every_weight() {
    let mut t = kerned();
    let bold = masters(&t.app.session)[1].clone();
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -5, "master": bold}));
    row(&mut t, "no ", json!({}));
    key(&mut t, "Delete", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n", "o", 1)), (None, Some(-5.0)));
    row(&mut t, "no ", json!({}));
    row(&mut t, "ho ", json!({"cmd": true}));
    key(&mut t, "Delete", json!({"alt": true}));
    assert_eq!((values(&t, 0), values(&t, 1)), ([None, None, Some(-30.0)], [None; 3]));
}

/// The list of exceptions has the letters that left their group; without its exception a letter follows the group again.
#[test]
fn a_deleted_exception_gives_the_letter_back_to_its_group() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -30}));
    run(&mut t, "kerning.setPair", json!({"left": "h", "right": "o", "value": -10}));
    list(&mut t, "Exceptions");
    assert!(found(&mut t, "no ").is_none(), "the pair of the group is none");
    row(&mut t, "ho ", json!({}));
    key(&mut t, "Backspace", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-30.0), Some(-30.0)));
}

#[test]
fn pairs_copied_at_one_weight_are_pasted_at_another() {
    let mut t = kerned();
    row(&mut t, "no ", json!({}));
    row(&mut t, "ho ", json!({"cmd": true}));
    chord(&mut t, "C");
    assert!(said(&mut t).as_str().is_some_and(|s| s.ends_with(": 2")), "{}", said(&mut t));
    // The window's clipboard is not the test's: the same text comes from the engine.
    let pairs = json!([{"left": "n", "right": "o"}, {"left": "h", "right": "o"}]);
    let copied = t.app.session.execute("kerning.copyPairs", &json!({"pairs": pairs})).unwrap();
    HELD.with(|held| *held.borrow_mut() = copied["text"].as_str().map(str::to_string));
    t.app.clipboard_reader = Some(|| Ok(HELD.with(|held| held.borrow().clone())));
    key(&mut t, "3", json!({}));
    chord(&mut t, "V");
    t.frames(3);
    assert_eq!(values(&t, 1), [Some(-10.0), Some(-20.0), None]);
}

#[test]
fn pairs_of_a_letter_the_font_lacks_stand_in_a_list_of_their_own() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.pastePairs", json!({"pairs": [{"left": "gone", "right": "o", "value": -20}, {"left": "n", "right": "o", "value": -5}]}));
    list(&mut t, "Without use");
    row(&mut t, "gone o", json!({}));
    key(&mut t, "Delete", json!({}));
    let left = t.app.session.execute("kerning.listPairs", &json!({})).unwrap();
    assert_eq!((left["total"].clone(), kern(&t, "n", "o", 0)), (json!(1), Some(-5.0)));
    assert!(found(&mut t, "gone o").is_none());
}
