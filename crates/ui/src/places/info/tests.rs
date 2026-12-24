//! Font Info, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_engine::fontinfo::Scope;
use serde_json::{Value, json};

use super::{OWN, Page, Where, asked};
use crate::places::testing::{chord, element, enter, found, key, press, started, steps};
use crate::testing::TestApp;

fn open(params: Value) -> TestApp {
    let mut t = started();
    t.ok("engine.execute", json!({"command": "font.info", "params": params}));
    t.frames(5);
    t
}

/// Types into what has the keyboard, in place of what is there.
fn write(t: &mut TestApp, text: &str) {
    chord(t, "a");
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
}

fn property(t: &TestApp, key: &str) -> String {
    t.app.session.font().unwrap().info.properties.value(key).unwrap_or_default().to_string()
}

fn shows(t: &TestApp) -> bool {
    t.app.places.as_ref().unwrap().info.open
}

#[test]
fn a_field_stands_on_one_page_and_parameters_keep_their_names() {
    for (at, (_, key, ..)) in OWN.iter().enumerate() {
        assert!(OWN.iter().skip(at + 1).all(|(_, other, ..)| other != key), "{key}");
    }
    assert!(glyphcraft_engine::fontinfo::catalog::lookup("fsType").is_some_and(|spec| !spec.summary.is_empty()));
}

/// What the buttons of the page Font lead to shows in the window under Font Info, which closes.
#[test]
fn heights_and_axes_close_the_window_and_show_with_the_masters() {
    for (button, row) in [("Heights…", "Master Regular"), ("Axes…", "Style Medium")] {
        let mut t = open(json!({"page": "font"}));
        assert!(shows(&t));
        press(&mut t, button);
        t.frames(3);
        assert!(!shows(&t), "{button}");
        assert_eq!(t.app.places.as_ref().unwrap().first.place, "weights");
        assert!(found(&mut t, row).is_some(), "{row}");
    }
}

/// What stands with the drawings is found from Font Info too, first and by the words of other apps; the window closes for it.
#[test]
fn what_font_info_does_not_hold_is_found_from_its_search() {
    for (typed, row) in [("x-height", "Master Regular"), ("cap height", "Master Regular"), ("axis", "Style Medium")] {
        let mut t = open(json!({}));
        enter(&mut t, "Search all fields", typed);
        t.frames(3);
        assert!(!shows(&t), "{typed}");
        assert_eq!(t.app.places.as_ref().unwrap().first.place, "weights");
        assert!(found(&mut t, row).is_some(), "{typed}");
    }
    let mut t = open(json!({}));
    enter(&mut t, "Search all fields", "master");
    t.frames(3);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "weights");
}

/// Tabs without a page stay with the older panel; the name a check gives a field leads to that field.
#[test]
fn the_command_leads_to_a_page_or_to_the_older_panel() {
    let at = |params: Value| asked(&params).unwrap();
    assert_eq!(at(json!({})), Some(Where::default()));
    for tab in ["masters", "exports", "features"] {
        assert_eq!(at(json!({ "tab": tab })), None, "{tab}");
    }
    assert_eq!(at(json!({"tab": "other"})).unwrap().page, Some(Page::Font));
    assert_eq!(at(json!({"key": "openTypeOS2VendorID"})).unwrap().page, Some(Page::Credits));
    let checked = at(json!({"tab": "masters", "field": "master.customParameters.vheaVertAscender"})).unwrap();
    assert_eq!((checked.page, checked.scope, checked.key.as_str()), (Some(Page::More), Some(Scope::Master), "vheaVertAscender"));
    assert_eq!(at(json!({"tab": "font", "field": "font.axes"})).unwrap().page, Some(Page::Names));
    for wrong in [json!({"page": "x"}), json!({"tab": "x"}), json!({"scope": "x"}), json!({"key": "no such field"})] {
        assert!(asked(&wrong).is_err(), "{wrong}");
    }
}

