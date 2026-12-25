//! Kerning at Medium, which lies halfway between the drawings Light and Bold.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use egui::{Rect, pos2};
use serde_json::{Value, json};

use super::super::form::find;
use super::super::value;
use super::super::values::{Alone, Pair, alone};
use super::groups::large;
use super::list::list;
use super::{kern, started, view};
use crate::places::testing::{font, go, key, masters, press, rect, type_into};
use crate::testing::TestApp;

/// The places of the weights in their row.
const LIGHT: usize = 0;
const MEDIUM: usize = 1;
const BOLD: usize = 2;

/// The number fields called `name`, from the top down: the id, where it stands and its number.
pub(super) fn fields(t: &mut TestApp, name: &str) -> Vec<(String, Rect, f64)> {
    let all = t.ok("ui.elements", json!({"role": "spinButton", "prefix": name}));
    let at = |rect: &Value, i: usize| rect[i].as_f64().unwrap() as f32;
    let number = |v: &Value| v.as_f64().or_else(|| v.as_str()?.replace('\u{2212}', "-").parse().ok()).unwrap_or(f64::NAN);
    let one = |e: &Value| {
        let r = &e["rect"];
        let rect = Rect::from_min_max(pos2(at(r, 0), at(r, 1)), pos2(at(r, 2), at(r, 3)));
        (e["id"].as_str().unwrap().to_string(), rect, number(&e["value"]))
    };
    let shown = |e: &&Value| e["label"] == name && e["rect"].is_array();
    let mut all: Vec<_> = all["elements"].as_array().unwrap().iter().filter(shown).map(one).collect();
    all.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
    all
}

/// The field for a kerning value at `place`; `room` is that of the large view.
pub(super) fn field(t: &mut TestApp, place: &str, room: Rect) -> (String, Rect, f64) {
    let all = fields(t, "Kerning");
    let found = match place {
        "options bar" => all.into_iter().next(),
        // The panel is at the right end of the window.
        "Properties" => all.into_iter().skip(1).max_by(|a, b| a.1.left().total_cmp(&b.1.left())),
        // The row of the exception comes after that of its group.
        "large view" => all.into_iter().rfind(|(_, rect, _)| room.contains(rect.center())),
        _ => {
            let row = rect(t, "no ").center().y;
            let far = |rect: &Rect| (rect.center().y - row).abs();
            all.into_iter().filter(|(_, rect, _)| rect.left() < 400.0).min_by(|a, b| far(&a.1).total_cmp(&far(&b.1)))
        }
    };
    found.unwrap_or_else(|| panic!("no field in {place}"))
}

/// Every place shows the value the canvas has, and what is typed there is what stands in all of them afterwards.
#[test]
fn every_place_shows_and_takes_the_value_of_the_canvas() {
    // The pairs of Light and of Bold with o, the value at Medium, and what is typed. An odd sum has a half there, and the
    // typed number has the other sign.
    type Pairs = &'static [(&'static str, f64)];
    let cases: [(&str, Pairs, Pairs, f64, f64); 5] = [
        ("Bold has none", &[("@n", -60.0)], &[], -30.0, -50.0),
        ("both have one", &[("@n", -60.0)], &[("@n", -20.0)], -40.0, -15.0),
        ("a half", &[("@n", -57.0)], &[], -28.0, 10.0),
        ("an exception in Light", &[("@n", -30.0), ("n", -90.0)], &[("@n", -25.0)], -57.0, 10.0),
        ("an exception in Bold", &[("@n", -30.0)], &[("@n", -25.0), ("n", -80.0)], -55.0, -50.0),
    ];
    let pair: Pair = (Arc::from("n"), Arc::from("o"));
    for (what, light, bold, from, to) in cases {
        let exception = light.iter().chain(bold).any(|(left, _)| *left == "n");
        let begin = || {
            let mut s = font();
            s.execute("kerning.setRightGroup", &json!({"glyphs": ["n", "h"], "group": "n"})).unwrap();
            for (master, pairs) in masters(&s).into_iter().zip([light, bold]) {
                for (left, value) in pairs {
                    s.execute("kerning.setPair", &json!({"left": left, "right": "o", "value": value, "master": master})).unwrap();
                }
            }
            let mut t = started(s, "n", "o");
            go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"], "weight": MEDIUM}));
            t.frames(4);
            t
        };
        let canvas = |t: &TestApp| value(&view(t).at(MEDIUM), &pair);
        let group = [light, bold].map(|pairs| pairs.iter().find(|(left, _)| *left == "@n").map(|(_, value)| *value));
        // An exception in one drawing is one in both after a change, and h keeps the value of the group.
        let stands = |t: &TestApp, what: &str| {
            if exception {
                let alone = [LIGHT, BOLD].map(|weight| alone(&view(t).at(weight), &pair));
                assert_eq!(alone, [Alone { left: true, right: false }; 2], "{what}: the exception in Light and Bold");
                assert_eq!([0, 1].map(|master| kern(t, "h", "o", master)), group, "{what}: the pair of the group");
            }
        };
        let check = |t: &mut TestApp, place: &str, room: Rect, text: &str| {
            let what = format!("{what}, {place}");
            assert_eq!(canvas(t), from, "{what}: the canvas");
            if place == "canvas" {
                key(t, "=", json!({}));
                t.frames(4);
                t.ok("ui.text", json!({"text": text}));
                key(t, "Return", json!({}));
                t.frames(4);
                assert_eq!(field(t, "options bar", room).2, to, "{what}: the options bar after {text}");
            } else {
                let (id, _, shown) = field(t, place, room);
                assert_eq!(shown, from, "{what}: shown");
                type_into(t, &id, text);
                assert_eq!(field(t, place, room).2, to, "{what}: shown after {text}");
            }
            assert_eq!(canvas(t), to, "{what}: the canvas after {text}");
            stands(t, &what);
            t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
            t.frames(4);
        };

        let mut t = begin();
        let exceptions: Vec<f64> = find(&view(&t).at(MEDIUM), &pair).iter().map(|one| one.value).collect();
        assert_eq!(exceptions, if exception { vec![from] } else { Vec::new() }, "{what}: the list Exceptions");
        key(&mut t, "ArrowLeft", json!({}));
        t.frames(60);
        assert_eq!(canvas(&t), from - 1.0, "{what}: the canvas after a key");
        stands(&t, &format!("{what}, a key"));
        t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
        t.frames(4);
        for place in ["canvas", "options bar", "Properties"] {
            check(&mut t, place, Rect::NOTHING, &to.to_string());
        }
        list(&mut t, "All pairs");
        for text in [to.to_string(), format!("={to}")] {
            check(&mut t, "list of pairs", Rect::NOTHING, &text);
        }

        let mut t = begin();
        key(&mut t, "G", json!({}));
        press(&mut t, "Right side");
        let room = large(&mut t, "Pairs");
        if exception {
            press(&mut t, "Show Exceptions");
        }
        check(&mut t, "large view", room, &to.to_string());
    }
}
