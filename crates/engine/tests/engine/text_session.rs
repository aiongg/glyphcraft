//! The Edit View text commands headless: typing, deleting, moving the cursor by item, word and text, stepping the
//! current glyph, placeholders, the writing direction and kerning mode, the laid-out line, separate tabs, and a
//! failing command that changes nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A new font with `space`, `n`, `o` and `v` (in that glyph order after the default glyphs, if any).
fn font() -> Session {
    let mut s = Session::with_document();
    for (name, unicode) in [("space", "0020"), ("n", "006E"), ("o", "006F"), ("v", "0076")] {
        if s.font().unwrap().glyph(name).is_none() {
            run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [unicode]}));
        }
    }
    s
}

fn text(s: &mut Session, tab: &str) -> Value {
    run(s, "editView.getText", json!({"tab": tab}))
}

#[test]
fn typing_deleting_and_moving_the_cursor() {
    let mut s = font();
    let t = run(&mut s, "editView.insertText", json!({"tab": "a", "chars": "no on"}));
    assert_eq!(t["items"], json!(["n", "o", "space", "o", "n"]));
    assert_eq!((t["cursor"].clone(), t["current"].clone(), t["text"].clone()), (json!(5), json!("n"), json!("no on")));

    // Backspace removes the item before the cursor; Delete at the end changes nothing.
    let t = run(&mut s, "editView.delete", json!({"tab": "a"}));
    assert_eq!((t["items"].clone(), t["cursor"].clone()), (json!(["n", "o", "space", "o"]), json!(4)));
    let t = run(&mut s, "editView.delete", json!({"tab": "a", "forward": true}));
    assert_eq!(t["items"].as_array().unwrap().len(), 4);

    // By word: back to the start of "o", back again to the start of "no", forward to its end.
    assert_eq!(run(&mut s, "editView.moveCursor", json!({"tab": "a", "by": "word", "forward": false}))["cursor"], 3);
    assert_eq!(run(&mut s, "editView.moveCursor", json!({"tab": "a", "by": "word", "forward": false}))["cursor"], 0);
    let t = run(&mut s, "editView.moveCursor", json!({"tab": "a", "by": "word", "extend": true}));
    assert_eq!((t["cursor"].clone(), t["selection"].clone()), (json!(2), json!([0, 2])));
    // An item step without `extend` collapses the selection to its edge on that side.
    let t = run(&mut s, "editView.moveCursor", json!({"tab": "a", "by": "item", "forward": false}));
    assert_eq!((t["cursor"].clone(), t["selection"].clone()), (json!(0), json!([0, 0])));
    let t = run(&mut s, "editView.moveCursor", json!({"tab": "a", "by": "text", "extend": true}));
    assert_eq!(t["selection"], json!([0, 4]));

    // Typing replaces the selection; a `/name` escape names a glyph.
    let t = run(&mut s, "editView.insertText", json!({"tab": "a", "text": "/v n"}));
    assert_eq!((t["items"].clone(), t["cursor"].clone()), (json!(["v", "n"]), json!(2)));
    let t = run(&mut s, "editView.setCursor", json!({"tab": "a", "index": 0, "selectionLength": 1}));
    assert_eq!((t["current"].clone(), t["selection"].clone()), (json!("v"), json!([0, 1])));
}

#[test]
fn placeholders_glyph_steps_direction_and_kerning_mode() {
    let mut s = font();
    run(&mut s, "editView.setText", json!({"glyphs": ["n", "o"]}));
    run(&mut s, "editView.setCursor", json!({"index": 1}));
    let t = run(&mut s, "edit.addPlaceholder", json!({"at": 0}));
    assert_eq!(t["items"], json!([{"placeholder": true}, "n", "o"]));
    // The tab named by default is "1".
    assert_eq!(t["tab"], "1");

    // Next Glyph replaces the current glyph in the text with the glyph after it in the glyph order.
    run(&mut s, "editView.setCursor", json!({"index": 1}));
    let t = run(&mut s, "editView.nextGlyph", json!({}));
    assert_eq!((t["items"][1].clone(), t["current"].clone()), (json!("o"), json!("o")));
    // Through a list: a glyph not listed steps to the first listed one.
    let t = run(&mut s, "editView.nextVisibleGlyph", json!({"listed": ["v", "n"]}));
    assert_eq!(t["current"], "v");
    let t = run(&mut s, "editView.previousVisibleGlyph", json!({"listed": ["v", "n"]}));
    assert_eq!(t["current"], "v");

    let t = run(&mut s, "editView.setWritingDirection", json!({"direction": "rtl"}));
    assert_eq!(t["direction"], "rtl");
    assert_eq!(run(&mut s, "kerning.setMode", json!({}))["kerning"], "locked");
    assert_eq!(run(&mut s, "kerning.setMode", json!({}))["kerning"], "none");
    assert_eq!(run(&mut s, "kerning.setMode", json!({"mode": "kerning"}))["kerning"], "kerning");
}

