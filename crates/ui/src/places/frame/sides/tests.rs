//! A side keeps its place on every axis and its letter whatever the window shows where, and only a pick leads Edit to a letter.
#![allow(clippy::unwrap_used, clippy::panic)]

use serde_json::json;

use crate::places::frame::arrange::Beside;
use crate::places::testing::{font, go, optical, steps};
use crate::testing::TestApp;

fn on(session: glyphcraft_engine::Session) -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = session;
    t.frames(2);
    t
}

/// Where a side stands, by its axes, and its letter.
fn stands(t: &TestApp, second: bool) -> (Vec<f64>, String) {
    let places = t.app.places.as_ref().unwrap();
    (places.view_of(second).unwrap().weight().unwrap().location.clone(), places.glyph_of(second).to_string())
}

/// Every change of what shows where, with the side that is asked for its place before and after it.
#[test]
fn no_side_jumps_when_the_window_changes() {
    let screens = ["edit", "glyphs", "proof", "weights", "marks"];
    for first in screens {
        let mut t = on(optical());
        go(&mut t, json!({"place": first, "glyph": "h", "axes": {"wght": 500, "opsz": 30}}));
        t.frames(3);
        let there = (vec![500.0, 30.0], "h".to_string());
        assert_eq!(stands(&t, false), there, "{first}");
        for second in screens {
            let note = format!("{first} and {second}");
            t.app.places.as_mut().unwrap().beside(Some((second, Beside::Right)));
            t.frames(3);
            assert_eq!((stands(&t, false), stands(&t, true)), (there.clone(), there.clone()), "{note}, beside");
            for linked in [false, true] {
                t.app.places.as_mut().unwrap().link(linked);
                t.frames(2);
                assert_eq!((stands(&t, false), stands(&t, true)), (there.clone(), there.clone()), "{note}, linked: {linked}");
            }
            let window = t.app.places.as_ref().unwrap().arrangement();
            t.app.places.as_mut().unwrap().arrange(window);
            t.frames(2);
            assert_eq!((stands(&t, false), stands(&t, true)), (there.clone(), there.clone()), "{note}, arranged");
            t.app.places.as_mut().unwrap().beside(None);
            t.frames(2);
            assert_eq!(stands(&t, false), there, "{note}, alone again");
        }
    }
}

/// Two screens that are not linked: each has its place on both axes and its letter; linked again, the second goes to the first.
#[test]
fn a_side_that_is_not_linked_has_its_own_place_and_letter() {
    let mut t = on(optical());
    go(&mut t, json!({"place": "proof", "glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
    t.app.places.as_mut().unwrap().beside(Some(("weights", Beside::Right)));
    t.app.places.as_mut().unwrap().link(false);
    t.frames(2);
    go(&mut t, json!({"place": "weights", "second": true, "glyph": "o", "axes": {"wght": 900, "opsz": 6}}));
    t.frames(2);
    let (first, second) = ((vec![100.0, 18.0], "n".to_string()), (vec![900.0, 6.0], "o".to_string()));
    assert_eq!((stands(&t, false), stands(&t, true)), (first.clone(), second));
    t.app.places.as_mut().unwrap().link(true);
    t.frames(2);
    assert_eq!((stands(&t, false), stands(&t, true)), (first.clone(), first));
}

/// Edit opens the one letter that was picked on the screen before it, once, at the place that shows there; and shows as it was
/// left where none was.
#[test]
fn only_a_picked_letter_opens_in_edit() {
    let mut t = on(optical());
    go(&mut t, json!({"place": "edit", "glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
    t.frames(3);
    let left = stands(&t, false);
    go(&mut t, json!({"place": "proof"}));
    go(&mut t, json!({"place": "proof", "axes": {"opsz": 72}}));
    go(&mut t, json!({"place": "edit"}));
    t.frames(3);
    assert_eq!(stands(&t, false), left, "another place on the screen is no pick");
    go(&mut t, json!({"place": "proof", "glyph": "o", "axes": {"opsz": 72}}));
    go(&mut t, json!({"place": "edit"}));
    t.frames(3);
    assert_eq!(stands(&t, false), (vec![100.0, 72.0], "o".to_string()));
}

/// Masters beside an Edit it is linked to: a press on a drawing selects it, and the line stays; a double click opens that
/// drawing. Where it is not linked, it goes to the drawing by itself.
#[test]
fn a_press_in_masters_moves_no_line_of_the_edit_beside_it() {
    let drawn = |t: &TestApp, second| t.app.places.as_ref().unwrap().view_of(second).unwrap().weight().unwrap().drawn.clone();
    for linked in [true, false] {
        let mut t = on(font());
        go(&mut t, json!({"place": "edit", "glyph": "n", "weight": 0}));
        t.app.places.as_mut().unwrap().beside(Some(("weights", Beside::Right)));
        t.app.places.as_mut().unwrap().link(linked);
        go(&mut t, json!({"place": "weights", "second": true, "view": "word"}));
        t.frames(3);
        // The name of a row has the word "drawn" under it.
        let runs = t.frames.texts();
        let under = |at: egui::Rect| {
            runs.iter()
                .any(|run| run.text == "drawn" && (run.rect.left() - at.left()).abs() < 2.0 && (4.0..24.0).contains(&(run.rect.top() - at.top())))
        };
        let row = runs.iter().find(|run| run.text == "Bold" && under(run.rect)).unwrap_or_else(|| panic!("no row Bold in {runs:?}")).rect.center();
        let before = steps(&t);
        t.ok("ui.click", json!({"x": row.x, "y": row.y}));
        t.frames(4);
        let here = if linked { "m01" } else { "m02" };
        assert_eq!((drawn(&t, false).as_deref(), drawn(&t, true).as_deref()), (Some("m01"), Some(here)), "linked: {linked}");
        assert_eq!(steps(&t), before);
        t.ok("ui.click", json!({"x": row.x, "y": row.y, "count": 2}));
        t.frames(6);
        let places = t.app.places.as_ref().unwrap();
        let open = [false, true].into_iter().any(|second| places.edits(second) && drawn(&t, second).as_deref() == Some("m02"));
        assert!(open, "linked: {linked}: the drawing that was pressed opens");
    }
}
