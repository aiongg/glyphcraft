//! What a quick hand types for a field reaches no tool, no letter and no place under it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use craft::ui::runtime::windows::WindowHost;
use craft::ui::testing::input::key_press;
use egui::{Event, Key, Modifiers, PointerButton};
use serde_json::{Value, json};

use crate::places::testing::{go, press, rect, show, started, steps};
use crate::testing::TestApp;

/// `text` as the keyboard sends it: each key with what it types.
fn typed(text: &str) -> Vec<Event> {
    text.chars()
        .flat_map(|c| {
            let key = Key::from_name(&c.to_ascii_uppercase().to_string()).unwrap();
            [key_press(key, Modifiers::NONE), Event::Text(c.into())]
        })
        .collect()
}

fn alone(key: Key) -> Event {
    key_press(key, Modifiers::NONE)
}

/// The key comes up. Without it egui takes the next press for a repeat of a held key.
fn let_go(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }
}

/// A press on the field `name`.
fn on(t: &mut TestApp, name: &str) -> Vec<Event> {
    let pos = rect(t, name).center();
    let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    vec![Event::PointerMoved(pos), button(true), button(false)]
}

/// What must stay: the steps of the font, the tool, the place.
fn state(t: &TestApp) -> (usize, &'static str, &'static str) {
    (steps(t), t.app.view.tool, t.app.places.as_ref().unwrap().first.place)
}

/// Whether a field shows exactly `text`.
fn shows(t: &mut TestApp, text: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().any(|e| e["role"] == "textInput" && e["value"] == text)
}

/// A color layer for n, with the window of its color open.
fn color(t: &mut TestApp) {
    press(t, "New layer");
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let mut rows = all["elements"].as_array().unwrap().iter().filter(|e| e["role"].as_str().is_some_and(|r| r.starts_with("menuItem")));
    let row = rows.find(|e| e["label"] == "Add color layer").unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": row}));
    t.frames(4);
    press(t, "Layer color");
}

