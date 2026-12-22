//! The variation queries on files: Map Variation Coordinates through a compiled variable font's
//! axes, and Describe Variation Model for master locations given directly or by a designspace.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-engine-variations-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn close(v: &Value, expected: f64) -> bool {
    v.as_f64().is_some_and(|x| (x - expected).abs() < 1e-6)
}

/// The variable font of `export::TWO_MASTERS`: one axis, wght 400 to 700, no avar.
fn variable_font(dir: &std::path::Path) -> PathBuf {
    let source = dir.join("TestSans.glyphs");
    std::fs::write(&source, crate::export::TWO_MASTERS).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": source}));
    let out = dir.join("out");
    let r = run(&mut s, "file.exportVariable", json!({"destination": out, "timestamp": 0}));
    out.join(format!("{}.ttf", r["fonts"][0]["fileName"].as_str().unwrap()))
}

#[test]
fn map_coordinates_converts_between_user_and_normalized_space() {
    let dir = temp("map");
    let font = variable_font(&dir);
    let mut s = Session::new();

    let m = run(&mut s, "variations.mapCoordinates", json!({"font": font, "location": {"wght": 550}}));
    assert_eq!(m["to"], "normalized");
    assert!(close(&m["location"]["wght"], 0.5), "halfway from the default to the maximum: {m}");
    assert_eq!(m["axes"], json!(["wght"]), "{m}");
    let m = run(&mut s, "variations.mapCoordinates", json!({"font": font, "location": {"wght": 700}}));
    assert!(close(&m["location"]["wght"], 1.0), "{m}");
    let m = run(&mut s, "variations.mapCoordinates", json!({"font": font, "location": {"wght": 1000}}));
    assert!(close(&m["location"]["wght"], 1.0), "a value past the maximum is clamped: {m}");

    let m = run(&mut s, "variations.mapCoordinates", json!({"font": font, "location": {"wght": 0.5}, "from": "normalized"}));
    assert_eq!(m["to"], "user");
    assert!(close(&m["location"]["wght"], 550.0), "{m}");
    let m = run(&mut s, "variations.mapCoordinates", json!({"font": font, "location": {}, "allAxes": true}));
    assert!(close(&m["location"]["wght"], 0.0), "an axis not given is at its default: {m}");

    for p in [
        json!({"font": font, "location": {"opsz": 12}}),
        json!({"font": font, "location": {"wght": 500}, "from": "design"}),
        json!({"font": dir.join("missing.ttf"), "location": {"wght": 500}}),
    ] {
        assert!(s.execute("variations.mapCoordinates", &p).is_err(), "{p}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn describe_model_orders_the_masters_and_gives_each_its_support() {
    let mut s = Session::new();
    let locations = json!([{"wght": 0, "wdth": 0}, {"wght": 1, "wdth": 0}, {"wght": 0, "wdth": 1}, {"wght": 1, "wdth": 1}]);
    let m = run(&mut s, "variations.describeModel", json!({"locations": locations}));
    let mut axes: Vec<&str> = m["axes"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    axes.sort_unstable();
    assert_eq!(axes, ["wdth", "wght"], "{m}");
    let order: Vec<u64> = m["order"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    assert_eq!(order.len(), 4, "{m}");
    assert_eq!((order[0], order[3]), (0, 3), "the default first, the corner last: {m}");
    let supports = m["supports"].as_array().unwrap();
    assert_eq!(supports[0], json!({}), "the default master has no region: {m}");
    let corner = supports[3].as_object().unwrap();
    assert_eq!(corner.len(), 2, "the corner master spans both axes: {m}");
    for (_, region) in corner {
        let r: Vec<f64> = region.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        assert_eq!(r, [0.0, 1.0, 1.0], "{m}");
    }

    // A list of numbers names the axes in order; one location must be the default.
    let m = run(&mut s, "variations.describeModel", json!({"locations": [[0.0], [1.0], [-1.0]]}));
    assert_eq!(m["order"].as_array().unwrap().len(), 3, "{m}");
    assert!(s.execute("variations.describeModel", &json!({"locations": [[1.0], [0.5]]})).is_err(), "no default location");
    assert!(s.execute("variations.describeModel", &json!({})).is_err(), "nothing to describe");
}