#[test]
fn a_name_typed_in_the_window_is_one_step() {
    let mut t = open(json!({}));
    let (before, name) = (steps(&t), t.app.session.font().unwrap().family_name.clone());
    enter(&mut t, "Family name", "Harbor");
    assert_eq!((t.app.session.font().unwrap().family_name.as_str(), steps(&t)), ("Harbor", before + 1));
    chord(&mut t, "z");
    assert_eq!(t.app.session.font().unwrap().family_name, name);
    assert!(shows(&t));
}

/// What cannot be taken is said at its field, and changes nothing.
#[test]
fn a_wrong_number_is_said_at_its_field() {
    let mut t = open(json!({"page": "font"}));
    let before = steps(&t);
    enter(&mut t, "Subdivision", "x");
    let field = found(&mut t, "Subdivision").unwrap();
    let why = t.frames.texts().iter().find(|x| x.text == "A number").map(|x| x.rect).unwrap();
    assert!(why.top() >= field.top() && why.top() < field.bottom() + 24.0, "{field:?} {why:?}");
    assert_eq!(steps(&t), before);
    enter(&mut t, "Units", "2000");
    assert_eq!(t.app.session.font().unwrap().units_per_em, 2000);
}

/// The way to a field that lies far down brings it into view.
#[test]
fn embedding_is_chosen_by_its_name() {
    let mut t = open(json!({"key": "fsType"}));
    press(&mut t, "Embedding");
    press(&mut t, "Restricted");
    let value = format!("{:?}", t.app.session.font().unwrap().info.params.get("fsType"));
    assert!(value.contains('1'), "{value}");
}

/// Another app's word finds the field, Return goes there, and it has the keyboard.
#[test]
fn the_search_goes_to_a_field() {
    let mut t = open(json!({}));
    enter(&mut t, "Search all fields", "vendor url");
    t.frames(3);
    write(&mut t, "https://example.org");
    assert_eq!(property(&t, "manufacturerURL"), "https://example.org");
}

#[test]
fn search_opens_the_window_at_a_field() {
    let mut t = started();
    chord(&mut t, "k");
    t.ok("ui.text", json!({"text": "fstype"}));
    t.frames(3);
    key(&mut t, "Return", json!({}));
    t.frames(4);
    assert!(shows(&t));
    element(&mut t, "Embedding");
}

/// A parameter is found by the name another format gives it, added to the style, and its value typed in its row.
#[test]
fn a_parameter_is_added_to_a_style_by_name() {
    let mut t = open(json!({"page": "more", "scope": "instance"}));
    enter(&mut t, "Search or add", "openTypeOS2TypoAscender");
    press(&mut t, "Add typoAscender");
    let value = |t: &TestApp| format!("{:?}", t.app.session.font().unwrap().instances[0].params.get("typoAscender"));
    assert_ne!(value(&t), "None");
    // The row has the parameter's name too, and in its middle the switch that turns it off.
    let numbers = t.ok("ui.elements", json!({"role": "spinButton", "prefix": "typoAscender"}));
    t.ok("ui.click", json!({"element": numbers["elements"][0]["id"]}));
    t.frames(3);
    write(&mut t, "812");
    assert!(value(&t).contains("812"), "{}", value(&t));
    assert!(t.app.session.font().unwrap().info.params.get("typoAscender").is_none());
}

/// While the window is in front, plain keys are not the place's behind it, and Escape closes the window alone.
#[test]
fn escape_closes_the_window_and_leaves_the_place() {
    let mut t = open(json!({}));
    let place = |t: &TestApp| t.app.places.as_ref().unwrap().first.place;
    let before = place(&t);
    key(&mut t, "K", json!({}));
    assert_eq!((place(&t), shows(&t)), (before, true));
    key(&mut t, "Escape", json!({}));
    assert_eq!((place(&t), shows(&t)), (before, false));
}
