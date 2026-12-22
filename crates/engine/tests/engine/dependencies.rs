//! Show Dependencies, the substitution half (H6.rel.1): `glyph.listDependencies` with
//! `kind` substitutions and both compiles the feature code in memory and walks the `GSUB` rules.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The starter font plus `a.sc`, `a.sc.alt` and `f_f_i`, with `smcp`
/// (`a` → `a.sc`), `liga` (`f f i` → `f_f_i`) and `ss01` (`a.sc` → `a.sc.alt`).
fn session() -> Session {
    let mut s = Session::with_document();
    for name in ["a.sc", "a.sc.alt", "f_f_i"] {
        run(&mut s, "glyph.newGlyph", json!({ "name": name }));
    }
    run(&mut s, "font.features.addFeature", json!({"tag": "smcp", "code": "sub a by a.sc;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f f i by f_f_i;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "sub a.sc by a.sc.alt;"}));
    s
}

#[test]
fn substitutions_list_the_glyphs_a_glyph_leads_to_nearest_first() {
    let mut s = session();
    let out = run(&mut s, "glyph.listDependencies", json!({"glyph": "a", "kind": "substitutions"}));
    assert!(out.get("components").is_none());
    assert_eq!(
        out["substitutions"],
        json!([
            {"glyph": "a.sc", "depth": 1, "via": "a", "feature": "smcp"},
            {"glyph": "a.sc.alt", "depth": 2, "via": "a.sc", "feature": "ss01"},
        ])
    );
    assert!(out.get("note").is_none());
}

#[test]
fn a_ligature_is_listed_from_each_of_its_input_glyphs() {
    let mut s = session();
    for glyph in ["f", "i"] {
        let out = run(&mut s, "glyph.listDependencies", json!({"glyph": glyph, "kind": "substitutions"}));
        assert_eq!(out["substitutions"], json!([{"glyph": "f_f_i", "depth": 1, "via": glyph, "feature": "liga"}]), "{glyph}");
    }
    let none = run(&mut s, "glyph.listDependencies", json!({"glyph": "f_f_i", "kind": "substitutions"}));
    assert_eq!(none["substitutions"], json!([]));
}

#[test]
fn both_answers_components_and_substitutions() {
    let mut s = session();
    run(&mut s, "glyph.newGlyph", json!({ "name": "Aacute" }));
    run(&mut s, "glyph.setComponents", json!({"glyph": "Aacute", "components": ["a"]}));
    let out = run(&mut s, "glyph.listDependencies", json!({"glyph": "a"}));
    assert_eq!(out["components"], json!([{"glyph": "Aacute", "depth": 1, "via": "a"}]));
    assert_eq!(out["substitutions"][0]["glyph"], "a.sc");
}

#[test]
fn feature_code_that_does_not_compile_gives_a_note_and_the_component_half() {
    let mut s = session();
    run(&mut s, "font.features.addFeature", json!({"tag": "calt", "code": "sub nosuchglyph by a;"}));
    let out = run(&mut s, "glyph.listDependencies", json!({"glyph": "a"}));
    assert_eq!(out["substitutions"], Value::Null);
    assert!(out["note"].as_str().unwrap().contains("not listed"), "{out}");
    assert!(out["components"].is_array());
}

/// A compiled font names its glyphs by production names (`a-cy` is `uni0430` there); the list goes by the names the
/// document has.
#[test]
fn substitutions_are_listed_for_glyphs_exported_under_another_name() {
    let mut s = Session::with_document();
    for name in ["a-cy", "a-cy.ss01"] {
        run(&mut s, "glyph.newGlyph", json!({ "name": name }));
    }
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "sub a-cy by a-cy.ss01;"}));
    let out = run(&mut s, "glyph.listDependencies", json!({"glyph": "a-cy", "kind": "substitutions"}));
    assert_eq!(out["substitutions"], json!([{"glyph": "a-cy.ss01", "depth": 1, "via": "a-cy", "feature": "ss01"}]), "{out}");
}
