//! The rules of the feature code as data: font.features.rules.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A font with the glyphs the tests name.
fn font() -> Session {
    let mut s = Session::with_document();
    for name in ["a", "b", "c", "d", "f", "i", "f_i", "a.alt", "a.sc", "a.swsh"] {
        if s.font().unwrap().glyphs.get(name).is_none() {
            run(&mut s, "glyph.newGlyph", json!({"name": name}));
        }
    }
    s
}

fn feature(s: &mut Session, tag: &str, code: &str) {
    run(s, "font.features.addFeature", json!({"tag": tag, "code": code}));
}

/// The rules the query gives for `p`.
fn rules(s: &mut Session, p: Value) -> Vec<Value> {
    run(s, "font.features.rules", p)["rules"].as_array().unwrap().clone()
}

#[test]
fn the_query_gives_letters_classes_places_and_who_made_a_rule() {
    let mut s = font();
    run(&mut s, "font.features.addClass", json!({"name": "Low", "code": "a b c"}));
    run(&mut s, "font.features.addPrefix", json!({"name": "Shared", "code": "lookup up {\n  sub a by a.alt;\n} up;"}));
    feature(&mut s, "calt", "# first\nsub @Low a' by a.alt;\nsub b' lookup up c;\n");
    let all = rules(&mut s, json!({}));
    assert_eq!(all.len(), 3);
    let (shared, first) = (&all[0], &all[1]);
    assert_eq!((shared["feature"].clone(), shared["lookup"].clone(), shared["usedIn"].clone()), (Value::Null, json!("up"), json!(["calt"])));
    assert_eq!((first["kind"].clone(), first["change"].clone()), (json!("contextual"), json!("single")));
    assert_eq!((first["before"][0]["class"].clone(), first["before"][0]["glyphs"].clone()), (json!("Low"), json!(["a", "b", "c"])));
    assert_eq!((first["line"].clone(), first["column"].clone(), first["range"].clone()), (json!(2), json!(1), json!([8, 29])));
    assert_eq!((first["origin"].clone(), first["editable"].clone()), (json!("hand"), json!(true)));
    // The lookup counts as part of the feature that runs it.
    assert_eq!(rules(&mut s, json!({"feature": "calt"})).len(), 3);
    assert_eq!(rules(&mut s, json!({"glyph": "c"})).len(), 2);
    assert_eq!(rules(&mut s, json!({"kinds": ["single"]})).len(), 1);
    assert_eq!(rules(&mut s, json!({"ids": [first["id"]]}))[0]["text"], "sub @Low a' by a.alt;");
}

#[test]
fn the_query_gives_pages() {
    let mut s = font();
    feature(&mut s, "ss01", &"sub a by b;\n".repeat(450));
    let page = run(&mut s, "font.features.rules", json!({"from": 400}));
    assert_eq!((page["total"].clone(), page["rules"].as_array().unwrap().len(), page["next"].clone()), (json!(450), 50, Value::Null));
    assert_eq!(run(&mut s, "font.features.rules", json!({}))["next"], 200);
    let ids: std::collections::HashSet<String> =
        rules(&mut s, json!({"limit": 1000})).iter().map(|r| r["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids.len(), 450);
}

#[test]
fn reading_changes_nothing_and_says_why_a_generated_rule_stays() {
    let mut s = font();
    feature(&mut s, "liga", "sub f i by f_i;");
    s.edit("automatic", |font| {
        Arc::make_mut(&mut font.features).features[0].automatic = true;
        Ok(())
    })
    .unwrap();
    let before = Arc::clone(&s.doc().unwrap().font);
    let all = rules(&mut s, json!({}));
    assert_eq!((all[0]["origin"].clone(), all[0]["editable"].clone()), (json!("generated"), json!(false)));
    assert!(all[0]["why"].as_str().unwrap().contains("takeOver"));
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font));
}
