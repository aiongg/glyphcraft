//! The tab Collisions of the panel Kerning.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

use super::form::exception;
use super::{held, kern, kern_by, run, started};
use crate::places::edit::frame::panels::PAIRS;
use crate::places::edit::texts::RECORD;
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

/// The tab, looking at `scope`.
fn shown(session: Session, first: &str, second: &str, scope: &str) -> TestApp {
    let mut t = started(session, first, second);
    press(&mut t, "Collisions");
    press(&mut t, "Which pairs");
    // The menu bar has a Font too: the row of the list that opened stands lowest.
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let rows = all["elements"].as_array().unwrap().iter().filter(|e| e["role"].as_str().is_some_and(|r| r.starts_with("menuItem")));
    let top = |e: &&Value| e["rect"][1].as_f64().unwrap_or(f64::MIN);
    let row = rows.filter(|e| e["label"] == scope).max_by(|a, b| top(a).total_cmp(&top(b))).unwrap_or_else(|| panic!("no {scope} in {all}"));
    t.ok("ui.click", json!({"element": row["id"]}));
    t.frames(4);
    t
}

fn says(t: &TestApp, words: &str) -> bool {
    t.frames.texts().iter().any(|run| run.text == words)
}

/// Runs frames until `there` holds: the font is looked at on another thread.
fn wait(t: &mut TestApp, there: impl Fn(&mut TestApp) -> bool) {
    for _ in 0..600 {
        if there(t) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        t.frames(2);
    }
    panic!("nothing came: {:?}", t.frames.texts().iter().map(|run| run.text.clone()).collect::<Vec<_>>());
}

/// The tab begins with every pair of the line, not only the held one: n and i stand free, i and î collide. Every pair has its
/// gap, and a press on one takes it in that line.
#[test]
fn the_line_is_looked_at_as_a_whole() {
    let mut s = latin();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "niî", "size": 200.0}]}})).unwrap();
    let mut t = started(s, "uni006E", "uni0069");
    let line = t.ok("ui.inspect", json!({}))["editText"].clone();
    press(&mut t, "Collisions");
    assert_eq!(touching(&mut t), ["iî \u{2212}250, Touching"]);
    assert!(says(&t, "Gap"));
    press(&mut t, "All");
    cell(&mut t, "ni 100");
    let id = cell(&mut t, "iî");
    t.ok("ui.click", json!({"element": id}));
    t.frames(6);
    assert_eq!((held(&mut t), t.ok("ui.inspect", json!({}))["editText"].clone()), ("iî".to_string(), line));
    press(&mut t, "Touching");
    kern_by(&mut t, "800");
    assert_eq!((touching(&mut t), says(&t, "No collisions in line")), (Vec::new(), true));
}

/// Every kerned pair of the font is looked at with the accented forms of its groups, also one that stands in no line, and no
/// pair without kerning. A press shows it, and the search follows a change.
#[test]
fn the_font_is_looked_at_beside_the_window() {
    let pairs = [
        (latin(), ["uni006E", "uni0069"], json!({"left": "uni006E", "right": "@i", "value": -10}), "nî", "\u{2212}260"),
        (
            hebrew(),
            ["uni05E8", "uni05D0"],
            json!({"left": "uni05E8", "right": "@alef", "value": -10, "direction": "rtl"}),
            "\u{5E8}\u{5D1}",
            "\u{2212}460",
        ),
    ];
    for (mut session, [first, second], pair, collides, gap) in pairs {
        session.execute("kerning.setPair", &pair).unwrap();
        let mut t = shown(session, first, second, "Font");
        wait(&mut t, |t| !touching(t).is_empty());
        assert_eq!(touching(&mut t), [format!("{collides} {gap}, Touching")]);
        let id = cell(&mut t, collides);
        t.ok("ui.click", json!({"element": id}));
        t.frames(6);
        assert_eq!(held(&mut t), collides);
        kern_by(&mut t, "800");
        wait(&mut t, |t| says(t, "No collisions in font"));
        assert_eq!(touching(&mut t), Vec::<String>::new());
    }
}

/// n and i as they are drawn are not far apart. Kerned far apart they are, in the line and in the whole font.
#[test]
fn a_pair_much_too_far_apart_is_found() {
    for scope in ["Line", "Font"] {
        let mut s = latin();
        s.execute("kerning.setPair", &json!({"left": "uni006E", "right": "uni0069", "value": 700})).unwrap();
        let mut t = shown(s, "uni006E", "uni0069", scope);
        press(&mut t, "Far");
        wait(&mut t, |t| found(t, "ni 800").is_some());
        press(&mut t, "Touching");
        assert!(found(&mut t, "ni 800").is_none(), "{scope}");
    }
    let mut t = started(latin(), "uni006E", "uni0069");
    press(&mut t, "Collisions");
    press(&mut t, "Far");
    assert!(says(&t, "No pairs far apart"));
}

/// Without kerning there is nothing to look at in the font, which is not the same as no collision.
#[test]
fn a_font_without_kerning_has_no_pairs() {
    let mut t = shown(latin(), "uni006E", "uni0069", "Font");
    wait(&mut t, |t| says(t, "No pairs"));
}

/// An accented letter that collides is found although the plain one of its group stands free, in both directions.
#[test]
fn a_letter_of_the_group_that_collides_is_red_and_counted() {
    for (session, first, second, free, collides) in
        [(latin(), "uni006E", "uni0069", 'i', 'î'), (hebrew(), "uni05E8", "uni05D0", '\u{5D0}', '\u{5D1}')]
    {
        let mut t = shown(session, first, second, "Pair");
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
        let free = t.frames.texts().iter().any(|run| run.text.starts_with("No collisions in pair "));
        assert_eq!((touching(&mut t), free), (Vec::new(), true), "{collides}");
    }
}

/// A press holds the pair with Kern on, whatever tool was on, and Properties makes an exception of it. With another tool
/// the panel is there once one brings it in front.
#[test]
fn a_press_holds_the_pair_and_properties_make_an_exception() {
    let mut t = shown(latin(), "uni006E", "uni0069", "Pair");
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
