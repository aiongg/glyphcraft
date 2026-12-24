//! What the canvas promises its tools, without a window.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use craft::behavior::kurbo::Point;
use egui::{Rect, pos2, vec2};
use glyphcraft_textlayout::Item;

use super::eye::Eye;
use super::texts::{At, Own, Stack, Text};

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
