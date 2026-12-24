//! The tab Collisions of the panel Kerning.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

use super::form::exception;
use super::{held, kern, kern_by, run, started};
use crate::places::edit::frame::panels::PAIRS;
use crate::places::testing::{font, font_of, found, go, key, press};
use crate::testing::TestApp;

/// The pairs of the tab that touch, by their names.
fn touching(t: &mut TestApp) -> Vec<String> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let names = all["elements"].as_array().unwrap().iter().filter(|e| e["role"] == "button").filter_map(|e| e["label"].as_str());
    names.filter(|name| name.ends_with(", Touching")).map(str::to_string).collect()
}

/// The pair of the tab whose name starts with `name`.
fn cell(t: &mut TestApp, name: &str) -> Value {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let named =
        all["elements"].as_array().unwrap().iter().filter(|e| e["role"] == "button" && e["label"].as_str().is_some_and(|l| l.starts_with(name)));
    let first = named.min_by(|a, b| a["rect"][0].as_f64().unwrap().total_cmp(&b["rect"][0].as_f64().unwrap()));
    first.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].clone()
}

/// n before i and î, which kern as one group. The î reaches far to the left.
fn latin() -> Session {
    let mut s = font_of(&[0x6E, 0x69, 0xEE], &[]);
    s.execute("path.addRectangle", &json!({"glyph": "uni00EE", "x": -300, "y": 100, "width": 400, "height": 100})).unwrap();
    s.execute("kerning.setLeftGroup", &json!({"glyphs": ["uni0069", "uni00EE"], "group": "i"})).unwrap();
    s
}

/// Resh before alef and bet, read from right to left. The bet reaches far to the right.
fn hebrew() -> Session {
    let mut s = font_of(&[0x5E8, 0x5D0, 0x5D1], &[]);
    s.execute("path.addRectangle", &json!({"glyph": "uni05D1", "x": 300, "y": 100, "width": 700, "height": 100})).unwrap();
    s.execute("kerning.setRightGroup", &json!({"glyphs": ["uni05D0", "uni05D1"], "group": "alef"})).unwrap();
    s
}

fn shown(session: Session, first: &str, second: &str) -> TestApp {
    let mut t = started(session, first, second);
    press(&mut t, "Collisions");
    t
}

/// An accented letter that collides is found although the plain one of its group stands free, in both directions.
#[test]
fn a_letter_of_the_group_that_collides_is_red_and_counted() {
    for (session, first, second, free, collides) in
        [(latin(), "uni006E", "uni0069", 'i', 'î'), (hebrew(), "uni05E8", "uni05D0", '\u{5D0}', '\u{5D1}')]
    {
        let mut t = shown(session, first, second);
        let bad = touching(&mut t);
        let pair = bad.first().and_then(|name| name.split(' ').next()).unwrap_or_default();
        assert!(bad.len() == 1 && pair.contains(collides) && !pair.contains(free), "{bad:?}");
        press(&mut t, "All");
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let cells =
            all["elements"].as_array().unwrap().iter().filter(|e| e["role"] == "button" && e["label"].as_str().is_some_and(|l| l.contains(free)));
        assert!(cells.count() >= 1, "{collides}: the one that stands free is among all");
        press(&mut t, "Touching");
        // Kerned far enough apart nothing touches any more, and the panel follows.
        kern_by(&mut t, "800");
        let free = t.frames.texts().iter().any(|run| run.text.starts_with("No collisions for "));
        assert_eq!((touching(&mut t), free), (Vec::new(), true), "{collides}");
    }
}

/// A press holds the pair with Kern on, whatever tool was on, and Properties makes an exception of it. With another tool
/// the panel is there once one brings it in front.
#[test]
fn a_press_holds_the_pair_and_properties_make_an_exception() {
    let mut t = shown(latin(), "uni006E", "uni0069");
    go(&mut t, json!({"place": "edit", "tool": "select"}));
    run(&mut t, "window.togglePanel", json!({"panel": PAIRS.id(), "show": true}));
    let id = cell(&mut t, "nî");
    t.ok("ui.click", json!({"element": id}));
    t.frames(6);
    assert_eq!(t.app.places.as_ref().unwrap().first.made["edit"].held_tool(), "kern");
    assert_eq!(held(&mut t), "nî");
    exception(&mut t, "Second glyph");
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern(&t, "uni006E", "uni00EE", 0), kern(&t, "uni006E", "uni0069", 0)), (Some(1.0), None));
}

/// A brings the tab in front, and A once more the pairs.
#[test]
fn a_shows_the_collisions_and_then_the_pairs() {
    let mut t = started(font(), "n", "o");
    for shows in [true, false] {
        key(&mut t, "A", json!({}));
        t.frames(3);
        assert_eq!(found(&mut t, "Near").is_some(), shows);
        assert!(t.app.view.panel_shows(PAIRS));
    }
}
