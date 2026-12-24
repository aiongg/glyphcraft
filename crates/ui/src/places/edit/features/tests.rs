#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_engine::Session;
use serde_json::json;

use super::*;
use crate::places::testing::{chord, element, font, go, key, masters, press, started, steps};
use crate::testing::TestApp;

fn list(features: &[&str]) -> Vec<String> {
    features.iter().map(|f| (*f).to_string()).collect()
}

#[test]
fn a_switch_writes_down_only_what_differs_from_the_default() {
    assert!(is_on(&[], "liga") && is_on(&[], "locl") && !is_on(&[], "ss01") && !is_on(&[], "aalt"));
    assert_eq!(turned(&[], "liga", false), list(&["-liga"]));
    assert_eq!(turned(&list(&["-liga", "aalt=2"]), "liga", true), list(&["aalt=2"]));
    assert_eq!(turned(&list(&["aalt=2"]), "aalt", false), list(&[]));
    assert!(is_on(&list(&["aalt=2"]), "aalt") && !is_on(&list(&["ss01", "-ss01"]), "ss01"));
}

/// The test font with a form of n and the feature `code` as ss01.
fn session(code: Option<&str>) -> Session {
    let mut s = font();
    s.execute("glyph.newGlyph", &json!({"name": "n.ss01", "unicodes": []})).unwrap();
    for master in masters(&s) {
        s.execute("path.addRectangle", &json!({"glyph": "n.ss01", "layer": master, "x": 40, "y": 0, "width": 300, "height": 400})).unwrap();
    }
    if let Some(code) = code {
        s.execute("font.features.addFeature", &json!({"tag": "ss01", "code": code})).unwrap();
    }
    s
}

/// Edit at n with the panel Features open.
fn panel(code: Option<&str>) -> TestApp {
    let mut t = started();
    t.app.session = session(code);
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.features", "show": true}}));
    settle(&mut t);
    t
}

/// Lets the preview fonts and trials that run beside the window end.
fn settle(t: &mut TestApp) {
    for _ in 0..60 {
        t.frames(1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// The glyphs of the lines on the canvas, and the features of the person's first text.
fn shown(t: &mut TestApp) -> (Vec<String>, Vec<String>) {
    let app = &mut t.app;
    let mut places = app.places.take().unwrap();
    let out = places.with(app, false, |place, _| crate::places::frame::work::whole("edit", place)).unwrap();
    app.places = Some(places);
    let of = |text: &Value| text["features"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()).collect();
    let texts = out["texts"]["texts"].as_array().unwrap();
    (texts.iter().map(|text| text["text"].as_str().unwrap().to_string()).collect(), of(&texts[0]))
}

/// Job: a feature on and off in the text at hand, with no undo step and nothing in the font.
#[test]
fn a_feature_is_switched_for_the_text_and_not_in_the_font() {
    let mut t = panel(Some("sub n by n.ss01;"));
    let (before, code) = (steps(&t), t.app.session.font().unwrap().features.clone());
    let switch = element(&mut t, "In this text: Stylistic Set 1");
    t.ok("ui.click", json!({"element": switch}));
    t.frames(4);
    assert_eq!(shown(&mut t).1, ["ss01"]);
    assert_eq!((steps(&t), &t.app.session.font().unwrap().features), (before, &code));
    press(&mut t, "Defaults");
    assert!(shown(&mut t).1.is_empty());
}

/// Job: a rule from the held letter: it is offered, kept as one step, and on in the text.
#[test]
fn a_rule_is_made_from_the_held_letter() {
    let mut t = panel(None);
    let before = steps(&t);
    press(&mut t, "Make a rule");
    press(&mut t, "Becomes: n.ss01");
    settle(&mut t);
    assert!(t.app.session.font().unwrap().features.features.is_empty(), "nothing is written before Keep");
    press(&mut t, "Keep rule");
    settle(&mut t);
    let features = &t.app.session.font().unwrap().features.features;
    assert!(features.len() == 1 && features[0].name == "ss01" && features[0].code.contains("sub n by n.ss01;"), "{features:?}");
    assert_eq!(steps(&t), before + 1);
    assert_eq!(shown(&mut t).1, ["ss01"]);
}

/// Keeps the offered lines and gives all texts.
fn kept(t: &mut TestApp) -> Vec<String> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let keep = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Keep").unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": keep}));
    t.frames(4);
    shown(t).0
}

/// The two lines have letters the rules of the feature take, also when no text of the font has them side by side.
#[test]
fn a_feature_shows_the_letters_its_rules_take() {
    let mut t = panel(Some("sub h h by n.ss01;"));
    press(&mut t, "Without and with: Stylistic Set 1");
    let texts = kept(&mut t);
    assert!(texts.iter().any(|text| text.contains("hh")), "{texts:?}");
}

/// A change far along a line would be out of view in the two lines: they begin with the word that has it.
#[test]
fn the_two_lines_begin_with_the_change_when_it_is_out_of_view() {
    let mut t = panel(Some("sub h h by n.ss01;"));
    key(&mut t, "t", json!({}));
    chord(&mut t, "a");
    t.ok("ui.text", json!({"text": "nonononono nonononono nohho no"}));
    key(&mut t, "Escape", json!({}));
    settle(&mut t);
    press(&mut t, "Without and with: Stylistic Set 1");
    let texts = kept(&mut t);
    assert!(texts.iter().any(|text| text == "nohho\nnohho"), "{texts:?}");
}
