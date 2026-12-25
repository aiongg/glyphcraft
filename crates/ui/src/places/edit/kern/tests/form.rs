//! The held pair in Properties (card P20).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use serde_json::{Value, json};

use super::{kern, run, started};
use crate::places::testing::{element, font, found, go, key, masters, press, reveal, steps};
use crate::testing::TestApp;

/// Presses Exception in the section `glyph`: First glyph or Second glyph.
pub(super) fn exception(t: &mut TestApp, glyph: &str) {
    choose(t, glyph, "Exception");
}

/// Presses `how`, Group or Exception, in the section `glyph`, scrolled into view.
pub(super) fn choose(t: &mut TestApp, glyph: &str, how: &str) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let all = all["elements"].as_array().unwrap();
    let top = |e: &Value| e["rect"][1].as_f64().unwrap_or(f64::MAX);
    let head = all.iter().find(|e| e["label"] == glyph).unwrap_or_else(|| panic!("no `{glyph}`"));
    let under = all.iter().filter(|e| e["label"] == how && top(e) >= top(head));
    let id = under.min_by(|a, b| top(a).total_cmp(&top(b))).unwrap()["id"].clone();
    reveal(t, &id);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// n and h in one group, kerned with o by -30.
fn grouped() -> TestApp {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -30}));
    t
}

/// An exception has a value of its own and stands in the list of them; deleted there, the glyph has that of its group.
#[test]
fn a_glyph_becomes_an_exception_and_goes_back_to_its_group() {
    let mut t = grouped();
    exception(&mut t, "First glyph");
    key(&mut t, "ArrowLeft", json!({}));
    t.frames(60);
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-31.0), Some(-30.0)));
    let before = steps(&t);
    let trash = json!(element(&mut t, "Delete Exception"));
    reveal(&mut t, &trash);
    press(&mut t, "Delete Exception");
    assert_eq!((kern(&t, "n", "o", 0), steps(&t)), (Some(-30.0), before + 1));
}

/// The trash can beside the value, and Delete, take an exception away as the one in the list of them does. Halfway between
/// Light and Bold the pair of the group in Bold, which has no exception, stays.
#[test]
fn an_exception_that_is_deleted_at_its_value_leaves_the_value_of_the_group() {
    for (weight, how) in [(0, "trash"), (0, "key"), (1, "trash"), (1, "key")] {
        let mut t = grouped();
        let bold = masters(&t.app.session)[1].clone();
        run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -25, "master": bold}));
        run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -100}));
        go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"], "weight": weight}));
        t.frames(4);
        let before = steps(&t);
        if how == "key" {
            key(&mut t, "Delete", json!({}));
        } else {
            let all = t.ok("ui.elements", json!({"limit": 2000}));
            // The list of pairs, at the left, has one of the same name.
            let left = |e: &Value| e["rect"][0].as_f64().unwrap_or(0.0);
            let trash = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Delete Pair" && left(e) > 400.0).unwrap();
            let id = trash["id"].clone();
            t.ok("ui.click", json!({"element": id}));
            t.frames(4);
        }
        let values = [0, 1].map(|master| ["n", "h"].map(|left| kern(&t, left, "o", master)));
        assert_eq!((values, steps(&t)), ([[Some(-30.0); 2], [Some(-25.0); 2]], before + 1), "weight {weight}, {how}");
    }
}

/// The number of the group stands in the form, and a new line has the pair of every glyph of it.
#[test]
fn a_line_with_the_pair_of_every_glyph_of_the_group() {
    let mut t = grouped();
    // The state has no lines as long as nobody wrote any: the pair stands in a word the font is shown with.
    let lines = |t: &TestApp| {
        let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
        state["texts"]["texts"].as_array().into_iter().flatten().map(|text| text["text"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let before = lines(&t);
    let undo = steps(&t);
    press(&mut t, "Add Line with Group Members");
    let after = lines(&t);
    assert!(after.len() > before.len(), "{before:?} {after:?}");
    let last = after.last().unwrap();
    assert!(last.len() == 4 && last.contains("no") && last.contains("ho"), "{last}");
    assert_eq!(steps(&t), undo, "the font stays as it is");
}

/// Show Kerning Groups opens the large view of the group of the glyph, with the list of the groups beside it.
#[test]
fn the_groups_open_from_the_pair() {
    let mut t = grouped();
    press(&mut t, "Show Kerning Groups");
    t.frames(4);
    assert!(found(&mut t, "Find group or glyph").is_some());
    assert!(found(&mut t, "Group name").is_some() && found(&mut t, "Accented forms with base").is_some());
}
