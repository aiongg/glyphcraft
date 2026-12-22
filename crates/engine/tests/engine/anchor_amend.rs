//! H11.anchor.1: naming a new anchor or note joins its add's undo step (`amend`), and `anchor.checkName`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn labels(s: &mut Session) -> Vec<String> {
    let h = run(s, "edit.history", json!({}));
    h["steps"].as_array().unwrap().iter().map(|st| st["label"].as_str().unwrap().to_string()).collect()
}

fn anchors(s: &mut Session, glyph: &str) -> Vec<String> {
    let font = s.font().unwrap();
    let g = font.glyph(glyph).unwrap();
    let master = &font.masters[0].id;
    g.layer(master).unwrap().anchors.iter().map(|a| a.name.clone()).collect()
}

#[test]
fn renaming_a_new_anchor_with_amend_keeps_one_add_step() {
    let mut s = Session::with_document();
    let before = labels(&mut s).len();
    run(&mut s, "anchor.add", json!({"glyph": "a", "x": 100, "y": 500}));
    let r = run(&mut s, "anchor.rename", json!({"glyph": "a", "anchor": "new anchor", "name": "top", "amend": true}));
    assert_eq!(r["amended"], json!(true));
    let steps = labels(&mut s);
    assert_eq!(steps.len(), before + 1, "{steps:?}");
    assert_eq!(steps[0], "Add Anchor");
    assert_eq!(anchors(&mut s, "a"), vec!["top".to_string()]);
    run(&mut s, "edit.undo", json!({}));
    assert!(anchors(&mut s, "a").is_empty(), "one undo takes the named anchor away");
}

#[test]
fn amend_is_refused_after_another_command() {
    let mut s = Session::with_document();
    run(&mut s, "anchor.add", json!({"glyph": "a", "x": 100, "y": 500}));
    run(&mut s, "anchor.add", json!({"glyph": "b", "x": 100, "y": 500}));
    let r = run(&mut s, "anchor.rename", json!({"glyph": "a", "anchor": "new anchor", "name": "top", "amend": true}));
    assert_eq!(r["amended"], json!(false));
    assert_eq!(labels(&mut s)[0], "Rename Anchor", "the rename is a step of its own");
    // A stale revision refuses it too.
    let added = run(&mut s, "anchor.add", json!({"glyph": "c", "x": 0, "y": 0}));
    assert!(added["anchor"].is_string());
    let revision = s.active().unwrap().revision;
    let r = run(&mut s, "anchor.rename", json!({"glyph": "c", "anchor": "new anchor", "name": "top", "amend": revision + 1}));
    assert_eq!(r["amended"], json!(false));
}

#[test]
fn an_empty_new_note_with_amend_removes_the_note_and_its_step() {
    let mut s = Session::with_document();
    let before = labels(&mut s);
    let r = run(&mut s, "annotation.add", json!({"glyph": "a", "type": "text", "position": [10, 20]}));
    let index = r["annotation"].clone();
    let r = run(&mut s, "annotation.update", json!({"glyph": "a", "annotation": index, "text": "  ", "amend": true}));
    assert_eq!(r["deleted"], json!(true));
    assert_eq!(r["amended"], json!(true));
    assert_eq!(labels(&mut s), before, "no step is left of the add");
    let list = run(&mut s, "annotation.list", json!({"glyph": "a"}));
    assert_eq!(list["annotations"].as_array().map_or(0, Vec::len), 0, "{list}");

    // Typed text joins the add.
    run(&mut s, "annotation.add", json!({"glyph": "a", "type": "text", "position": [10, 20]}));
    let r = run(&mut s, "annotation.update", json!({"glyph": "a", "annotation": 0, "text": "fix the bowl", "amend": true}));
    assert_eq!(r["amended"], json!(true));
    assert_eq!(labels(&mut s)[0], "Add Annotation");
    assert_eq!(labels(&mut s).len(), before.len() + 1);
}

#[test]
fn check_name_reports_empty_taken_and_text_mode() {
    let mut s = Session::with_document();
    run(&mut s, "anchor.add", json!({"glyph": "a", "name": "top", "x": 100, "y": 500}));
    run(&mut s, "anchor.add", json!({"glyph": "a", "name": "bottom", "x": 100, "y": 0}));
    let check = |s: &mut Session, p: Value| run(s, "anchor.checkName", p)["problem"].clone();
    assert_eq!(check(&mut s, json!({"glyph": "a", "name": " "})), json!("empty"));
    assert_eq!(check(&mut s, json!({"glyph": "a", "anchor": "bottom", "name": "top"})), json!("taken"));
    assert_eq!(check(&mut s, json!({"glyph": "a", "anchor": "top", "name": "top"})), Value::Null, "its own name is not taken");
    assert_eq!(check(&mut s, json!({"glyph": "a", "name": "ogonek", "textMode": true})), json!("textMode"));
    let ok = run(&mut s, "anchor.checkName", json!({"glyph": "a", "name": "ogonek"}));
    assert_eq!(ok["ok"], json!(true));
}

#[test]
fn an_abandoned_note_leaves_the_document_unmodified() {
    let mut s = Session::with_document();
    let font = s.doc().unwrap().font.clone();
    assert!(!s.doc().unwrap().modified());
    let r = run(&mut s, "annotation.add", json!({"glyph": "a", "type": "text", "position": [10, 20]}));
    let r = run(&mut s, "annotation.update", json!({"glyph": "a", "annotation": r["annotation"], "text": "", "amend": true}));
    assert_eq!((&r["amended"], &r["deleted"]), (&json!(true), &json!(true)));
    let doc = s.doc().unwrap();
    assert!(!doc.modified() && std::sync::Arc::ptr_eq(&doc.font, &font), "the font is the one from before the add");
    assert!(doc.history.undo.is_empty() && doc.history.redo.is_empty());
}

#[test]
fn a_change_after_a_save_does_not_join_the_add_before_it() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-amend-saved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    run(&mut s, "anchor.add", json!({"glyph": "a", "x": 100, "y": 500}));
    run(&mut s, "file.saveAs", json!({"path": dir.join("Amend.glyphcraft")}));
    let r = run(&mut s, "anchor.rename", json!({"glyph": "a", "anchor": "new anchor", "name": "top", "amend": true}));
    assert_eq!(r["amended"], json!(false));
    assert_eq!(run(&mut s, "edit.history", json!({}))["savedAt"], "undo:0", "undoing the rename reaches the saved state");

    run(&mut s, "annotation.add", json!({"glyph": "b", "type": "text", "position": [10, 20]}));
    run(&mut s, "file.save", json!({}));
    let r = run(&mut s, "annotation.update", json!({"glyph": "b", "annotation": 0, "text": "", "amend": true}));
    assert_eq!((&r["amended"], &r["deleted"]), (&json!(false), &json!(true)));
    assert_eq!(run(&mut s, "edit.history", json!({}))["savedAt"], "undo:0");
    let _ = std::fs::remove_dir_all(&dir);
}