#[test]
fn the_layout_places_each_item_and_tabs_keep_their_own_text() {
    let mut s = font();
    let revision = s.doc().unwrap().revision;
    run(&mut s, "editView.setText", json!({"tab": 7, "chars": "no"}));
    run(&mut s, "editView.setText", json!({"tab": "other", "chars": "v"}));
    let t = run(&mut s, "editView.getText", json!({"tab": "7", "layout": true}));
    let placed = t["layout"]["placed"].as_array().unwrap();
    assert_eq!(placed.len(), 2);
    assert_eq!((placed[0]["glyph"].clone(), placed[1]["glyph"].clone()), (json!("n"), json!("o")));
    let width = s.font().unwrap().glyph("n").unwrap().layers[0].width;
    assert_eq!(placed[1]["x"].as_f64().unwrap(), placed[0]["x"].as_f64().unwrap() + width);
    assert_eq!(text(&mut s, "other")["items"], json!(["v"]));
    // A tab with no text answers an empty one.
    assert_eq!(text(&mut s, "new")["items"], json!([]));
    // Text sessions are not edits: the document keeps its revision.
    assert_eq!(s.doc().unwrap().revision, revision);
}

#[test]
fn a_failing_text_command_changes_nothing() {
    let mut s = font();
    run(&mut s, "editView.setText", json!({"tab": "a", "chars": "no"}));
    let before = text(&mut s, "a");
    for (id, p) in [
        ("editView.insertText", json!({"tab": "a", "glyphs": ["n", "nope"]})),
        ("editView.insertText", json!({"tab": "a", "chars": "v", "at": 3})),
        ("editView.insertText", json!({"tab": "a", "chars": "v", "at": 0, "replace": [0, 1]})),
        ("editView.insertText", json!({"tab": "a", "chars": "v", "replace": [2, 1]})),
        ("editView.setCursor", json!({"tab": "a", "index": 1, "selectionLength": 5})),
        ("editView.setCursor", json!({"tab": "a", "index": 0, "glyph": "nope"})),
        ("editView.setWritingDirection", json!({"tab": "a", "direction": "up"})),
        ("editView.moveCursor", json!({"tab": "a", "by": "line"})),
        ("kerning.setMode", json!({"tab": "a", "mode": "loose"})),
        ("editView.nextVisibleGlyph", json!({"tab": "a", "listed": ["nope"]})),
        ("editView.setText", json!({"tab": "", "chars": "v"})),
        ("editView.setText", json!({"tab": "x".repeat(65), "chars": "v"})),
        ("editView.setText", json!({"tab": "a", "chars": "n".repeat(10_001)})),
    ] {
        assert!(s.execute(id, &p).is_err(), "{id} {p} should fail");
        assert_eq!(text(&mut s, "a"), before, "{id} {p} changed the text");
    }
    // A failing step of a batch takes the text edits before it back too.
    let steps = json!({"steps": [
        {"command": "editView.insertText", "params": {"tab": "a", "chars": "v"}},
        {"command": "editView.setCursor", "params": {"tab": "a", "index": 99}},
    ]});
    assert!(s.execute("command.batch", &steps).is_err());
    assert_eq!(text(&mut s, "a"), before);
}

#[test]
fn previous_glyph_steps_back_in_the_glyph_order_and_stops_at_the_first() {
    let mut s = font();
    let order: Vec<String> = s.font().unwrap().glyphs.iter().map(|g| g.name.clone()).collect();
    run(&mut s, "editView.setText", json!({"glyphs": ["n", "o"]}));
    let current = run(&mut s, "editView.setCursor", json!({"index": 1}))["current"].as_str().unwrap().to_string();
    let at = order.iter().position(|n| *n == current).unwrap();
    let t = run(&mut s, "editView.previousGlyph", json!({}));
    assert_eq!(t["current"], json!(order[at - 1]), "{t}");
    assert_eq!(t["items"].as_array().unwrap().len(), 2, "the glyph is replaced, not added: {t}");
    let t = run(&mut s, "editView.nextGlyph", json!({}));
    assert_eq!(t["current"], json!(current), "Next Glyph undoes the step");

    // At the first glyph of the font nothing changes.
    let first = order[0].clone();
    run(&mut s, "editView.setText", json!({"glyphs": [first]}));
    let before = run(&mut s, "editView.setCursor", json!({"index": 0}));
    if before["current"] == json!(first) {
        let t = run(&mut s, "editView.previousGlyph", json!({}));
        assert_eq!((t["items"].clone(), t["current"].clone()), (before["items"].clone(), before["current"].clone()));
    }
}
