//! `glyph.properties`: the inspector and Selection Info fields of several glyphs as one query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn props(s: &mut Session, p: Value) -> Value {
    s.query("glyph.properties", &p).unwrap_or_else(|e| panic!("glyph.properties: {e}"))
}

#[test]
fn three_glyphs_with_two_categories_show_mixed_category_and_their_shared_width_key() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "one"}));
    for name in ["H", "A", "B", "one"] {
        run(&mut s, "path.addRectangle", json!({"glyph": name, "x": 50, "y": 0, "width": 400, "height": 500}));
    }
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A", "B", "one"], "value": "=H"}));
    let r = props(&mut s, json!({"glyphs": ["A", "B", "one"]}));
    assert_eq!(r["glyphs"], json!(["A", "B", "one"]), "{r}");

    let category = &r["fields"]["category"];
    assert_eq!((category["mixed"].as_bool(), category["text"].as_str()), (Some(true), Some("")), "Letter and Number: {r}");
    assert_eq!(category["source"], "glyphData", "{r}");
    assert_eq!(category["command"], "glyph.setCategory");

    let key = &r["fields"]["widthKey"];
    assert_eq!((key["text"].as_str(), key["mixed"].as_bool(), key["source"].as_str()), (Some("=H"), Some(false), Some("stored")), "{r}");
    let width = &r["metrics"]["width"];
    assert_eq!((width["text"].as_str(), width["source"].as_str()), (Some("=H"), Some("metricsKey")), "{r}");
    assert_eq!((width["command"].as_str(), width["perLayer"].as_bool()), (Some("spacing.setWidth"), Some(true)));
    assert_eq!(r["metrics"]["left"]["text"], "50", "every glyph's rectangle starts at 50: {r}");
    assert_eq!(r["fields"]["name"]["mixed"], true);
    assert_eq!(r["fields"]["name"]["single"], true);
    assert_eq!(r["export"]["value"], true);
    assert_eq!(r["tags"]["value"], json!([]));
}

#[test]
fn a_category_from_glyph_data_reports_source_glyph_data_until_it_is_stored() {
    let mut s = Session::with_document();
    let r = props(&mut s, json!({"glyphs": ["A"]}));
    let category = &r["fields"]["category"];
    assert_eq!((category["text"].as_str(), category["source"].as_str()), (Some("Letter"), Some("glyphData")), "{r}");
    assert_eq!(category["dataSource"], "database", "{r}");
    assert_eq!(r["fields"]["unicode"]["text"], "0041", "{r}");
    assert_eq!(r["fields"]["note"]["source"], "none", "{r}");

    run(&mut s, "glyph.setCategory", json!({"glyphs": ["A"], "category": "Symbol"}));
    let r = props(&mut s, json!({"glyphs": ["A"]}));
    let category = &r["fields"]["category"];
    assert_eq!((category["text"].as_str(), category["source"].as_str()), (Some("Symbol"), Some("stored")), "{r}");
    assert!(category.get("dataSource").is_none(), "{r}");

    assert!(s.query("glyph.properties", &json!({"glyphs": ["nope"]})).is_err(), "an unknown glyph is refused");
    assert!(s.query("glyph.properties", &json!({"glyphs": ["A"], "master": "nope"})).is_err(), "an unknown master is refused");
}
