//! `axisMappings.points`, `axisMappings.suggestPoint` and `font.crossAxisMappings.draft`: what the axis mapping and
//! cross-axis mapping windows read, as queries.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A font with the Weight axis and two masters, Regular at 0 and Bold at 100, and no stored mapping.
fn session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold", "axes": {"wght": 100}}));
    s
}

fn pairs(points: &Value) -> Vec<(f64, f64)> {
    points.as_array().unwrap().iter().map(|p| (p["external"].as_f64().unwrap(), p["internal"].as_f64().unwrap())).collect()
}

#[test]
fn without_a_stored_map_the_points_come_from_the_masters_and_a_new_one_goes_halfway() {
    let mut s = session();
    let out = run(&mut s, "axisMappings.points", json!({"axis": "wght"}));
    assert_eq!(out["source"], "implied", "{out}");
    assert_eq!(pairs(&out["points"]), vec![(0.0, 0.0), (100.0, 100.0)]);
    let next = run(&mut s, "axisMappings.suggestPoint", json!({"axis": "wght"}));
    assert_eq!((next["internal"].as_f64().unwrap(), next["external"].as_f64().unwrap()), (50.0, 50.0), "{next}");

    run(&mut s, "axisMappings.addPoint", json!({"axis": "wght", "internal": 50, "external": 30}));
    let stored = run(&mut s, "axisMappings.points", json!({"axis": "wght"}));
    assert_eq!(stored["source"], "font", "{stored}");
    assert_eq!(pairs(&stored["points"]), vec![(0.0, 0.0), (30.0, 50.0), (100.0, 100.0)]);
    let last = run(&mut s, "axisMappings.suggestPoint", json!({"axis": "wght", "selected": 2}));
    assert_eq!(last["internal"].as_f64().unwrap(), 75.0, "the last point pairs with the one before it: {last}");
    assert!(s.execute("axisMappings.suggestPoint", &json!({"axis": "wght", "selected": 3})).is_err());
    assert!(s.execute("axisMappings.points", &json!({"axis": "wdth"})).is_err(), "no such axis");
}

#[test]
fn a_suggested_point_between_neighbouring_whole_numbers_can_be_added() {
    let mut s = session();
    run(&mut s, "axisMappings.addPoint", json!({"axis": "wght", "internal": 1, "external": 30}));
    let next = run(&mut s, "axisMappings.suggestPoint", json!({"axis": "wght"}));
    assert_eq!(next["internal"].as_f64(), Some(0.5), "between 0 and 1: {next}");
    let added = run(&mut s, "axisMappings.addPoint", json!({"axis": "wght", "internal": next["internal"]}));
    assert_eq!(pairs(&added["points"]), vec![(0.0, 0.0), (15.0, 0.5), (30.0, 1.0), (100.0, 100.0)]);
}

#[test]
fn cross_axis_draft_cards_go_back_into_set_cross_axis_mappings() {
    let mut s = session();
    run(&mut s, "font.axes.add", json!({"name": "Width", "value": 0}));
    let empty = run(&mut s, "font.crossAxisMappings.draft", json!({}));
    assert_eq!(empty["cards"], json!([]), "{empty}");
    let blank = &empty["newCard"]["input"];
    assert_eq!(blank.as_array().unwrap().len(), 2, "one cell per axis: {empty}");
    assert!(blank.as_array().unwrap().iter().all(|c| c["on"] == false));

    let wdth = empty["axes"][1]["tag"].clone();
    let card = json!({
        "description": "",
        "input": [{"axis": "wght", "on": true, "value": 100}, {"axis": wdth, "on": false, "value": 0}],
        "output": [{"axis": "wght", "on": false, "value": 0}, {"axis": wdth, "on": true, "value": 50}],
    });
    run(&mut s, "font.setCrossAxisMappings", json!({"mappings": [card]}));
    let draft = run(&mut s, "font.crossAxisMappings.draft", json!({}));
    let cards = draft["cards"].as_array().unwrap();
    assert_eq!(cards.len(), 1, "{draft}");
    assert_eq!(cards[0]["input"][0], json!({"axis": "wght", "on": true, "value": 100.0}));
    assert_eq!(cards[0]["input"][1]["on"], false, "an axis the mapping leaves out is off: {draft}");
    assert_eq!(cards[0]["output"][1]["value"], 50.0);
    let off = json!({"input": [{"axis": "wght", "on": false, "value": 1}], "output": [{"axis": "wght", "on": true, "value": 1}]});
    assert!(s.execute("font.setCrossAxisMappings", &json!({"mappings": [off]})).is_err(), "a side with every axis off names none");
}
