//! The numbers of the held letter and the held pair in a font with a further axis: at another stop of it another weight
//! stands at the same place in the row.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use egui::Rect;
use glyphcraft_engine::Session;
use serde_json::json;

use super::between::{field, fields};
use super::groups::large;
use super::kern;
use super::list::list;
use crate::places::edit::texts::RECORD;
use crate::places::testing::{go, key, masters, press, rect, sides, two_axes};
use crate::testing::TestApp;

/// The places of Light at the breadths 100 and 75 among the masters.
const LIGHT: [usize; 2] = [0, 2];

/// Edit at Light and 100, opened at `at`. The group of n and h is kerned with o by 30 units, at 75 by 70, and H by 50 at
/// both.
fn opened(at: serde_json::Value) -> TestApp {
    opened_in(two_axes(), at)
}

/// [`opened`] over `s`, a [`two_axes`] with lines of its own.
fn opened_in(mut s: Session, mut at: serde_json::Value) -> TestApp {
    s.execute("kerning.setRightGroup", &json!({"glyphs": ["n", "h"], "group": "n"})).unwrap();
    for (nth, master) in masters(&s).into_iter().enumerate() {
        let value = [-30, -10, -70, -20][nth];
        s.execute("kerning.setPair", &json!({"left": "@n", "right": "o", "value": value, "master": master})).unwrap();
        s.execute("kerning.setPair", &json!({"left": "H", "right": "o", "value": -50, "master": master})).unwrap();
    }
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = s;
    t.frames(2);
    (at["place"], at["weight"]) = (json!("edit"), json!(0));
    go(&mut t, at);
    t.frames(4);
    t
}

/// Holds the stop `name` of the further axis.
fn stand(t: &mut TestApp, name: &str) {
    press(t, name);
    t.frames(6);
}

/// A field remembers no number of another stop: Arrow Up starts from the number of the one held, in its own drawing.
#[test]
fn every_field_has_the_number_of_the_held_stop_and_changes_that_one() {
    for (place, wide, narrow) in [
        ("Advance width", 480.0, 400.0),
        ("Right sidebearing", 30.0, -50.0),
        ("options bar", -30.0, -70.0),
        ("Properties", -30.0, -70.0),
        ("list of pairs", -30.0, -70.0),
        ("large view", -30.0, -70.0),
    ] {
        let of_letter = ["Advance width", "Right sidebearing"].contains(&place);
        let mut t = opened(if of_letter { json!({"tool": "select", "glyph": "n"}) } else { json!({"tool": "kern", "pair": ["n", "o"]}) });
        let mut room = Rect::NOTHING;
        match place {
            "list of pairs" => list(&mut t, "All pairs"),
            "large view" => {
                key(&mut t, "G", json!({}));
                press(&mut t, "Right side");
                room = large(&mut t, "Pairs");
            }
            _ => {}
        }
        let shown = |t: &mut TestApp| {
            let (id, _, number) = if of_letter { fields(t, place).remove(0) } else { field(t, place, room) };
            (id, number)
        };
        // In the font, at 100 and at 75; n is 400 units wide.
        let kept = |t: &TestApp| {
            LIGHT.map(|master| {
                let (left, width) = sides(t, "n", master);
                match place {
                    "Advance width" => width,
                    "Right sidebearing" => width - left - 400.0,
                    _ => kern(t, "n", "o", master).unwrap(),
                }
            })
        };
        assert_eq!((shown(&mut t).1, kept(&t)), (wide, [wide, narrow]), "{place}: at 100");
        stand(&mut t, "Width 75");
        let (id, number) = shown(&mut t);
        assert_eq!(number, narrow, "{place}: at 75");
        t.ok("ui.click", json!({"element": id}));
        t.frames(3);
        key(&mut t, "ArrowUp", json!({}));
        // It is a number again, and no longer a text one types in.
        key(&mut t, "Return", json!({}));
        t.frames(3);
        assert_eq!((shown(&mut t).1, kept(&t)), (narrow + 1.0, [wide, narrow + 1.0]), "{place}: Arrow Up at 75");
        stand(&mut t, "Width 100");
        assert_eq!((shown(&mut t).1, kept(&t)), (wide, [wide, narrow + 1.0]), "{place}: at 100 again");
    }
}

