//! `font.info.rows`: the Font, Masters and Exports tabs' rows with editor kinds, mixed values and
//! refusals (H3.q.6).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::plist::{Dict, Str, Value as Plist};
use glyphcraft_model::{
    Axis, Extra, Font, Instance, Localized, Master, MetricDef, MetricValue, Param, PerAxis, Property, PropertyValue, StyleClass, metric,
};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Two masters (x-heights 500 and 540) and two static exports.
fn session() -> Session {
    session_with(|_| {})
}

/// [`session`]'s font after `edit`.
fn session_with(edit: impl FnOnce(&mut Font)) -> Session {
    let mut font = Font::new("Rows");
    font.metrics = vec![MetricDef::new(metric::X_HEIGHT)].into();
    let mut regular = font.masters[0].clone();
    regular.metric_values = glyphcraft_model::Keyed::as_read(vec![MetricValue { pos: 500.0, over: 10.0 }]);
    let bold = Master {
        id: "m02".into(),
        name: "Bold".into(),
        metric_values: glyphcraft_model::Keyed::as_read(vec![MetricValue { pos: 540.0, over: 10.0 }]),
        ..regular.clone()
    };
    font.masters = Arc::new(vec![regular, bold]);
    font.instances = Arc::new(vec![
        Instance { name: "Regular".into(), ..Default::default() },
        Instance { name: "Bold".into(), is_bold: true, ..Default::default() },
    ]);
    edit(&mut font);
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
            {"key": "designers", "value": [{"language": "not a language", "value": "Ana"}]},
            {"key": "designers", "value": [{"language": "dflt", "value": "Ana"}]},
        ]}),
    );
    let list = r["refusals"].as_array().unwrap();
    assert!(list[0]["message"].is_string() && list[1]["message"].is_null());
    assert!(list[2]["message"].is_string() && list[3]["message"].is_null());
    assert!(list[4]["message"].is_string() && list[5]["message"].is_null(), "a list of languages is checked too: {r}");
}

fn keys(rows: &Value) -> Vec<&str> {
    rows.as_array().unwrap().iter().map(|r| r["key"].as_str().unwrap()).collect()
}

fn text(t: &str) -> Plist {
    Plist::String(Str::new(t))
}

#[test]
fn the_masters_tab_lists_no_added_fields() {
    let mut s = session_with(|font| {
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].properties.0.push(Property { key: "designers".into(), value: PropertyValue::Single("Ana".into()), extra: Extra::new() });
    });
    let rows = run(&mut s, "font.info.rows", json!({"scope": "master", "targets": [0]}));
    assert_eq!(keys(&rows["general"]), ["name"]);
}

#[test]
fn a_variable_font_setting_first_shows_only_active_and_name() {
    let mut s = session_with(|font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
        let instances = Arc::make_mut(&mut font.instances);
        instances[0].location = PerAxis::as_read(vec![400.0]);
        instances.push(Instance {
            name: "VF".into(),
            kind: Some("variable".into()),
            weight_class: Some(StyleClass::Number(700.0)),
            location: PerAxis::as_read(vec![900.0]),
            ..Default::default()
        });
    });
    let first = run(&mut s, "font.info.rows", json!({"scope": "instance", "targets": [2]}));
    assert_eq!(keys(&first["general"]), ["name", "exports"]);
    assert_eq!(row(&first["general"], "name")["label"], "Name");
    assert_eq!(first["axes"], json!([]));
    // With a static entry first, the classes and coordinates read the static entries only.
    let mixed = run(&mut s, "font.info.rows", json!({"scope": "instance", "targets": [0, 2]}));
    assert_eq!(row(&mixed["general"], "name")["label"], "Style Name");
    assert_eq!(row(&mixed["general"], "weightClass")["value"], 400.0);
    assert_eq!(row(&mixed["general"], "weightClass")["mixed"], false);
    assert_eq!((mixed["axes"][0]["value"].as_f64(), mixed["axes"][0]["mixed"].as_bool()), (Some(400.0), Some(false)));
}

