//! The feature code editor's editing keys and find stepping: text.codeEdit, text.bracketPair,
//! font.features.findStep, font.features.gutterMarks.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn code_edit_indents_the_touched_lines_and_reports_utf16() {
    let mut s = Session::new();
    let r = run(&mut s, "text.codeEdit", json!({"text": "😀\nb\nc", "selection": [0, 3], "op": "indent"}));
    let e = &r["edit"];
    assert_eq!(e["insert"], "\t😀\n\tb");
    assert_eq!(e["replace"], json!([0, 3]));
    assert_eq!(e["replaceUtf16"], json!([0, 4]));
    assert_eq!(e["select"], json!([0, 6]));
    assert_eq!(e["selectUtf16"], json!([0, 7]));
    let r = run(&mut s, "text.codeEdit", json!({"text": "a", "selection": [0, 0], "op": "outdent"}));
    assert!(r["edit"].is_null());
    let r = run(&mut s, "text.codeEdit", json!({"text": "\tsub a by b;", "selection": [5, 5], "op": "newLine"}));
    assert_eq!(r["edit"]["insert"], "\n\t");
    assert!(s.execute("text.codeEdit", &json!({"text": "a", "selection": [0], "op": "indent"})).is_err());
    assert!(s.execute("text.codeEdit", &json!({"text": "a", "selection": [0, 0], "op": "dance"})).is_err());
}

#[test]
fn bracket_pair_finds_the_partner_across_nested_braces() {
    let mut s = Session::new();
    let r = run(&mut s, "text.bracketPair", json!({"text": "feature liga { sub a { by b; } }", "caret": 14}));
    assert_eq!(r["pair"]["brackets"], json!([13, 31]));
    assert!(run(&mut s, "text.bracketPair", json!({"text": "abc", "caret": 1}))["pair"].is_null());
}

fn two_features() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "calt", "code": "sub a by c;\nsub a by d;"}));
    s
}

#[test]
fn find_step_moves_to_the_next_entry_and_wraps() {
    let mut s = two_features();
    let step = |s: &mut Session, name: &str, sel: [u32; 2], dir: &str, all: bool| {
        run(
            s,
            "font.features.findStep",
            json!({"query": "sub a", "kind": "feature", "name": name, "selection": sel, "direction": dir, "allEntries": all}),
        )["step"]
            .clone()
    };
    // Inside one entry: from the first match to the second.
    let r = step(&mut s, "calt", [0, 5], "next", false);
    assert_eq!((r["entry"]["name"].as_str(), r["range"].clone(), r["sameEntry"].clone()), (Some("calt"), json!([12, 17]), json!(true)));
    // Past the last match with one entry in scope: wraps to the first.
    let r = step(&mut s, "calt", [12, 17], "next", false);
    assert_eq!((r["range"].clone(), r["wrapped"].clone()), (json!([0, 5]), json!(true)));
    // All entries: from the last match of one entry on to the other entry.
    let from = step(&mut s, "liga", [0, 5], "next", true);
    assert_ne!(from["entry"]["name"], "liga");
    // No match anywhere.
    let none =
        run(&mut s, "font.features.findStep", json!({"query": "zzz", "kind": "feature", "name": "liga", "selection": [0, 0], "direction": "next"}));
    assert!(none["step"].is_null());
}

#[test]
fn gutter_marks_are_empty_before_a_compile() {
    let mut s = two_features();
    let r = run(&mut s, "font.features.gutterMarks", json!({"kind": "feature", "name": "liga"}));
    assert_eq!(r["marks"], json!([]));
}
