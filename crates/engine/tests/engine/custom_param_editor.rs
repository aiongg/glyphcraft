//! `font.customParameters.editor` and `.encode`: bit sets, PANOSE digits, record tables and choices as data, and the
//! value an editor's state stores (H11.cp.1).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::plist::{Array, Number, Value as Plist};
use glyphcraft_model::{Font, Param};
use serde_json::{Value, json};

fn session() -> Session {
    let mut s = Session::new();
    s.add_document(Font::new("Editors"), None).unwrap();
    s
}

fn query(s: &mut Session, id: &str, p: Value) -> Value {
    s.query(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn entry<'a>(editor: &'a Value, value: i64) -> &'a Value {
    editor["entries"].as_array().unwrap().iter().find(|e| e["value"] == value).unwrap_or_else(|| panic!("no entry {value} in {editor}"))
}

#[test]
fn checking_restricted_clears_the_other_embedding_levels() {
    let mut s = session();
    let editor = query(&mut s, "font.customParameters.editor", json!({"name": "fsType", "value": [2, 8]}));
    assert_eq!(editor["kind"], "bits");
    assert_eq!(editor["exclusive"], json!([1, 2, 3]));
    assert_eq!((entry(&editor, 2)["checked"].as_bool(), entry(&editor, 1)["checked"].as_bool()), (Some(true), Some(false)));
    let out = query(&mut s, "font.customParameters.encode", json!({"name": "fsType", "checked": [2, 8], "toggle": {"value": 1, "checked": true}}));
    assert_eq!(out["value"], json!([1, 8]), "{out}");
    let both = query(&mut s, "font.customParameters.encode", json!({"name": "fsType", "checked": [1, 2]}));
    assert!(both["error"].is_string(), "{both}");
}

#[test]
fn code_page_1252_reads_from_bit_0_and_is_stored_as_the_page() {
    let mut s = session();
    let editor = query(&mut s, "font.customParameters.editor", json!({"name": "codePageRanges", "value": [0, 9999]}));
    let latin = entry(&editor, 1252);
    assert_eq!((latin["checked"].as_bool(), latin["bit"].as_i64()), (Some(true), Some(0)), "{latin}");
    assert_eq!(editor["kept"], json!([9999]), "a value no box shows is kept");
    let out = query(
        &mut s,
        "font.customParameters.encode",
        json!({"name": "codePageRanges", "entries": [{"value": 1252, "checked": true}, {"value": 1250, "checked": false}]}),
    );
    assert_eq!(out["value"], json!([1252]), "{out}");
    let ranges = query(&mut s, "font.customParameters.editor", json!({"name": "unicodeRanges", "value": ["bit 3"]}));
    assert_eq!(ranges["entries"].as_array().unwrap().len(), 123);
    assert_eq!(entry(&ranges, 3)["checked"], true);
}

#[test]
fn a_gasp_table_with_a_duplicate_size_is_refused() {
    let mut s = session();
    let rows = json!([{"size": "8", "gridfit": true, "gray": false}, {"size": 8, "gridfit": false, "gray": true}]);
    let out = query(&mut s, "font.customParameters.encode", json!({"name": "gasp Table", "rows": rows}));
    assert!(out["error"].as_str().unwrap().contains("each one once"), "{out}");
}

