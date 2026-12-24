//! What the canvas promises its tools, without a window.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use craft::behavior::kurbo::Point;
use egui::{Rect, pos2, vec2};
use glyphcraft_textlayout::Item;

use serde_json::json;

use super::eye::Eye;
use super::texts::{At, Own, RECORD, Stack, Text};
use crate::places::testing::{chord, found, go, kept, key, sides, window};
use crate::testing::TestApp;

fn items(text: &str) -> Vec<Item> {
    text.chars().map(|c| if c == '\n' { Item::LineBreak } else { Item::Missing(c) }).collect()
}

fn words(stack: &Stack) -> Vec<String> {
    stack.mine().iter().map(|t| super::texts::spell(t.items.items())).collect()
}

/// Undo goes back through the texts and the font in the order things happened.
#[test]
fn a_step_of_the_texts_keeps_its_place_among_those_of_the_font() {
    let mut stack = Stack::default();
    let id = stack.add(3, Text::new(items("a"), At::default(), 100.0), None).unwrap();
    for c in ["b", "c"] {
        stack.write(id, 3, |text| assert!(text.replace(text.items.len()..text.items.len(), items(c))));
    }
    stack.look(id, |text| text.size = 50.0);
    assert!(!stack.undo(4), "the font was changed after the typing");
    assert!(stack.undo(3));
    assert_eq!((words(&stack), stack.mine()[0].size), (vec!["a".to_string()], 50.0), "typing is one step, the size none");
    assert!(stack.undo(3) && words(&stack).is_empty() && !stack.undo(3));
    assert!(!stack.redo(2) && stack.redo(3) && stack.redo(3));
    assert_eq!(words(&stack), ["abc"]);
}

#[test]
fn what_a_line_has_of_its_own_stays_with_it() {
    let mut text = Text::new(items("one\ntwo\nthree"), At::default(), 100.0);
    let bold = Own { at: Some(At { name: "Bold".into(), location: Vec::new() }), features: None };
    text.own.insert(1, bold.clone());
    assert!(text.replace(0..0, items("x\n")));
    assert_eq!(text.own.keys().copied().collect::<Vec<_>>(), [2]);
    assert!(text.replace(8..8, items("\n")));
    assert_eq!(text.own.keys().copied().collect::<Vec<_>>(), [2, 3], "a line broken in two");
    assert!(text.replace(0..6, Vec::new()));
    assert_eq!(text.own.keys().copied().collect::<Vec<_>>(), [1], "a joined line looks as the one it joined");
}

#[test]
fn a_zoom_keeps_the_point_under_the_pointer() {
    let mut eye = Eye { paper: Rect::from_min_size(pos2(40.0, 60.0), vec2(800.0, 600.0)), at: Point::new(-20.0, 10.0), zoom: 1.0 };
    let at = pos2(300.0, 200.0);
    let before = eye.to_canvas(at);
    eye.grow(3.0, at);
    let after = eye.to_canvas(at);
    assert!((before - after).hypot() < 1e-6 && eye.to_screen(after).distance(at) < 1e-3);
}

/// Edit over the test font, at n.
fn edit() -> TestApp {
    let mut t = window();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t.frames(4);
    t
}

/// The words of the person's texts as a save writes them into the font.
fn saved(t: &mut TestApp, name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-edit-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Texts.glyphcraft")}}));
    t.frames(3);
    let out = kept(t, RECORD).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[test]
fn typed_letters_stand_in_the_text_and_undo_takes_them_back() {
    let mut t = edit();
    key(&mut t, "t", json!({}));
    t.ok("ui.text", json!({"text": "hoho"}));
    t.frames(3);
    assert!(saved(&mut t, "typed").contains("hoho"));
    chord(&mut t, "z");
    assert!(!saved(&mut t, "undone").contains("hoho"));
}

#[test]
fn the_held_letter_is_drawn_inside_its_text() {
    let mut t = edit();
    let before = sides(&t, "n", 0);
    chord(&mut t, "a");
    key(&mut t, "ArrowRight", json!({}));
    assert_eq!(sides(&t, "n", 0).0, before.0 + 1.0);
}

#[test]
fn choosing_tools_changes_neither_the_texts_nor_the_font() {
    let mut t = edit();
    let before = (sides(&t, "n", 0), t.app.session.active().unwrap().history.undo.len());
    for tool in ["t", "Escape", "p", "n", "o", "o", "r", "s", "k", "h", "v"] {
        key(&mut t, tool, json!({}));
    }
    assert_eq!((sides(&t, "n", 0), t.app.session.active().unwrap().history.undo.len()), before);
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["place"], "edit");
}

#[test]
fn a_weight_of_the_row_goes_to_the_text_one_works_in() {
    let mut t = edit();
    key(&mut t, "t", json!({}));
    t.ok("ui.text", json!({"text": "o"}));
    key(&mut t, "Escape", json!({}));
    key(&mut t, "3", json!({}));
    t.frames(4);
    assert!(saved(&mut t, "weight").contains("Bold"));
}

/// The first text of a font may lack the letter Edit is opened at.
#[test]
fn edit_opens_at_the_letter_asked_for() {
    let mut t = window();
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "H"}));
    assert!(found(&mut t, "Left of H").is_some());
}

#[test]
fn a_letter_no_text_has_is_offered_and_is_not_one_of_the_texts() {
    let mut t = edit();
    key(&mut t, "t", json!({}));
    chord(&mut t, "a");
    t.ok("ui.text", json!({"text": "nn"}));
    key(&mut t, "Escape", json!({}));
    go(&mut t, json!({"place": "edit", "glyph": "H"}));
    t.frames(4);
    assert!(!saved(&mut t, "offer").contains('H'), "the strip is no text of the person's");
    crate::places::testing::press(&mut t, "Keep");
    assert!(saved(&mut t, "keep").contains('H'));
}