/// The kind of field, the window, how to open it, the field, and what it holds.
type Row = (&'static str, Value, fn(&mut TestApp), &'static str, Option<&'static str>);

/// Font Info over Edit, at the names.
fn names(t: &mut TestApp) {
    t.ok("engine.execute", json!({"command": "font.info", "params": {"page": "names"}}));
}

/// Every kind of field: a press on it, letters that are keys of tools, Delete and an arrow, all in one frame.
#[test]
fn what_is_typed_into_a_field_at_once_is_the_fields() {
    let none: fn(&mut TestApp) = |_| {};
    let rows: [Row; 7] = [
        ("search in a list", json!({"place": "glyphs"}), none, "Find glyph", Some("ev")),
        ("letters to show", json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}), none, "Type a pair", None),
        ("number", json!({"place": "edit", "tool": "space", "glyph": "n"}), none, "Left side value", Some("ev")),
        ("cell of a table", json!({"place": "weights", "glyph": "n"}), none, "Width Bold", Some("ev")),
        ("value of a pair", json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}), none, "Kerning value", Some("ev")),
        ("name", json!({"place": "edit"}), names, "Family name", Some("ev")),
        ("color code", json!({"place": "edit", "glyph": "n"}), color, "Hex color", None),
    ];
    let mut wrong = Vec::new();
    for (kind, place, open, field, holds) in rows {
        let mut t = started();
        go(&mut t, place);
        open(&mut t);
        t.frames(4);
        let before = state(&t);
        let mut events = on(&mut t, field);
        events.extend(typed("ev"));
        events.extend([alone(Key::Delete), alone(Key::ArrowRight)]);
        t.frame_with(events);
        t.frames(3);
        if state(&t) != before {
            wrong.push(format!("{kind}: {before:?} became {:?}", state(&t)));
        }
        if holds.is_some_and(|text| !shows(&mut t, text)) {
            wrong.push(format!("{kind}: the field lacks what was typed"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Escape puts back what is typed in a field, or empties a search. One that finds nothing to put back lets go of the field
/// and does nothing else. The search of Glyphs gives the letters the keys as it is emptied.
#[test]
fn escape_lets_go_of_a_field_with_nothing_to_put_back() {
    let none: fn(&mut TestApp) = |_| {};
    let rows: [(&str, Value, fn(&mut TestApp), &str, usize); 7] = [
        ("search of Glyphs", json!({"place": "glyphs"}), none, "Find glyph", 1),
        ("search in a list", json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}), none, "Type a pair", 2),
        ("number", json!({"place": "edit", "tool": "space", "glyph": "n"}), none, "Left side value", 2),
        ("number with steps", json!({"place": "edit", "glyph": "n"}), none, "Left side", 2),
        ("cell of a table", json!({"place": "weights", "glyph": "n"}), none, "Width Bold", 2),
        ("value of a pair", json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}), none, "Kerning value", 2),
        ("name", json!({"place": "edit"}), names, "Family name", 2),
    ];
    let mut wrong = Vec::new();
    for (kind, place, open, field, after_typing) in rows {
        for (text, presses) in [("", 1), ("ev", after_typing)] {
            let mut t = started();
            go(&mut t, place.clone());
            show(&mut t, "view.showInfo");
            open(&mut t);
            t.frames(4);
            let typing = |t: &TestApp| WindowHost::of(&t.frames.ctx).typing();
            let before = state(&t);
            let press = on(&mut t, field);
            t.frame_with(press);
            t.frames(3);
            t.frame_with(typed(text));
            t.frames(3);
            for press in 0..presses {
                if !typing(&t) {
                    wrong.push(format!("{kind}, `{text}` typed: no field has the keyboard before press {press}"));
                }
                t.frame_with(vec![alone(Key::Escape), let_go(Key::Escape)]);
                t.frames(3);
            }
            if typing(&t) || shows(&mut t, "ev") {
                wrong.push(format!("{kind}, `{text}` typed: the field goes on"));
            }
            if state(&t) != before {
                wrong.push(format!("{kind}, `{text}` typed: {before:?} became {:?}", state(&t)));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The search of Actions is applied by a command, whose answer the window shows a frame or two after the letter.
#[test]
fn a_word_typed_a_letter_a_frame_stays_whole_in_actions() {
    let mut t = started();
    t.ok("engine.execute", json!({"command": "dialog.actions"}));
    t.frames(4);
    let press = on(&mut t, "Search Actions");
    t.frame_with(press);
    for letter in "corner".chars() {
        t.frame_with(typed(&letter.to_string()));
    }
    t.frames(4);
    assert!(shows(&mut t, "corner"));
    assert_eq!(t.app.view.actions.search, "corner");
}

/// Ctrl+P opens Print from every place, also while a number has the keyboard; in Proof it prints the page that shows.
#[test]
fn the_key_of_print_opens_the_dialog_in_every_place() {
    let chord = || vec![key_press(Key::P, Modifiers::COMMAND)];
    for (place, field) in [("edit", None), ("glyphs", None), ("edit", Some("Left sidebearing")), ("proof", None)] {
        let mut t = started();
        go(&mut t, json!({"place": place, "glyph": "n"}));
        if let Some(field) = field {
            go(&mut t, json!({"place": place, "tool": "space"}));
            let press = on(&mut t, field);
            t.frame_with(press);
            t.frames(2);
        }
        t.frame_with(chord());
        t.frames(4);
        assert!(t.app.printing.open, "{place}");
        assert_eq!(!t.app.printing.setup.runs.is_empty(), place == "proof", "{place}: the page of Proof is made of runs");
    }
}

#[test]
fn a_word_typed_at_once_after_the_key_of_the_search_is_searched() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    let before = state(&t);
    let mut events = vec![key_press(Key::K, Modifiers::COMMAND)];
    events.extend(typed("erase"));
    t.frame_with(events);
    t.frames(3);
    assert!(shows(&mut t, "erase"));
    assert_eq!(state(&t), before);
}

/// Return after the last sign of a color code enters the color and does nothing to the points that are held.
#[test]
fn return_after_a_color_code_leaves_the_points_alone() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    color(&mut t);
    t.ok("engine.execute", json!({"command": "edit.selectAll"}));
    t.frames(3);
    let drawn = |t: &TestApp| t.app.session.font().unwrap().glyph("n").unwrap().layers.iter().map(|l| l.shapes.clone()).collect::<Vec<_>>();
    let (shapes, before) = (drawn(&t), state(&t));
    let mut events = on(&mut t, "Hex color");
    events.push(key_press(Key::A, Modifiers::COMMAND));
    events.extend(typed("00ee55"));
    events.push(alone(Key::Enter));
    t.frame_with(events);
    t.frames(3);
    assert!(drawn(&t) == shapes, "the drawing changed");
    assert_eq!((state(&t).1, state(&t).2), (before.1, before.2));
}
