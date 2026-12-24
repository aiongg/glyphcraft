//! The rules of the feature code as data: font.features.rules, addRule, setRule, moveRule and removeRules.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::{EngineError, Session};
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

// ── Writing ─────────────────────────────────────────────────────────────────────────────────────

/// Runs a command that must be refused with a message holding `needle`; the font stays the very same.
fn refused(s: &mut Session, id: &str, p: Value, needle: &str) {
    let before = Arc::clone(&s.doc().unwrap().font);
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{id} {p}: {message}"),
        other => panic!("{id} {p}: expected a refusal naming `{needle}`, got {other:?}"),
    }
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{id} {p}: a refused command changed the font");
}

fn code(s: &mut Session, tag: &str) -> String {
    run(s, "font.features.get", json!({"kind": "feature", "name": tag}))["code"].as_str().unwrap().to_string()
}

fn make_automatic(s: &mut Session, tag: &str) {
    s.edit("automatic", |font| {
        Arc::make_mut(&mut font.features).features.iter_mut().filter(|e| e.name == tag).for_each(|e| e.automatic = true);
        Ok(())
    })
    .unwrap();
}

/// Code by hand with everything an edit must leave alone.
const HAND: &str = "# Swashes, by hand\n@Low = [a  b\tc];\n\nlookup up {\n    lookupflag IgnoreMarks; # marks\n    sub a by a.alt;\n} up;\n\nsub  a  by  a.swsh ;   # the big one\nlookupflag 0;\nscript latn;\nlanguage TRK exclude_dflt;\n  sub @Low' d by b;\n";

#[test]
fn every_kind_of_rule_can_be_added_and_undone_in_one_step() {
    let mut s = font();
    let empty = Arc::clone(&s.doc().unwrap().font);
    let r = run(&mut s, "font.features.addRule", json!({"feature": "swsh", "input": ["a"], "results": ["a.swsh"]}));
    assert_eq!((r["added"].clone(), r["text"].clone(), r["warnings"].clone()), (json!(true), json!("sub a by a.swsh;"), json!([])));
    assert_eq!(code(&mut s, "swsh"), "# GlyphCraft rules: Features\nsub a by a.swsh;\n# GlyphCraft rules end");
    let read = rules(&mut s, json!({"ids": [r["id"]]}));
    assert_eq!((read[0]["origin"].clone(), read[0]["maker"].clone()), (json!("app"), json!("Features")));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().features, empty.features);

    for p in [
        json!({"feature": "liga", "input": ["f", "i"], "results": ["f_i"]}),
        json!({"feature": "ccmp", "input": ["f_i"], "results": ["f", "i"]}),
        json!({"feature": "salt", "input": ["a"], "results": [["a.alt", "a.sc"]], "choice": true}),
        json!({"feature": "calt", "input": ["a"], "results": ["a.alt"], "before": [["b", "c"]], "after": ["d"]}),
        json!({"feature": "calt", "input": ["a"], "exception": true, "before": ["b"], "after": ["d"], "maker": "Joins"}),
        json!({"feature": "locl", "input": ["a"], "results": ["a.alt"], "script": "latn", "language": "TRK"}),
        json!({"feature": "ss02", "input": ["a"], "results": []}),
    ] {
        run(&mut s, "font.features.addRule", p);
    }
    let kinds: Vec<Value> = rules(&mut s, json!({})).iter().map(|r| r["kind"].clone()).collect();
    assert_eq!(kinds, ["ligature", "multiple", "alternates", "exception", "contextual", "single", "delete"].map(Value::from));
    let built = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(built["ok"], true, "{built}");
}

#[test]
fn one_rule_changes_and_the_rest_of_the_code_stays_byte_for_byte() {
    let mut s = font();
    feature(&mut s, "swsh", HAND);
    let id = |s: &mut Session, text: &str| -> Value { rules(s, json!({})).iter().find(|r| r["text"] == text).unwrap()["id"].clone() };
    let one = id(&mut s, "sub  a  by  a.swsh ;");
    let r = run(&mut s, "font.features.setRule", json!({"id": one, "results": ["a.sc"]}));
    assert_eq!(code(&mut s, "swsh"), HAND.replace("a.swsh ;", "a.sc ;"));
    // The rule has a new id; the old one names nothing.
    assert_ne!(r["id"], one);
    refused(&mut s, "font.features.setRule", json!({"id": one, "results": ["a.alt"]}), "there is no rule");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(code(&mut s, "swsh"), HAND);

    // A rule in a language, written with a class.
    let other = id(&mut s, "sub @Low' d by b;");
    run(&mut s, "font.features.setRule", json!({"id": other, "after": [["d", "f"]]}));
    assert_eq!(code(&mut s, "swsh"), HAND.replace("@Low' d by", "@Low' [d f] by"));
    let other = id(&mut s, "sub @Low' [d f] by b;");
    run(&mut s, "font.features.removeRules", json!({"ids": [other]}));
    assert_eq!(code(&mut s, "swsh"), HAND.replace("  sub @Low' d by b;\n", ""));
}

