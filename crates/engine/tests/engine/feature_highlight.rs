//! Feature code colouring (Font Info › Features code editor): font.features.highlight.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::{EngineError, Session};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn kinds(r: &Value) -> Vec<String> {
    r["spans"].as_array().unwrap().iter().map(|s| s["kind"].as_str().unwrap().to_string()).collect()
}

#[test]
fn a_substitution_line_is_coloured_in_keywords_glyph_names_and_punctuation() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    let r = run(&mut s, "font.features.highlight", json!({"kind": "feature", "name": "liga"}));
    assert_eq!(kinds(&r), ["keyword", "glyphName", "keyword", "glyphName", "punctuation"], "{r}");
    assert_eq!((r["spans"][0]["start"].clone(), r["spans"][0]["end"].clone()), (json!(0), json!(3)));
    assert_eq!(r["truncated"], false);
    // The editor's unsaved text is coloured in place of the stored code, without diagnostics.
    let r = run(&mut s, "font.features.highlight", json!({"kind": "feature", "name": "liga", "code": "# note"}));
    assert_eq!(kinds(&r), ["comment"]);
    assert_eq!(r["stale"], true);
}

#[test]
fn offsets_come_in_utf8_bytes_and_utf16_units() {
    let mut s = Session::with_document();
    let r = run(&mut s, "font.features.highlight", json!({"code": "# é😀\nsub a by b;"}));
    let spans = r["spans"].as_array().unwrap();
    let comment = &spans[0];
    // "# " 2 bytes, é 2 bytes, 😀 4 bytes (2 UTF-16 units).
    assert_eq!((comment["start"].clone(), comment["end"].clone()), (json!(0), json!(8)));
    assert_eq!((comment["startUtf16"].clone(), comment["endUtf16"].clone()), (json!(0), json!(5)));
    let sub = &spans[1];
    assert_eq!((sub["start"].clone(), sub["startUtf16"].clone()), (json!(9), json!(6)));
}

#[test]
fn a_compile_error_is_listed_with_its_line_and_column() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;\nsub c by zzz;"}));
    run(&mut s, "font.features.compile", json!({}));
    let r = run(&mut s, "font.features.highlight", json!({"kind": "feature", "name": "liga"}));
    assert_eq!(r["current"], true);
    let d = &r["diagnostics"][0];
    assert_eq!((d["severity"].clone(), d["line"].clone(), d["column"].clone()), (json!("error"), json!(2), json!(10)), "{r}");
}

#[test]
fn code_of_over_four_megabytes_and_a_missing_target_are_refused() {
    let mut s = Session::with_document();
    let big = "a".repeat((4 << 20) + 1);
    for p in [json!({"code": big}), json!({})] {
        assert!(matches!(s.execute("font.features.highlight", &p), Err(EngineError::BadParams { .. })), "{}", p.to_string().len());
    }
}
