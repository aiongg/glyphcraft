//! Marks, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use serde_json::{Value, json};

use crate::places::testing::{element, enter, go, key, masters, steps, window};
use crate::testing::TestApp;

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(2);
}

fn press(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Gives `glyph` the place `name` at the same spot in every drawing.
fn give(t: &mut TestApp, glyph: &str, name: &str, x: f64, y: f64) {
    for layer in masters(&t.app.session) {
        run(t, "anchor.add", json!({"glyph": glyph, "layer": layer, "name": name, "x": x, "y": y}));
    }
}

/// Where the glyph's own place stands in a drawing.
fn at(t: &TestApp, glyph: &str, name: &str, master: usize) -> Option<(f64, f64)> {
    let font = t.app.session.font().unwrap();
    let id = font.masters[master].id.clone();
    font.glyph(glyph)?.layer(&id)?.anchors.iter().find(|a| a.name == name).map(|a| (a.x, a.y))
}

/// A mark drawn in both weights, with the place it sits by.
fn mark(t: &mut TestApp, name: &str, by: &str, x: f64, y: f64) {
    run(t, "glyph.addGlyphs", json!({"text": name}));
    for layer in masters(&t.app.session) {
        run(t, "path.addRectangle", json!({"glyph": name, "layer": layer, "x": x - 40.0, "y": y + 40.0, "width": 80, "height": 80}));
    }
    give(t, name, by, x, y);
}

/// The window in Marks at n, which has a place above; the font has an acute.
fn started() -> TestApp {
    let mut t = window();
    mark(&mut t, "acutecomb", "_top", 100.0, 500.0);
    give(&mut t, "n", "top", 250.0, 500.0);
    go(&mut t, json!({"place": "marks", "glyph": "n"}));
    t
}

#[test]
fn a_run_of_arrows_moves_the_place_in_this_weight_as_one_step() {
    let mut t = started();
    let before = steps(&t);
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "ArrowUp", json!({"shift": true}));
    key(&mut t, "ArrowLeft", json!({"alt": true}));
    key(&mut t, "Tab", json!({}));
    assert_eq!((at(&t, "n", "top", 0), at(&t, "n", "top", 1)), (Some((249.0, 525.0)), Some((250.0, 500.0))));
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert_eq!(at(&t, "n", "top", 0), Some((250.0, 500.0)));
}

#[test]
fn a_typed_height_moves_every_weight_by_as_much() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    run(&mut t, "anchor.setPosition", json!({"glyph": "n", "layer": bold, "anchor": "top", "y": 520}));
    key(&mut t, "E", json!({}));
    let before = steps(&t);
    enter(&mut t, "Height 500", "530");
    assert_eq!((at(&t, "n", "top", 0), at(&t, "n", "top", 1)), (Some((250.0, 530.0)), Some((250.0, 550.0))));
    assert_eq!(steps(&t), before + 1);
}

#[test]
fn the_letters_without_the_place_get_it_in_every_weight() {
    let mut t = started();
    let before = steps(&t);
    press(&mut t, "Give it to all");
    for master in 0..2 {
        for letter in ["o", "h", "H"] {
            assert!(at(&t, letter, "top", master).is_some(), "{letter} in drawing {master}");
        }
    }
    assert_eq!(steps(&t), before + 1);
    assert_eq!(at(&t, "n", "top", 0), Some((250.0, 500.0)), "the one that had it stays");
}

#[test]
fn a_place_is_added_and_taken_out_in_every_weight() {
    let mut t = started();
    press(&mut t, "Add a place");
    press(&mut t, "Below");
    assert!((0..2).all(|m| at(&t, "n", "bottom", m).is_some()));
    press(&mut t, "Take it out");
    assert!((0..2).all(|m| at(&t, "n", "bottom", m).is_none()));
    assert!(at(&t, "n", "top", 0).is_some());
}

#[test]
fn a_letter_the_font_has_the_parts_of_is_built_and_follows_the_place() {
    let mut t = started();
    press(&mut t, "\u{144} nacute");
    let shift = |t: &TestApp| {
        let font = t.app.session.font().unwrap();
        let id = font.masters[0].id.clone();
        let outline = font.outline_of(font.glyph("nacute").unwrap(), &id).unwrap();
        craft::behavior::kurbo::Shape::bounding_box(&outline).y1
    };
    let before = shift(&t);
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "Q", json!({}));
    assert_eq!(shift(&t), before + 5.0);
}

/// The same rule for scripts that place marks above, below and on each other: letters, vowel signs, points and tones.
#[test]
fn marks_of_every_script_sit_by_their_anchors_and_on_each_other() {
    // Greek, Thai (a vowel sign and a tone over it), Hebrew, Arabic, Devanagari, and two accents on one letter.
    let cases: [(&str, &[(&str, &str)]); 6] = [
        ("alpha", &[("tonoscomb", "top")]),
        ("koKai-thai", &[("saraI-thai", "top"), ("maiEk-thai", "top")]),
        ("bet-hb", &[("dagesh-hb", "center")]),
        ("beh-ar", &[("fatha-ar", "top"), ("shadda-ar", "bottom")]),
        ("ka-deva", &[("uMatra-deva", "bottom")]),
        ("a", &[("circumflexcomb", "top"), ("acutecomb", "top")]),
    ];
    for (letter, marks) in cases {
        let mut t = window();
        run(&mut t, "glyph.addGlyphs", json!({"text": letter}));
        run(&mut t, "path.addRectangle", json!({"glyph": letter, "x": 0, "y": 0, "width": 400, "height": 500}));
        for (name, spot) in marks {
            if at(&t, letter, spot, 0).is_none() {
                give(&mut t, letter, spot, 200.0, 600.0);
            }
            mark(&mut t, name, &format!("_{spot}"), 50.0, 600.0);
            give(&mut t, name, spot, 50.0, 700.0);
        }
        go(&mut t, json!({"place": "marks", "glyph": letter}));
        let doc = std::rc::Rc::clone(t.app.places.as_ref().unwrap().doc.as_ref().unwrap());
        let known = super::known::Known::read(&doc, t.app.session.glyph_data().unwrap());
        let names: Vec<std::sync::Arc<str>> = std::iter::once(letter).chain(marks.iter().map(|(n, _)| *n)).map(Into::into).collect();
        let puts = known.compose(&doc.weights[0], &names).unwrap_or_else(|| panic!("{letter} does not hold its marks"));
        assert_eq!((puts[1].dx, puts[1].dy), (150.0, 0.0), "{letter}");
        if let Some(second) = puts.get(2) {
            let stacked = marks[0].1 == marks[1].1;
            assert_eq!((second.dx, second.dy), (150.0, if stacked { 100.0 } else { 0.0 }), "the second mark on {letter}");
        }
    }
}

#[test]
fn the_table_holds_each_mark_with_its_forms_and_starts_one_that_is_missing() {
    let mut t = started();
    give(&mut t, "H", "top", 300.0, 700.0);
    go(&mut t, json!({"place": "marks", "glyph": "acutecomb", "page": "marks"}));
    press(&mut t, "Acute accent For capitals");
    press(&mut t, "Start from the normal one");
    assert_eq!(at(&t, "acutecomb.case", "_top", 1), Some((100.0, 500.0)));
}

#[test]
fn a_font_without_marks_says_so() {
    let mut t = window();
    go(&mut t, json!({"place": "marks", "page": "marks"}));
    element(&mut t, "Go to Glyphs");
    go(&mut t, json!({"place": "marks", "page": "places"}));
    element(&mut t, "Add a place");
}
