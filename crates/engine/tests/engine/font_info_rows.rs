//! `font.info.rows`: the Font, Masters and Exports tabs' rows with editor kinds, mixed values and
//! refusals (H3.q.6).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Font, Instance, Master, MetricDef, MetricValue, metric};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Two masters (x-heights 500 and 540) and two static exports.
fn session() -> Session {
    let mut font = Font::new("Rows");
    font.metrics = Arc::new(vec![MetricDef::new(metric::X_HEIGHT)]);
    let mut regular = font.masters[0].clone();
    regular.metric_values = vec![MetricValue { pos: 500.0, over: 10.0 }];
    let bold = Master { id: "m02".into(), name: "Bold".into(), metric_values: vec![MetricValue { pos: 540.0, over: 10.0 }], ..regular.clone() };
    font.masters = Arc::new(vec![regular, bold]);
    font.instances = Arc::new(vec![
        Instance { name: "Regular".into(), ..Default::default() },
        Instance { name: "Bold".into(), is_bold: true, ..Default::default() },
    ]);
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn row<'a>(rows: &'a Value, key: &str) -> &'a Value {
    rows.as_array().unwrap().iter().find(|r| r["key"] == key).unwrap_or_else(|| panic!("no row {key} in {rows}"))
}

#[test]
fn masters_with_different_x_heights_give_a_mixed_metric() {
    let mut s = session();
    let both = run(&mut s, "font.info.rows", json!({"scope": "master", "targets": [0, 1]}));
    let x = &both["metrics"][0];
    assert_eq!((x["mixed"].as_bool(), x["position"].is_null(), x["zone"].as_f64()), (Some(true), true, Some(10.0)));
    assert_eq!(row(&both["general"], "name")["mixed"], true);
    assert!(row(&both["general"], "name")["value"].is_null());
    let one = run(&mut s, "font.info.rows", json!({"scope": "master", "targets": ["m02"]}));
    assert_eq!(one["metrics"][0]["position"], 540.0);
    assert_eq!(one["metrics"][0]["mixed"], false);
    assert_eq!(one["targets"], json!([1]));
}

#[test]
fn a_parameter_with_values_reports_its_choices() {
    let mut s = session();
    run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Post Table Type", "value": 3}));
    let rows = run(&mut s, "font.info.rows", json!({"scope": "font"}));
    let r = row(&rows["params"], "Post Table Type");
    assert_eq!(r["editor"]["kind"], "menu");
    assert_eq!(r["editor"]["choices"], json!(["2", "3"]));
    assert_eq!(r["value"], 3);
    assert_eq!(r["removable"], true);
    // Built-in fields come first and cannot be removed.
    assert_eq!(rows["general"][0]["key"], "familyName");
    assert_eq!(row(&rows["general"], "unitsPerEm")["editor"]["kind"], "number");
    assert_eq!(row(&rows["general"], "unitsPerEm")["removable"], false);
}

#[test]
fn a_localized_field_lists_its_languages() {
    let mut s = session();
    run(&mut s, "font.info.addField", json!({"scope": "font", "key": "designers", "value": "Ana"}));
    run(&mut s, "font.info.setLocalizedValue", json!({"scope": "font", "key": "designers", "language": "DEU", "value": "Anna"}));
    let rows = run(&mut s, "font.info.rows", json!({"scope": "font"}));
    let r = row(&rows["general"], "designers");
    assert_eq!(r["editor"]["kind"], "languages");
    assert_eq!(r["editor"]["languages"], json!([{"language": "dflt", "value": "Ana"}, {"language": "DEU", "value": "Anna"}]));
}

#[test]
fn exports_rows_mix_flags_and_holders() {
    let mut s = session();
    run(&mut s, "font.customParameters.add", json!({"scope": "instance", "targets": ["Bold"], "name": "Webfont Formats", "value": ["TTF"]}));
    let rows = run(&mut s, "font.info.rows", json!({"scope": "instance", "targets": [0, 1]}));
    assert_eq!(row(&rows["general"], "isBold")["mixed"], true);
    assert_eq!(row(&rows["general"], "weightClass")["editor"]["kind"], "menu");
    assert_eq!(row(&rows["general"], "weightClass")["value"], 400.0);
    let p = row(&rows["params"], "Webfont Formats");
    assert_eq!((p["editor"]["kind"].as_str(), p["holders"].clone()), (Some("multiMenu"), json!([1])));
    assert_eq!(p["editor"]["choices"], json!(["TTF", "EOT", "WOFF", "WOFF2"]));
}

#[test]
fn candidate_values_get_the_refusal_a_set_would() {
    let mut s = session();
    let r = run(
        &mut s,
        "font.info.rows",
        json!({"scope": "font", "check": [
            {"key": "unitsPerEm", "value": "15"},
            {"key": "unitsPerEm", "value": 1000},
            {"key": "Post Table Type", "kind": "param", "value": "x"},
            {"key": "Post Table Type", "kind": "param", "value": 2},
        ]}),
    );
    let list = r["refusals"].as_array().unwrap();
    assert!(list[0]["message"].is_string() && list[1]["message"].is_null());
    assert!(list[2]["message"].is_string() && list[3]["message"].is_null());
}