#[test]
fn built_in_fields_carry_their_cautions() {
    let mut s = session_with(|font| {
        font.family_name = "Rows Ä".into();
        Arc::make_mut(&mut font.instances)[0].weight_class = Some(StyleClass::Number(450.0));
    });
    let font = run(&mut s, "font.info.rows", json!({"scope": "font"}));
    assert_eq!(row(&font["general"], "familyName")["warnings"].as_array().map(Vec::len), Some(1));
    assert_eq!(row(&font["general"], "unitsPerEm")["warnings"], json!([]));
    let exports = run(&mut s, "font.info.rows", json!({"scope": "instance", "targets": [0, 1]}));
    let weight = row(&exports["general"], "weightClass");
    assert!(weight["warnings"][0].as_str().is_some_and(|w| w.contains("450")), "{weight}");
}

#[test]
fn an_unlisted_field_holding_languages_lists_them() {
    let mut s = session_with(|font| {
        let localized = vec![Localized { language: "dflt".into(), value: "X".into(), extra: Extra::new() }];
        let property = Property { key: "myNames".into(), value: PropertyValue::Localized(localized), extra: Extra::new() };
        Arc::make_mut(&mut font.info).properties.0.push(property);
    });
    let rows = run(&mut s, "font.info.rows", json!({"scope": "font"}));
    let r = row(&rows["general"], "myNames");
    assert_eq!(r["editor"]["kind"], "languages");
    assert_eq!(r["editor"]["languages"], json!([{"language": "dflt", "value": "X"}]));
}

/// Both masters link their metrics to the master named Bold; the second's parameter is switched off.
fn linked_masters() -> Session {
    session_with(|font| {
        for (at, master) in Arc::make_mut(&mut font.masters).iter_mut().enumerate() {
            let mut param = Param::new("Link Metrics With Master", text("Bold"));
            param.disabled = at == 1;
            master.params.0.push(param);
        }
    })
}

#[test]
fn a_parameter_switched_off_on_one_target_keeps_its_shared_value() {
    let mut s = linked_masters();
    let rows = run(&mut s, "font.info.rows", json!({"scope": "master", "targets": [0, 1]}));
    let r = row(&rows["params"], "Link Metrics With Master");
    assert_eq!((r["mixed"].as_bool(), r["value"].as_str()), (Some(false), Some("Bold")));
}

#[test]
fn a_master_menu_names_the_master_by_id() {
    let mut s = linked_masters();
    let rows = run(&mut s, "font.info.rows", json!({"scope": "master", "targets": [0]}));
    let editor = &row(&rows["params"], "Link Metrics With Master")["editor"];
    assert_eq!((editor["kind"].as_str(), editor["master"].as_str()), (Some("master"), Some("m02")));
}

#[test]
fn a_multi_choice_menu_reports_the_choices_it_has_on() {
    let mut s = session_with(|font| {
        let params = &mut Arc::make_mut(&mut font.instances)[0].params.0;
        params.push(Param::new("Webfont Formats", text("ttf\nwoff2")));
        params.push(Param::new("Webfont Formats", Plist::Dict(Dict::new())));
    });
    let rows = run(&mut s, "font.info.rows", json!({"scope": "instance", "targets": [0]}));
    let list = rows["params"].as_array().unwrap();
    assert_eq!((list[0]["editor"]["kind"].as_str(), list[0]["editor"]["on"].clone()), (Some("multiMenu"), json!(["TTF", "WOFF2"])));
    // A value that reads as no list shows as a summary.
    assert_eq!(list[1]["editor"]["kind"], "summary");
}

#[test]
fn a_metric_without_a_name_is_labelled_by_its_category() {
    let mut s = session();
    let rows = run(&mut s, "font.info.rows", json!({"scope": "master", "targets": [0]}));
    assert_eq!(rows["metrics"][0]["label"], "x-Height");
}

#[test]
fn targets_read_in_list_order() {
    let mut s = session();
    let rows = run(&mut s, "font.info.rows", json!({"scope": "instance", "targets": [1, 0, 1]}));
    assert_eq!(rows["targets"], json!([0, 1]));
    assert_eq!(row(&rows["general"], "name")["mixed"], true);
}

#[test]
fn more_counts_every_row_left_out() {
    let mut s = session_with(|font| {
        let params = &mut Arc::make_mut(&mut font.info).params.0;
        params.extend((0..700).map(|i| Param::new(format!("own {i}"), text("x"))));
    });
    let rows = run(&mut s, "font.info.rows", json!({"scope": "font"}));
    let shown = rows["params"].as_array().unwrap().len();
    assert_eq!(rows["more"].as_u64(), Some(700 - shown as u64));
}
