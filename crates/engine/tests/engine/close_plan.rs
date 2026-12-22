//! `app.closePlan`: what closing or quitting asks about, and `file.close`'s discard list.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::json;

/// Three fonts: an untitled one and one with a file, both changed, and one with a file left as it was. The last is
/// active.
fn session() -> (Session, [u64; 3]) {
    let mut s = Session::new();
    s.add_document(Font::new("Untitled"), None).unwrap();
    s.execute("glyph.newGlyph", &json!({"name": "A.alt"})).unwrap();
    s.add_document(Font::new("Filed"), Some(PathBuf::from("/nowhere/Filed.glyphcraft"))).unwrap();
    s.execute("glyph.newGlyph", &json!({"name": "A.alt"})).unwrap();
    s.add_document(Font::new("Clean"), Some(PathBuf::from("/nowhere/Clean.glyphcraft"))).unwrap();
    let ids: Vec<u64> = s.documents().iter().map(|d| d.id).collect();
    (s, [ids[0], ids[1], ids[2]])
}

#[test]
fn quit_asks_about_each_changed_document_in_order_and_says_which_need_a_file() {
    let (mut s, [untitled, filed, clean]) = session();
    let plan = s.query("app.closePlan", &json!({"purpose": "quit"})).unwrap();
    assert_eq!(
        plan["ask"],
        json!([
            {"document": untitled, "kind": "font", "title": s.documents()[0].title, "needsPath": true},
            {"document": filed, "kind": "font", "title": s.documents()[1].title, "needsPath": false},
        ])
    );
    assert_eq!(plan["free"], json!([{"document": clean, "kind": "font"}]));
}

#[test]
fn close_asks_only_about_the_active_document() {
    let (mut s, [_, filed, clean]) = session();
    let plan = s.query("app.closePlan", &json!({"purpose": "close"})).unwrap();
    assert_eq!(plan, json!({"ask": [], "free": [{"document": clean, "kind": "font"}]}));
    let plan = s.query("app.closePlan", &json!({"purpose": "close", "documents": [filed]})).unwrap();
    assert_eq!(plan["ask"][0]["document"], filed);
    assert!(s.query("app.closePlan", &json!({"purpose": "close", "documents": [9999]})).is_err());
    assert!(s.query("app.closePlan", &json!({"purpose": "leave"})).is_err());
}

#[test]
fn close_refuses_unsaved_work_unless_the_discard_list_names_it() {
    let (mut s, [untitled, filed, _]) = session();
    s.execute("document.activate", &json!({"index": 1})).unwrap();
    assert_eq!(s.active().unwrap().id, filed);
    assert!(s.execute("file.close", &json!({"discard": [untitled]})).is_err());
    assert_eq!(s.documents().len(), 3, "the refused close changed nothing");
    s.execute("file.close", &json!({"discard": [untitled, filed]})).unwrap();
    assert!(s.documents().iter().all(|d| d.id != filed));
}