/// The same where one goes to the other stop by pressing a line that stands there. Another press leads back, and Undo changes
/// what the line in use shows as well.
#[test]
fn every_field_has_the_number_of_the_line_that_was_pressed() {
    let line = |width: f64| json!({"text": "no", "size": 60.0, "weight": {"name": "", "at": [100.0, width], "axes": true}});
    for (place, wide, narrow) in [
        ("Advance width", 480.0, 400.0),
        ("Right sidebearing", 30.0, -50.0),
        ("options bar", -30.0, -70.0),
        ("Properties", -30.0, -70.0),
        ("list of pairs", -30.0, -70.0),
    ] {
        let of_letter = ["Advance width", "Right sidebearing"].contains(&place);
        let mut s = two_axes();
        s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [line(100.0), line(75.0)]}})).unwrap();
        let at = if of_letter { json!({"tool": "select", "glyph": "n", "fit": false}) } else { json!({"tool": "kern", "pair": ["n", "o"]}) };
        let mut t = opened_in(s, at);
        if place == "list of pairs" {
            list(&mut t, "All pairs");
        }
        // The n of a line, or the end of it for the pair, by the grip at the label over it.
        let into = |t: &mut TestApp, nth: usize| {
            let all = t.ok("ui.elements", json!({"prefix": "Move Line"}));
            let mut grips: Vec<[f64; 4]> =
                all["elements"].as_array().unwrap().iter().map(|e| [0, 1, 2, 3].map(|i| e["rect"][i].as_f64().unwrap())).collect();
            grips.sort_by(|a, b| a[1].total_cmp(&b[1]));
            let [left, top, _, bottom] = grips[nth];
            let x = left + if of_letter { 56.0 } else { 64.0 };
            t.ok("ui.click", json!({"x": x, "y": (top + bottom) / 2.0 + 50.0}));
            t.frames(6);
        };
        let shown = |t: &mut TestApp| {
            let (id, _, number) = if of_letter { fields(t, place).remove(0) } else { field(t, place, Rect::NOTHING) };
            (id, number)
        };
        for (nth, number) in [(1, narrow), (0, wide), (1, narrow)] {
            into(&mut t, nth);
            assert_eq!(shown(&mut t).1, number, "{place}: line {nth}");
        }
        let id = shown(&mut t).0;
        t.ok("ui.click", json!({"element": id}));
        t.frames(3);
        key(&mut t, "ArrowUp", json!({}));
        key(&mut t, "Return", json!({}));
        t.frames(3);
        into(&mut t, 0);
        assert_eq!(shown(&mut t).1, wide, "{place}: the drawing of the other line is as it was");
        into(&mut t, 1);
        assert_eq!(shown(&mut t).1, narrow + 1.0, "{place}: Arrow Up");
        t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
        t.frames(4);
        assert_eq!(shown(&mut t).1, narrow, "{place}: right after Undo");
        into(&mut t, 0);
        assert_eq!(shown(&mut t).1, wide, "{place}: the other line after Undo");
    }
}

#[test]
fn the_order_by_value_is_that_of_the_held_stop() {
    let mut t = opened(json!({"tool": "kern", "pair": ["n", "o"]}));
    list(&mut t, "All pairs");
    press(&mut t, "Sort Pairs");
    press(&mut t, "By Value");
    for (stop, first) in [("Width 100", "Ho "), ("Width 75", "no "), ("Width 100", "Ho ")] {
        stand(&mut t, stop);
        let tops = ["Ho ", "no "].map(|row| (rect(&mut t, row).top(), row));
        let above = if tops[0].0 < tops[1].0 { tops[0].1 } else { tops[1].1 };
        assert_eq!(above, first, "{stop}: {tops:?}");
    }
}

/// A pair asked for at a weight where another row of its text stands is the one that is held, and not what that row has there.
#[test]
fn a_pair_is_held_where_another_row_of_its_text_stands() {
    let at = |weight: f64| json!({"weight": {"name": "", "at": [weight, 100.0], "axes": true}});
    let line = json!({"text": "no\nnh", "size": 60.0, "weight": at(100.0)["weight"], "lines": {"0": at(100.0), "1": at(900.0)}});
    let mut s = two_axes();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [line]}})).unwrap();
    let mut t = opened_in(s, json!({"tool": "kern", "pair": ["n", "o"]}));
    assert_eq!(field(&mut t, "Properties", Rect::NOTHING).2, -30.0);
    go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"], "axes": {"wght": 900.0}}));
    t.frames(8);
    assert_eq!(field(&mut t, "Properties", Rect::NOTHING).2, -10.0);
}
