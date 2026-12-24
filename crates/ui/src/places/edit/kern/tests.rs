//! The Kern tool, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use egui::{PointerButton, pos2};
use glyphcraft_engine::Session;
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex};
use serde_json::{Value, json};

use super::members::merge;
use crate::places::testing::{drag, element, enter, font, font_of, go, key, masters, press, rect, steps};
use crate::testing::TestApp;

/// What applies between two letters in a drawing, the one read first first.
fn kern_in(s: &Session, direction: Direction, first: &str, second: &str, master: usize) -> Option<f64> {
    let id = masters(s)[master].clone();
    KernIndex::new(s.font().unwrap()).lookup(direction, &id, first, second).unwrap().map(|a| a.value)
}

fn kern(t: &TestApp, left: &str, right: &str, master: usize) -> Option<f64> {
    kern_in(&t.app.session, Direction::Ltr, left, right, master)
}

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(3);
}

/// The window over `session`, in Edit with Kern at the pair.
fn started(session: Session, first: &str, second: &str) -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = session;
    t.frames(2);
    go(&mut t, json!({"place": "edit", "tool": "kern", "pair": [first, second]}));
    t
}

#[test]
fn arrows_kern_the_gap_in_the_weight_of_its_line_as_one_step() {
    let mut t = started(font(), "n", "o");
    let before = steps(&t);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({"shift": true}));
    key(&mut t, "ArrowRight", json!({"alt": true}));
    key(&mut t, "Tab", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n", "o", 1)), (Some(-24.0), None));
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(kern(&t, "n", "o", 0), None);
}

#[test]
fn a_typed_value_and_the_buttons_of_the_options_row_kern_and_0_takes_it_away() {
    let mut t = started(font(), "n", "o");
    enter(&mut t, "Kerning value", "-40");
    assert_eq!(kern(&t, "n", "o", 0), Some(-40.0));
    press(&mut t, "Wider");
    press(&mut t, "Wider");
    press(&mut t, "Closer");
    assert_eq!(kern(&t, "n", "o", 0), Some(-35.0));
    key(&mut t, "0", json!({}));
    assert_eq!(kern(&t, "n", "o", 0), None);
}

#[test]
fn a_gap_is_dragged_at_once_and_one_undo_takes_the_drag_back() {
    let mut t = started(font(), "n", "o");
    let before = steps(&t);
    let value = rect(&mut t, "0 at the gap");
    let from = pos2(value.center().x, value.top() - 40.0);
    drag(&mut t, PointerButton::Primary, from, pos2(from.x + 30.0, from.y));
    assert!(kern(&t, "n", "o", 0).is_some_and(|v| v > 0.0), "{:?}", kern(&t, "n", "o", 0));
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(kern(&t, "n", "o", 0), None);
}

#[test]
fn a_group_shares_the_value_until_one_letter_kerns_alone_and_comes_back() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    key(&mut t, "ArrowLeft", json!({}));
    press(&mut t, "Only this n");
    key(&mut t, "ArrowLeft", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-10.0), Some(-5.0)));
    press(&mut t, "n with its group");
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-5.0), Some(-5.0)));
}

#[test]
fn a_letter_added_from_the_pane_takes_the_groups_kerning() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -30}));
    press(&mut t, "Change the group");
    enter(&mut t, "Type letters to add", "h");
    assert_eq!(kern(&t, "h", "o", 0), None, "nothing before the button");
    press(&mut t, "Add h");
    assert_eq!(kern(&t, "h", "o", 0), Some(-30.0));
    assert!(!element(&mut t, "Kerning value").is_empty());
}

#[test]
fn a_pair_read_from_right_to_left_is_kerned_as_it_is_read() {
    let mut t = started(font_of(&[0x5E8, 0x5D0], &[]), "uni05E8", "uni05D0");
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Tab", json!({}));
    assert_eq!(kern_in(&t.app.session, Direction::Rtl, "uni05E8", "uni05D0", 0), Some(5.0), "the second letter goes left, so wider");
}

#[test]
fn two_groups_that_join_keep_what_only_one_of_them_had() {
    let mut s = font();
    s.execute("kerning.setRightGroup", &json!({"glyphs": ["n"], "group": "n"})).unwrap();
    s.execute("kerning.setRightGroup", &json!({"glyphs": ["h"], "group": "h"})).unwrap();
    for (left, right, value) in [("@n", "o", -30), ("@h", "o", -10), ("@h", "H", -20)] {
        s.execute("kerning.setPair", &json!({"left": left, "right": right, "value": value})).unwrap();
    }
    let steps = merge(s.font().unwrap(), GroupSide::Right, "h", "n", &masters(&s));
    s.execute("command.batch", &json!({"label": "Join", "steps": steps})).unwrap();
    for letter in ["n", "h"] {
        assert_eq!(kern_in(&s, Direction::Ltr, letter, "o", 0), Some(-30.0), "{letter}: the group joined counts");
        assert_eq!(kern_in(&s, Direction::Ltr, letter, "H", 0), Some(-20.0), "{letter}");
    }
}
