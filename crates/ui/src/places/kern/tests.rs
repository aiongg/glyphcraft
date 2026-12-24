//! Kern, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_spacing::kerning::{Direction, KernIndex};
use serde_json::json;

use crate::places::testing::{element, enter, go, key, steps, window};
use crate::testing::TestApp;

/// What applies between two letters in a drawing.
fn kern(t: &TestApp, left: &str, right: &str, master: usize) -> Option<f64> {
    let font = t.app.session.font().unwrap();
    let id = font.masters[master].id.clone();
    KernIndex::new(font).lookup(Direction::Ltr, &id, left, right).unwrap().map(|a| a.value)
}

fn run(t: &mut TestApp, command: &str, params: serde_json::Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(2);
}

/// The window in Kern, at n and the o beside it.
fn started() -> TestApp {
    let mut t = window();
    go(&mut t, json!({"place": "kern", "glyph": "n"}));
    t
}

#[test]
fn a_run_of_arrows_kerns_the_pair_in_the_held_weight_as_one_step() {
    let mut t = started();
    let before = steps(&t);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({"shift": true}));
    key(&mut t, "ArrowRight", json!({"alt": true}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n", "o", 1)), (Some(-24.0), None));
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert_eq!(kern(&t, "n", "o", 0), None);
}

#[test]
fn a_weight_between_the_drawings_kerns_every_drawing_it_is_made_of() {
    let mut t = started();
    go(&mut t, json!({"place": "kern", "glyph": "n", "weight": 1}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n", "o", 1)), (Some(-5.0), Some(-5.0)));
}

#[test]
fn the_groups_share_a_value_until_one_letter_kerns_alone_and_goes_back() {
    let mut t = started();
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Q", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-5.0), Some(-5.0)));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-15.0), Some(-5.0)), "only n");
    key(&mut t, "Q", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-5.0), Some(-5.0)), "with its group again");
}

#[test]
fn a_typed_number_is_the_value_and_0_takes_it_away() {
    let mut t = started();
    enter(&mut t, "Kerning 0", "-40");
    assert_eq!(kern(&t, "n", "o", 0), Some(-40.0));
    key(&mut t, "0", json!({}));
    assert_eq!(kern(&t, "n", "o", 0), None);
}

#[test]
fn typed_letters_are_the_pair_and_a_word_gives_its_pairs_one_after_the_other() {
    let mut t = started();
    enter(&mut t, "Type a pair or more", "ho");
    key(&mut t, "ArrowRight", json!({}));
    enter(&mut t, "Type a pair or more", "noho");
    key(&mut t, "ArrowDown", json!({}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern(&t, "h", "o", 0), kern(&t, "o", "h", 0), kern(&t, "n", "o", 0)), (Some(5.0), Some(-5.0), None));
}

/// First values go to the groups, and a value that is there stays.
#[test]
fn first_values_fill_what_is_missing_and_make_no_exceptions() {
    let mut t = started();
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -7}));
    enter(&mut t, "Type a pair or more", "noo");
    let more = element(&mut t, "Order, and this list");
    t.ok("ui.click", json!({"element": more}));
    t.frames(3);
    let first = element(&mut t, "First values where there are none");
    t.ok("ui.click", json!({"element": first}));
    t.frames(4);
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-7.0), Some(-7.0)));
    let font = t.app.session.font().unwrap();
    let own = font.kerning.ltr.0.iter().flat_map(|m| &m.firsts).any(|f| f.first == "n");
    assert!(!own, "n has no pair of its own");
}

fn click(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// The kerning group of a letter's right side.
fn right_group(t: &TestApp, glyph: &str) -> Option<String> {
    t.app.session.font().unwrap().glyph(glyph).unwrap().kern_groups.right.clone()
}

#[test]
fn picked_letters_become_a_group_with_the_first_ones_kerning_and_one_leaves_with_it() {
    let mut t = started();
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -30}));
    run(&mut t, "kerning.setPair", json!({"left": "h", "right": "H", "value": 8}));
    let before = steps(&t);
    click(&mut t, "Groups");
    enter(&mut t, "Type letters to pick", "nh");
    click(&mut t, "New group of these 2");
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-30.0), Some(-30.0)));
    assert_eq!((kern(&t, "h", "H", 0), kern(&t, "n", "H", 0)), (Some(8.0), None), "h keeps what only it had");
    assert!(right_group(&t, "h").is_some() && right_group(&t, "h") == right_group(&t, "n"));
    assert_eq!(steps(&t), before + 1);
    enter(&mut t, "Type letters to pick", "h");
    click(&mut t, "Take out of the group");
    assert_eq!((kern(&t, "h", "o", 0), right_group(&t, "h")), (Some(-30.0), None));
    assert_eq!(steps(&t), before + 2);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert_eq!((kern(&t, "h", "o", 0), right_group(&t, "n")), (None, None));
}

#[test]
fn groups_come_from_the_shapes_and_keep_the_pairs() {
    let mut t = started();
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -30}));
    let before = steps(&t);
    click(&mut t, "Groups");
    click(&mut t, "Make groups from the shapes");
    t.frames(4);
    assert!(right_group(&t, "n").is_some() && right_group(&t, "h") == right_group(&t, "n"));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-30.0), Some(-30.0)));
    assert_eq!(steps(&t), before + 1);
}
