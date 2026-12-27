//! `editView.pointer` and `editView.key`: the Text tool's clicks, drags, keys and spacing and kerning shortcuts on a
//! tab's text, headless.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A new font with a tab holding "AV", the cursor at the end.
fn av() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "editView.setText", json!({"chars": "AV"}));
    s
}

/// The x of item `i` and its advance, as editView.layout places it.
fn place(s: &mut Session, i: usize) -> (f64, f64) {
    let l = run(s, "editView.layout", json!({}));
    let item = &l["items"][i];
    (item["x"].as_f64().unwrap(), item["advance"].as_f64().unwrap())
}

fn click(s: &mut Session, events: Value) -> Value {
    run(s, "editView.pointer", json!({"events": events}))
}

#[test]
fn a_kerning_shortcut_kerns_the_pair_at_the_cursor() {
    let mut s = av();
    run(&mut s, "editView.setCursor", json!({"index": 1}));
    // Ctrl+Alt+Shift+Right is Decrease Kerning on Left Side by 10: the pair left of V, A V.
    let r = run(&mut s, "editView.key", json!({"key": "Right", "mods": ["ctrl", "alt", "shift"]}));
    assert_eq!(r["command"]["id"], "kerning.decreaseLeftBy10");
    assert_eq!((r["command"]["params"]["left"].clone(), r["command"]["params"]["right"].clone()), (json!("A"), json!("V")));
    assert_eq!(r["command"]["result"]["value"].as_f64(), Some(-10.0));
    let master = s.font().unwrap().masters[0].id.clone();
    assert_eq!(r["command"]["params"]["master"], json!(master));
    // The cursor stays.
    assert_eq!(r["cursor"], 1);

    // Without kerning the kerning keys are refused and nothing changes.
    run(&mut s, "kerning.setMode", json!({"mode": "none"}));
    let revision = s.doc().unwrap().revision;
    assert!(s.execute("editView.key", &json!({"key": "Right", "mods": ["ctrl", "alt", "shift"]})).is_err());
    assert_eq!(s.doc().unwrap().revision, revision);
    assert!(s.execute("editView.key", &json!({"key": "NoSuchKey"})).is_err());
    assert!(s.execute("editView.pointer", &json!({"events": [{"kind": "hover", "x": 0, "y": 0}]})).is_err());
}

#[test]
fn a_spacing_shortcut_acts_in_the_layer_the_call_shows_the_item_in() {
    let mut s = av();
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 50, "y": 0, "width": 100, "height": 700}));
    let other = run(&mut s, "font.master.duplicate", json!({"masters": ["m01"]}))["masters"][0]["id"].as_str().unwrap().to_string();
    run(&mut s, "editView.setCursor", json!({"index": 0}));
    // Ctrl+Left is Increase Left Sidebearing.
    let r = run(&mut s, "editView.key", json!({"key": "Left", "mods": ["ctrl"], "layers": [{"item": 0, "layer": other}]}));
    assert_eq!(
        (r["command"]["id"].as_str(), r["command"]["params"]["layer"].clone()),
        (Some("spacing.increaseLeftSidebearing"), json!(other)),
        "{r}"
    );
}
