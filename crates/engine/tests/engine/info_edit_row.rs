//! `font.info.editRow` and `project.editRow`: one Font Info row edit as the commands that make it, in one undo step
//! (H11.info.1).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Font, Master};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Three masters: Regular (m01), Medium (m02) and Bold (m03).
fn session() -> Session {
    let mut font = Font::new("Rows");
    let regular = font.masters[0].clone();
    let medium = Master { id: "m02".into(), name: "Medium".into(), ..regular.clone() };
    let bold = Master { id: "m03".into(), name: "Bold".into(), ..regular.clone() };
    font.masters = Arc::new(vec![regular, medium, bold]);
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn row<'a>(rows: &'a Value, key: &str) -> &'a Value {
    rows.as_array().unwrap().iter().find(|r| r["key"] == key).unwrap_or_else(|| panic!("no row {key} in {rows}"))
}

fn param_on(s: &mut Session, master: usize, name: &str) -> Value {
    let rows = run(s, "font.info.rows", json!({"scope": "master", "targets": [master]}));
    rows["params"].as_array().unwrap().iter().find(|r| r["key"] == name).map_or(Value::Null, |r| r["value"].clone())
}

#[test]
fn a_localized_field_changes_language_in_one_undo_step() {
    let mut s = session();
    run(&mut s, "font.info.addField", json!({"scope": "font", "key": "designers", "value": "Ana"}));
    run(&mut s, "font.info.setLocalizedValue", json!({"scope": "font", "key": "designers", "language": "DEU", "value": "Anna"}));
    let edit =
        json!({"scope": "font", "row": {"kind": "field", "key": "designers"}, "edit": {"kind": "changeLanguage", "language": "DEU", "to": "FRA"}});
    let out = run(&mut s, "font.info.editRow", edit);
    assert_eq!(out["changed"], true, "{out}");
    let languages = |s: &mut Session| row(&run(s, "font.info.rows", json!({"scope": "font"}))["general"], "designers")["editor"]["languages"].clone();
    assert_eq!(languages(&mut s), json!([{"language": "dflt", "value": "Ana"}, {"language": "FRA", "value": "Anna"}]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(languages(&mut s), json!([{"language": "dflt", "value": "Ana"}, {"language": "DEU", "value": "Anna"}]));
}

/// Choosing a language that has a text already must not drop that text, and a new one starts with a copy of the main text.
#[test]
fn a_language_is_chosen_once_and_starts_with_the_main_text() {
    let mut s = session();
    run(&mut s, "font.info.addField", json!({"scope": "font", "key": "designers", "value": "Ana"}));
    run(&mut s, "font.info.setLocalizedValue", json!({"scope": "font", "key": "designers", "language": "FRA", "value": "Anne"}));
    let edit = |edit: Value| json!({"scope": "font", "row": {"kind": "field", "key": "designers"}, "edit": edit});
    run(&mut s, "font.info.editRow", edit(json!({"kind": "addLanguage", "language": "DEU"})));
    let languages = |s: &mut Session| row(&run(s, "font.info.rows", json!({"scope": "font"}))["general"], "designers")["editor"]["languages"].clone();
    let all = json!([{"language": "dflt", "value": "Ana"}, {"language": "FRA", "value": "Anne"}, {"language": "DEU", "value": "Ana"}]);
    assert_eq!(languages(&mut s), all);
    for again in [json!({"kind": "changeLanguage", "language": "DEU", "to": "FRA"}), json!({"kind": "addLanguage", "language": "FRA"})] {
        assert!(s.execute("font.info.editRow", &edit(again.clone())).is_err(), "{again}");
        assert_eq!(languages(&mut s), all);
    }
}

#[test]
fn typed_text_for_a_number_parameter_is_stored_as_a_number() {
    let mut s = session();
    run(&mut s, "font.customParameters.add", json!({"scope": "master", "targets": [0], "name": "blueFuzz", "value": 1}));
    let edit = json!({"scope": "master", "targets": [0], "row": {"kind": "param", "key": "blueFuzz"}, "edit": {"kind": "value", "value": "12"}});
    let out = run(&mut s, "font.info.editRow", edit);
    assert_eq!(out["steps"][0]["params"]["value"], json!(12), "{out}");
    assert_eq!(param_on(&mut s, 0, "blueFuzz").as_f64(), Some(12.0));
    // The minor version takes typed text as a number too.
    let minor = json!({"scope": "font", "row": {"kind": "field", "key": "versionMinor"}, "edit": {"kind": "value", "value": "007"}});
    let out = run(&mut s, "font.info.editRow", minor);
    assert_eq!(out["steps"][0]["params"]["values"]["versionMinor"], json!(7), "{out}");
}

#[test]
fn a_value_on_masters_with_mixed_values_sets_all_of_them_and_undoes_as_one() {
    let mut s = session();
    run(&mut s, "font.customParameters.add", json!({"scope": "master", "targets": [0], "name": "blueFuzz", "value": 1}));
    run(&mut s, "font.customParameters.add", json!({"scope": "master", "targets": [1], "name": "blueFuzz", "value": 2}));
    let edit = json!({"scope": "master", "targets": [0, 1, 2], "row": {"kind": "param", "key": "blueFuzz"}, "edit": {"kind": "value", "value": 5}});
    let out = run(&mut s, "font.info.editRow", edit);
    assert_eq!(out["steps"][0]["params"]["addMissing"], true, "Bold lacks the row: {out}");
    for m in 0..3 {
        assert_eq!(param_on(&mut s, m, "blueFuzz").as_f64(), Some(5.0), "master {m}");
    }
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(param_on(&mut s, 1, "blueFuzz").as_f64(), Some(2.0));
    assert!(param_on(&mut s, 2, "blueFuzz").is_null());

    // The check box and the minus act on the masters that hold the row.
    let off =
        json!({"scope": "master", "targets": [0, 1, 2], "row": {"kind": "param", "key": "blueFuzz"}, "edit": {"kind": "enabled", "value": false}});
    let out = run(&mut s, "font.info.editRow", off);
    assert_eq!(out["steps"][0]["params"]["targets"], json!([0, 1]), "{out}");
    let remove = json!({"scope": "master", "targets": [2], "row": {"kind": "param", "key": "blueFuzz"}, "edit": {"kind": "remove"}});
    let err = s.execute("font.info.editRow", &remove).unwrap_err().to_string();
    assert!(err.contains("holds"), "{err}");
}

#[test]
fn one_entry_or_language_leaves_the_rest_of_each_masters_own_value() {
    let mut s = session();
    let text = |dflt: &str, deu: &str| json!([{"language": "dflt", "value": dflt}, {"language": "DEU", "value": deu}]);
    for (m, size, name) in [(0, 1, "Eins"), (1, 2, "Zwei")] {
        run(&mut s, "font.customParameters.add", json!({"scope": "master", "targets": [m], "name": "House Sizes", "value": {"a": size, "b": size}}));
        run(&mut s, "font.customParameters.add", json!({"scope": "master", "targets": [m], "name": "House Names", "value": text("Name", name)}));
    }
    let edit = |key: &str, edit: Value| json!({"scope": "master", "targets": [0, 1, 2], "row": {"kind": "param", "key": key}, "edit": edit});
    run(&mut s, "font.info.editRow", edit("House Sizes", json!({"kind": "value", "entry": "a", "value": "9"})));
    assert_eq!(param_on(&mut s, 0, "House Sizes"), json!({"a": 9, "b": 1}));
    assert_eq!(param_on(&mut s, 1, "House Sizes"), json!({"a": 9, "b": 2}));
    assert_eq!(param_on(&mut s, 2, "House Sizes"), json!({"a": 9, "b": 1}), "a master without the row gets the first holder's value");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(param_on(&mut s, 1, "House Sizes"), json!({"a": 2, "b": 2}), "one undo step");
    assert!(param_on(&mut s, 2, "House Sizes").is_null());

    run(&mut s, "font.info.editRow", edit("House Names", json!({"kind": "value", "language": "dflt", "value": "New"})));
    assert_eq!(param_on(&mut s, 0, "House Names"), text("New", "Eins"));
    assert_eq!(param_on(&mut s, 1, "House Names"), text("New", "Zwei"));
}

#[test]
fn language_edits_need_a_field_and_a_dry_run_changes_nothing() {
    let mut s = session();
    let localized =
        json!({"scope": "font", "row": {"kind": "param", "key": "Unknown Localized"}, "edit": {"kind": "addLanguage", "language": "DEU"}});
    let err = s.execute("font.info.editRow", &localized).unwrap_err().to_string();
    assert!(err.contains("localizable General field"), "{err}");
    let dry = json!({"scope": "font", "row": {"kind": "field", "key": "familyName"}, "edit": {"kind": "value", "value": "Other"}, "dryRun": true});
    let out = run(&mut s, "font.info.editRow", dry);
    assert_eq!((out["changed"].as_bool(), out["steps"][0]["command"].as_str()), (Some(false), Some("font.info.set")));
    assert_eq!(row(&run(&mut s, "font.info.rows", json!({"scope": "font"}))["general"], "familyName")["value"], "Rows");
}

#[test]
fn a_project_row_edit_reaches_every_selected_export() {
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({}));
    run(&mut s, "project.addInstance", json!({"styleName": "Light"}));
    run(&mut s, "project.addInstance", json!({"styleName": "Heavy"}));
    let set =
        json!({"instances": ["Light", "Heavy"], "row": {"kind": "field", "key": "copyrights"}, "edit": {"kind": "value", "value": "Copyright Test"}});
    let out = run(&mut s, "project.editRow", set);
    assert_eq!(out["changed"], true, "{out}");
    let copyright = |s: &Session, name: &str| {
        s.projects()[0].data.instances.iter().find(|i| i.name == name).and_then(|i| i.properties.value("copyrights").map(str::to_string))
    };
    assert_eq!(copyright(&s, "Light").as_deref(), Some("Copyright Test"));
    assert_eq!(copyright(&s, "Heavy").as_deref(), Some("Copyright Test"));
    let remove = json!({"instances": ["Heavy"], "row": {"kind": "field", "key": "copyrights"}, "edit": {"kind": "remove"}});
    run(&mut s, "project.editRow", remove);
    assert_eq!(copyright(&s, "Heavy"), None);
    assert_eq!(copyright(&s, "Light").as_deref(), Some("Copyright Test"));
}
