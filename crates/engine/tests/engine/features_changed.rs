//! `font.features.changedGlyphs`: the glyphs that changed since *Update*, through undo and redo.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"));
}

/// Added, renamed and deleted glyphs, as one text.
fn changed(s: &mut Session) -> String {
    let out = s.query("font.features.changedGlyphs", &json!({})).unwrap();
    let mut words: Vec<String> = Vec::new();
    words.extend(out["added"].as_array().unwrap().iter().map(|n| format!("+{}", n.as_str().unwrap())));
    words.extend(out["renamed"].as_array().unwrap().iter().map(|r| format!("{}>{}", r["from"].as_str().unwrap(), r["to"].as_str().unwrap())));
    words.extend(out["deleted"].as_array().unwrap().iter().map(|n| format!("-{}", n.as_str().unwrap())));
    words.join(" ")
}

#[test]
fn glyphs_changed_since_the_last_update_are_named() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "a.sc"}));
    assert_eq!(changed(&mut s), "", "nothing is written by the app yet");
    run(&mut s, "font.features.update", json!({}));
    assert_eq!(changed(&mut s), "");

    // One the rules don't use counts too; a new glyph that is then renamed is a new glyph.
    run(&mut s, "glyph.newGlyph", json!({"name": "d.alt"}));
    run(&mut s, "glyph.rename", json!({"glyph": "d.alt", "newName": "e.alt"}));
    run(&mut s, "glyph.rename", json!({"glyph": "n", "newName": "b.sc"}));
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["c"]}));
    assert_eq!(changed(&mut s), "+e.alt n>b.sc -c");
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(changed(&mut s), "+e.alt");
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(changed(&mut s), "+e.alt n>b.sc");

    // An update that is undone doesn't count.
    run(&mut s, "font.features.update", json!({}));
    assert_eq!(changed(&mut s), "");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(changed(&mut s), "+e.alt n>b.sc");
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(changed(&mut s), "");

    // One that finds nothing to write does.
    run(&mut s, "glyph.newGlyph", json!({"name": "f.alt"}));
    let revision = s.doc().unwrap().revision;
    run(&mut s, "font.features.update", json!({}));
    assert_eq!(changed(&mut s), "");
    assert_ne!(s.doc().unwrap().revision, revision, "a window asks again");
}