#[test]
fn every_editor_kind_round_trips_its_value() {
    let mut s = session();
    let round_trip = |s: &mut Session, name: &str, value: Value, state: fn(&Value) -> Value| {
        let editor = query(s, "font.customParameters.editor", json!({"name": name, "value": value}));
        let mut p = state(&editor);
        p["name"] = json!(name);
        let out = query(s, "font.customParameters.encode", p);
        assert_eq!(out["value"], value, "{name}: {editor} → {out}");
    };
    round_trip(&mut s, "fsType", json!([2, 8]), |e| json!({"entries": e["entries"], "kept": e["kept"]}));
    round_trip(&mut s, "codePageRanges", json!([1250, 1252]), |e| json!({"entries": e["entries"], "kept": e["kept"]}));
    round_trip(
        &mut s,
        "panose",
        json!([2, 11, 6, 3, 5, 4, 2, 2, 4, 4]),
        |e| json!({"digits": e["digits"].as_array().unwrap().iter().map(|d| d["value"].clone()).collect::<Vec<_>>()}),
    );
    round_trip(&mut s, "gasp Table", json!({"8": 2, "65535": 15}), |e| json!({"rows": e["rows"]}));
    round_trip(&mut s, "meta Table", json!([{"tag": "dlng", "data": "Latn"}]), |e| json!({"rows": e["rows"]}));
    round_trip(&mut s, "Name Table Entry", json!("4 3 1 0x409; Trial"), |e| json!({"rows": e["rows"]}));

    // PANOSE names its values for Latin Text only.
    let panose = query(&mut s, "font.customParameters.editor", json!({"name": "panose", "value": [2, 0, 8]}));
    assert_eq!(panose["digits"][2]["label"], "Weight");
    assert_eq!(panose["digits"][2]["choices"][8]["label"], "8 Bold");
    let other = query(&mut s, "font.customParameters.editor", json!({"name": "panose", "value": [3]}));
    assert_eq!(other["digits"][2]["label"], "Digit 3");
    // A Name Table Entry with a gap in its words is refused.
    let gap = json!({"name": "Name Table Entry", "rows": [{"nameId": "4", "platform": "", "encoding": "1", "language": "", "text": "x"}]});
    assert!(query(&mut s, "font.customParameters.encode", gap)["error"].is_string());
}

#[test]
fn the_stored_value_of_a_row_opens_in_its_editor() {
    let mut s = session();
    s.execute("font.customParameters.add", &json!({"scope": "font", "name": "fsType", "value": [3]})).unwrap();
    let editor = query(&mut s, "font.customParameters.editor", json!({"name": "fsType", "scope": "font"}));
    assert_eq!(entry(&editor, 3)["checked"], true, "{editor}");
}

/// A UFO's spelling gets the parameter's editor, and `index` counts the rows of every spelling, as
/// `font.customParameters.list` does.
#[test]
fn a_row_under_another_spelling_opens_the_same_editor() {
    let mut s = session();
    let bits = |n: i64| Plist::Array(Array { items: vec![Plist::Number(Number::int(n))], ..Default::default() });
    s.edit("rows", |f| {
        let params = &mut Arc::make_mut(&mut f.info).params;
        params.0.push(Param::new("openTypeOS2Type", bits(2)));
        params.0.push(Param::new("fsType", bits(8)));
        Ok(())
    })
    .unwrap();
    let checked = |e: &Value| -> Vec<Value> {
        assert_eq!(e["kind"], "bits", "{e}");
        e["entries"].as_array().unwrap().iter().filter(|e| e["checked"] == true).map(|e| e["value"].clone()).collect()
    };
    let first = query(&mut s, "font.customParameters.editor", json!({"scope": "font", "name": "openTypeOS2Type"}));
    assert_eq!(checked(&first), [json!(2)]);
    let second = query(&mut s, "font.customParameters.editor", json!({"scope": "font", "name": "fsType", "index": 1}));
    assert_eq!(checked(&second), [json!(8)]);
}

#[test]
fn a_bit_list_past_the_limit_is_refused_and_not_cut() {
    let mut s = session();
    let many: Vec<i64> = (2_000..2_300).collect();
    let out = query(&mut s, "font.customParameters.encode", json!({"name": "codePageRanges", "kept": many}));
    assert!(out["error"].as_str().is_some_and(|e| e.contains("at most")), "{out}");
    assert!(s.query("font.customParameters.editor", &json!({"name": "codePageRanges", "value": many})).is_err());
}
