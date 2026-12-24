//! Alternates, in-between drawings and the menu of a drawing, driven the way a person does. The row of weights is Light
//! at 100, Medium at 500, which is calculated, and Bold at 900.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_model::Layer;
use serde_json::json;

use crate::places::testing::{chord, element, enter, every_row_works, found, go, press, started, steps};
use crate::testing::TestApp;

const BOLD: u64 = 2;
const MEDIUM: u64 = 1;

fn at(weight: u64) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": weight}));
    t
}

fn layers(t: &TestApp) -> Vec<Layer> {
    t.app.session.font().unwrap().glyph("n").unwrap().layers.clone()
}

/// From and to of each alternate of n.
fn ranges(t: &TestApp) -> Vec<(Option<f64>, Option<f64>)> {
    let layers = layers(t);
    layers.iter().filter_map(|l| l.info.attrs.axis_rules.first()).map(|r| (r.min, r.max)).collect()
}

/// Opens the menu of the row whose name starts with `row`, and picks each of `picks` in turn, by its whole name: buttons
/// of the pane behind the menu begin alike.
fn pick(t: &mut TestApp, row: &str, picks: &[&str]) {
    let id = element(t, row);
    t.ok("ui.click", json!({"element": id, "button": "right"}));
    t.frames(4);
    for name in picks {
        let all = t.ok("ui.elements", json!({"limit": 1000}));
        let found = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == *name);
        let id = found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].clone();
        t.ok("ui.click", json!({"element": id}));
        t.frames(4);
    }
}

#[test]
fn an_alternate_is_made_for_every_drawing_and_its_range_is_changed_in_one_step() {
    let mut t = at(BOLD);
    let done = steps(&t);
    press(&mut t, "New layer");
    press(&mut t, "Add alternate");
    t.frames(4);
    assert_eq!((ranges(&t), steps(&t)), (vec![(Some(900.0), None); 2], done + 1));
    assert!(found(&mut t, "Alternate: Weight \u{2265} 900").is_some(), "it is listed");
    enter(&mut t, "From: Weight", "600");
    enter(&mut t, "To: Weight", "800");
    assert_eq!((ranges(&t), steps(&t)), (vec![(Some(600.0), Some(800.0)); 2], done + 3));
    // From above To, a place outside the axis and what is no number change nothing.
    enter(&mut t, "From: Weight", "850");
    enter(&mut t, "To: Weight", "50");
    enter(&mut t, "To: Weight", "wide");
    assert_eq!((ranges(&t), steps(&t)), (vec![(Some(600.0), Some(800.0)); 2], done + 3));
    chord(&mut t, "z");
    assert_eq!(ranges(&t), [(Some(600.0), None); 2]);
    press(&mut t, "Delete drawing");
    assert!(ranges(&t).is_empty(), "it goes in every weight");
}

#[test]
fn an_in_between_drawing_made_at_a_calculated_weight_shows_with_its_place() {
    let mut t = at(MEDIUM);
    press(&mut t, "New layer");
    press(&mut t, "Add in-between");
    t.frames(8);
    let place = |t: &TestApp| layers(t).iter().find_map(|l| l.info.attrs.coordinates.first().copied().flatten());
    assert_eq!(place(&t), Some(500.0));
    enter(&mut t, "Place: Weight", "400");
    assert_eq!(place(&t), Some(400.0));
}

#[test]
fn a_right_click_turns_renames_and_deletes_a_version_in_every_weight() {
    let mut t = at(BOLD);
    let before = layers(&t).len();
    press(&mut t, "Keep version");
    pick(&mut t, "Version 1", &["Turn into", "Alternate"]);
    t.frames(4);
    assert_eq!((layers(&t).len(), ranges(&t).len()), (before + 2, 2));
    pick(&mut t, "Alternate: Weight", &["Turn into", "Version"]);
    assert!(ranges(&t).is_empty());
    let named = |t: &TestApp, name: &str| layers(t).iter().filter(|l| l.info.name.as_deref() == Some(name)).count();
    assert_eq!(named(&t, "Version 1"), 2);
    pick(&mut t, "Version 1", &["Rename"]);
    t.ok("ui.key", json!({"key": "a", "cmd": true}));
    t.ok("ui.text", json!({"text": "Short bar"}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
    assert_eq!(named(&t, "Short bar"), 2);
    pick(&mut t, "Short bar", &["Delete"]);
    assert_eq!(layers(&t).len(), before);
}

#[test]
fn every_row_of_the_menus_of_layers_does_something() {
    every_row_works(|| at(BOLD), |t| press(t, "New layer"));
    let version = || {
        let mut t = at(BOLD);
        press(&mut t, "Keep version");
        t
    };
    every_row_works(version, |t| pick(t, "Version 1", &[]));
}
