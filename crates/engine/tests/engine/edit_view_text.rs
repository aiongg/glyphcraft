//! A tab's text clipboard, preview features and pair display: `editView.copyText`, `editView.pasteText`,
//! `editView.setFeature` and its kin, `editView.featureList`, `editView.showPairInTab`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A new font with a ligature `f_i` (no character) and the features `liga` (f i → f_i) and `ccmp` (x → y z).
fn font() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "f_i", "unicodes": [], "width": 700}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by f_i;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "ccmp", "code": "sub x by y z;"}));
    s
}

fn items(s: &mut Session, tab: &str) -> Value {
    run(s, "editView.getText", json!({"tab": tab}))["items"].clone()
}

#[test]
fn copied_text_pastes_back_as_the_same_items() {
    let mut s = font();
    run(&mut s, "editView.setText", json!({"glyphs": ["A", "f_i", "V"]}));
    // Nothing selected: nothing to copy.
    assert_eq!(run(&mut s, "editView.copyText", json!({}))["text"], Value::Null);
    run(&mut s, "editView.setCursor", json!({"index": 3, "anchor": 0}));
    let copied = run(&mut s, "editView.copyText", json!({}))["text"].as_str().unwrap().to_string();
    assert!(copied.contains("/f_i"), "a glyph without a character is copied as /name: {copied}");

    run(&mut s, "editView.pasteText", json!({"tab": "b", "text": copied}));
    assert_eq!(items(&mut s, "b"), json!(["A", "f_i", "V"]));
    // A Windows line break is one line break.
    run(&mut s, "editView.pasteText", json!({"tab": "c", "text": "A\r\nV"}));
    assert_eq!(items(&mut s, "c"), json!(["A", {"lineBreak": true}, "V"]));

    // Copied glyphs and oversized text are refused, and the text stays.
    let before = items(&mut s, "c");
    assert!(s.execute("editView.pasteText", &json!({"tab": "c", "text": "{\"format\": \"glyphs\", \"glyphs\": []}"})).is_err());
    assert!(s.execute("editView.pasteText", &json!({"tab": "c", "text": "a".repeat((1 << 20) + 1)})).is_err());
    assert_eq!(items(&mut s, "c"), before);
}