#[test]
fn a_rule_that_does_not_compile_changes_nothing_and_is_named() {
    let mut s = font();
    feature(&mut s, "calt", HAND);
    let p = json!({"feature": "calt", "input": ["a"], "results": ["a.alt"], "before": ["@Nowhere"]});
    refused(&mut s, "font.features.addRule", p.clone(), "`sub @Nowhere a' by a.alt;` does not compile");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["a"], "results": ["nope"]}), "no glyph `nope`");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["a"], "results": ["a.alt} ss01; sub"]}), "no glyph");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["@a]; x"], "results": ["a"]}), "class name");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["a"], "results": ["b"], "maker": "x\n} ss01;"}), "maker");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["a"], "results": ["b"], "script": "l;"}), "script");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["a"]}), "`results` is required");
    refused(&mut s, "font.features.addRule", json!({"input": ["a"], "results": ["b"]}), "say where");
    refused(&mut s, "font.features.removeRules", json!({"ids": ["feature:calt:0"]}), "there is no rule");
}

#[test]
fn a_generated_rule_is_refused_until_it_is_taken_over() {
    let mut s = font();
    feature(&mut s, "liga", "sub f i by f_i;");
    make_automatic(&mut s, "liga");
    let id = rules(&mut s, json!({}))[0]["id"].clone();
    refused(&mut s, "font.features.setRule", json!({"id": id, "results": ["a"]}), "takeOver");
    refused(&mut s, "font.features.removeRules", json!({"ids": [id]}), "takeOver");
    refused(&mut s, "font.features.addRule", json!({"feature": "liga", "input": ["a", "b"], "results": ["c"]}), "takeOver");
    let r = run(&mut s, "font.features.setRule", json!({"id": id, "results": ["a"], "takeOver": true}));
    assert_eq!(r["tookOver"], true);
    let entry = run(&mut s, "font.features.get", json!({"kind": "feature", "name": "liga"}));
    assert_eq!((entry["automatic"].clone(), entry["code"].clone()), (json!(false), json!("sub f i by a;")));
    // One undo step for both.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(run(&mut s, "font.features.get", json!({"kind": "feature", "name": "liga"}))["automatic"], true);
}

#[test]
fn code_with_errors_can_be_mended_rule_by_rule() {
    let mut s = font();
    feature(&mut s, "ss01", "sub a by nope;\nsub b by c;\n");
    // Another feature takes a rule all the same, but not one with an error of its own.
    run(&mut s, "font.features.addRule", json!({"feature": "ss02", "input": ["a"], "results": ["b"]}));
    refused(&mut s, "font.features.addRule", json!({"feature": "ss02", "input": ["@Nowhere"], "results": ["b"]}), "does not compile");
    let broken = rules(&mut s, json!({"feature": "ss01"}));
    run(&mut s, "font.features.setRule", json!({"id": broken[1]["id"], "results": ["d"]}));
    run(&mut s, "font.features.removeRules", json!({"ids": [broken[0]["id"]]}));
    assert_eq!(code(&mut s, "ss01"), "sub b by d;\n");
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], true);
}

#[test]
fn an_included_file_stays_and_is_no_rule() {
    let mut s = font();
    feature(&mut s, "ss01", "include(nowhere.fea);\nsub b by c;\n");
    let read = rules(&mut s, json!({}));
    assert_eq!((read[0]["kind"].clone(), read[0]["editable"].clone()), (json!("text"), json!(false)));
    refused(&mut s, "font.features.removeRules", json!({"ids": [read[0]["id"]]}), "can't be read as a rule");
    run(&mut s, "font.features.setRule", json!({"id": read[1]["id"], "results": ["d"]}));
    assert_eq!(code(&mut s, "ss01"), "include(nowhere.fea);\nsub b by d;\n");
}

#[test]
fn rules_move_and_the_last_rule_of_the_app_takes_its_feature_with_it() {
    let mut s = font();
    for (before, result) in [("b", "a.alt"), ("c", "a.sc")] {
        run(&mut s, "font.features.addRule", json!({"feature": "calt", "input": ["a"], "results": [result], "before": [before]}));
    }
    let ids: Vec<Value> = rules(&mut s, json!({})).iter().map(|r| r["id"].clone()).collect();
    run(&mut s, "font.features.moveRule", json!({"id": ids[1], "above": ids[0]}));
    let moved: Vec<Value> = rules(&mut s, json!({})).iter().map(|r| r["id"].clone()).collect();
    assert_eq!(moved, [ids[1].clone(), ids[0].clone()]);
    refused(&mut s, "font.features.moveRule", json!({"id": ids[0], "above": ids[0]}), "beside itself");
    let r = run(&mut s, "font.features.removeRules", json!({"ids": ids}));
    assert_eq!((r["removed"].clone(), r["removedEntries"][0]["name"].clone()), (json!(2), json!("calt")));
    assert!(s.font().unwrap().features.features.is_empty());
}
