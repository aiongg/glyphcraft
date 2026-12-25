//! The Kern tool, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::rc::Rc;

use craft::ui::runtime::commands::CommandRef;
use egui::{CursorIcon, PointerButton, pos2};
use glyphcraft_engine::Session;
use glyphcraft_model::Param;
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_spacing::LINK_WITH_FIRST_MASTER;
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex};
use serde_json::{Value, json};

mod between;
mod form;
mod further_axis;
mod groups;
mod list;
mod sheet;

use self::form::{choose, exception};
use super::seen::{NOTE, Seen, State};
use super::values::Pair;
use super::{Kern, Target, in_steps};
use crate::app::clipboard::PasteKind;
use crate::places::edit::texts::RECORD;
use crate::places::frame::work::whole;
use crate::places::shared::doc::Doc;
use crate::places::shared::line::Side;
use crate::places::shared::store::View;
use crate::places::testing::{
    chord, clashes, drag, font, font_of, found, go, hover, kept, key, masters, numbers, press, rect, said, steps, two_axes, type_into,
};
use crate::testing::TestApp;

/// What applies between two letters in a drawing, the one read first first.
fn kern_in(s: &Session, direction: Direction, first: &str, second: &str, master: usize) -> Option<f64> {
    let id = masters(s)[master].clone();
    KernIndex::new(s.font().unwrap()).lookup(direction, &id, first, second).unwrap().map(|a| a.value)
}

fn kern(t: &TestApp, left: &str, right: &str, master: usize) -> Option<f64> {
    kern_in(&t.app.session, Direction::Ltr, left, right, master)
}

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(3);
}

/// The pair in the options bar.
fn held(t: &mut TestApp) -> String {
    let all = t.ok("ui.elements", json!({"role": "textInput", "prefix": "Pair"}));
    let field = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Pair");
    field.unwrap_or_else(|| panic!("no pair in {all}"))["value"].as_str().unwrap_or_default().to_string()
}

/// Types the value of the held pair in the options bar.
fn kern_by(t: &mut TestApp, value: &str) {
    let field = numbers(t, "Kerning").remove(0);
    type_into(t, &field, value);
}

/// The window over `session`, in Edit with Kern at the pair.
fn started(session: Session, first: &str, second: &str) -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = session;
    t.frames(2);
    go(&mut t, json!({"place": "edit", "tool": "kern", "pair": [first, second]}));
    t
}

/// After a pick with the pointer the keyboard is not left on the button the menu hangs from.
#[test]
fn the_arrows_go_to_the_canvas_after_a_pick_in_a_menu() {
    let mut t = started(font(), "n", "o");
    press(&mut t, "Sort Pairs");
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let mut rows = all["elements"].as_array().unwrap().iter().filter(|e| e["role"].as_str().is_some_and(|r| r.starts_with("menuItem")));
    let row = rows.next_back().unwrap_or_else(|| panic!("no menu in {all}"))["id"].clone();
    t.ok("ui.click", json!({"element": row}));
    t.frames(4);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert!(kern(&t, "n", "o", 0).is_some_and(|value| value < 0.0));
}

/// With a pair held, Copy, Cut, Paste and Delete are about its value: the drawings of its letters stay. Delete has no row in
/// the menu bar: one gives it with a key or from Search.
#[test]
fn the_edit_menu_leaves_the_drawings_of_a_held_pair() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -10}));
    let drawn = |t: &TestApp| ["n", "o"].map(|name| format!("{:?}", t.app.session.font().unwrap().glyph(name).unwrap().layers));
    let before = drawn(&t);
    let mut choose = |command: &str| {
        t.ok("ui.menu.invoke", json!({"command": command}));
        t.frames(3);
        (kern(&t, "n", "o", 0), drawn(&t))
    };
    assert_eq!(choose("edit.copy"), (Some(-10.0), before.clone()));
    assert_eq!(choose("edit.cut"), (None, before.clone()));
    t.ok("engine.execute", json!({"command": "edit.undo"}));
    t.frames(2);
    assert_eq!(kern(&t, "n", "o", 0), Some(-10.0));
    t.app.fire(CommandRef::new("edit.delete"));
    t.frames(3);
    assert_eq!((kern(&t, "n", "o", 0), drawn(&t)), (None, before.clone()));
    // Paste asks for kerning, and never for something to draw.
    t.ok("ui.menu.invoke", json!({"command": "edit.paste"}));
    let asked: Vec<PasteKind> = (0..3)
        .filter_map(|_| {
            t.frame();
            t.app.clipboard.request
        })
        .collect();
    assert!(!asked.is_empty() && asked.iter().all(|kind| *kind == PasteKind::KerningPairs), "{asked:?}");
    assert_eq!(drawn(&t), before);
}

#[test]
fn arrows_kern_the_gap_in_the_weight_of_its_line_as_one_step() {
    let mut t = started(font(), "n", "o");
    let before = steps(&t);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({"shift": true}));
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n", "o", 1)), (Some(-11.0), None));
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(kern(&t, "n", "o", 0), None);
}

#[test]
fn a_value_typed_in_the_options_bar_kerns_and_delete_takes_it_away() {
    let mut t = started(font(), "n", "o");
    kern_by(&mut t, "-40");
    assert_eq!(kern(&t, "n", "o", 0), Some(-40.0));
    key(&mut t, "Delete", json!({}));
    assert_eq!(kern(&t, "n", "o", 0), None);
}

/// Tab writes the value that is typed at a gap and goes on typing at the next one.
#[test]
fn tab_writes_a_typed_value_and_goes_to_the_next_gap() {
    let mut s = font();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "noh", "size": 200.0}]}})).unwrap();
    let mut t = started(s, "n", "o");
    let before = steps(&t);
    key(&mut t, "=", json!({}));
    for (text, end) in [("-30", "Tab"), ("-20", "Return")] {
        t.frames(4);
        t.ok("ui.text", json!({"text": text}));
        key(&mut t, end, json!({}));
    }
    t.frames(4);
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "o", "h", 0)), (Some(-30.0), Some(-20.0)), "{}", said(&mut t));
    assert_eq!(steps(&t), before + 2);
    key(&mut t, "=", json!({}));
    t.frames(4);
    t.ok("ui.text", json!({"text": "close"}));
    key(&mut t, "Return", json!({}));
    assert_eq!((said(&mut t), steps(&t)), (json!("Not a number"), before + 2));
}

/// At a width between two drawn ones a change goes to the drawings on both sides as one step. The sign names them, and so
/// does the window at each way to change the pair.
#[test]
fn a_change_between_the_drawings_names_those_it_goes_to() {
    let mut t = started(two_axes(), "n", "o");
    key(&mut t, "ArrowLeft", json!({}));
    assert!(!said(&mut t).to_string().contains("Changed in"), "at a drawn weight");
    key(&mut t, "Delete", json!({}));
    assert!(found(&mut t, "Masters that change").is_none());
    go(&mut t, json!({"place": "edit", "axes": {"wdth": 88}, "weight": 0}));
    t.frames(4);
    assert!(found(&mut t, "Masters that change: Regular, Narrow Regular").is_some());
    for (how, value) in [("arrow", Some(-10.0)), ("typed", Some(-50.0)), ("none", None)] {
        let before = steps(&t);
        match how {
            "arrow" => key(&mut t, "ArrowLeft", json!({"shift": true})),
            "typed" => kern_by(&mut t, "-50"),
            _ => key(&mut t, "Delete", json!({})),
        }
        assert_eq!(said(&mut t), "Changed in Regular, Narrow Regular", "{how}");
        // Long enough for a run of presses to end.
        t.frames(60);
        assert_eq!([0, 1, 2, 3].map(|master| kern(&t, "n", "o", master)), [value, None, value, None], "{how}");
        assert_eq!(steps(&t), before + 1, "{how}");
    }
}

#[test]
fn a_gap_is_dragged_at_once_and_one_undo_takes_the_drag_back() {
    let mut t = started(font(), "n", "o");
    let before = steps(&t);
    let value = rect(&mut t, "Kerning 0");
    let from = pos2(value.center().x, value.top() - 40.0);
    drag(&mut t, PointerButton::Primary, from, pos2(from.x + 30.0, from.y));
    assert!(kern(&t, "n", "o", 0).is_some_and(|v| v > 0.0 && v % 2.0 == 0.0), "{:?}", kern(&t, "n", "o", 0));
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(kern(&t, "n", "o", 0), None);
}

/// A drag takes even values, also from an odd one, and back at the press the gap has the value it had.
#[test]
fn a_dragged_gap_goes_in_steps_of_2() {
    for (from, by, to) in [(0.0, 0.4, 0.0), (0.0, 5.2, 6.0), (-31.0, 0.0, -31.0), (-31.0, -1.6, -32.0), (-31.0, 12.0, -20.0)] {
        assert_eq!(from + in_steps(from, by), to, "{from} by {by}");
    }
}

/// n and o kerned by -30 and o and n by 20, over `texts`, at the first pair n o.
fn kerned(texts: Value) -> TestApp {
    let mut s = font();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": texts}})).unwrap();
    let mut t = started(s, "n", "o");
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -30}));
    run(&mut t, "kerning.setPair", json!({"left": "o", "right": "n", "value": 20}));
    t
}

/// Every gap with a value has it under it, and one takes a gap and drags it at that value.
#[test]
fn every_kerned_gap_shows_its_value_and_is_dragged_there() {
    let mut t = kerned(json!([{"text": "nonoh", "size": 200}]));
    let held = rect(&mut t, "Kerning \u{2212}30");
    let mut row: Vec<_> =
        t.frames.texts().iter().filter(|run| held.y_range().contains(run.rect.center().y) && run.rect.right() > held.left()).collect();
    row.sort_by(|a, b| a.rect.left().total_cmp(&b.rect.left()));
    let values: Vec<&str> = row.iter().take(3).map(|run| run.text.as_str()).collect();
    assert_eq!(values, ["\u{2212}30", "+20", "\u{2212}30"]);
    let (at, before) = (row[1].rect.center(), steps(&t));
    drag(&mut t, PointerButton::Primary, at, pos2(at.x + 30.0, at.y));
    assert!(kern(&t, "o", "n", 0).is_some_and(|value| value > 20.0), "{:?}", kern(&t, "o", "n", 0));
    assert_eq!((kern(&t, "n", "o", 0), steps(&t)), (Some(-30.0), before + 1));
}

/// Only the line in use has the marks of the tool.
#[test]
fn a_line_that_is_not_in_use_has_no_values() {
    let mut t = kerned(json!([{"text": "no", "size": 100}, {"text": "no", "size": 100}]));
    let mut tops = Vec::new();
    for _ in 0..2 {
        let held = rect(&mut t, "Kerning \u{2212}30");
        let over = |x: f32| (x - held.center().x).abs() < 3.0;
        assert_eq!(t.frames.texts().iter().filter(|run| run.text == "\u{2212}30" && over(run.rect.center().x)).count(), 1);
        tops.push(held.top());
        key(&mut t, "ArrowDown", json!({}));
    }
    assert!(tops[0] < tops[1], "Down went on to the second line: {tops:?}");
}

#[test]
fn a_group_shares_the_value_until_one_letter_kerns_alone_and_comes_back() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    key(&mut t, "ArrowLeft", json!({}));
    exception(&mut t, "First glyph");
    key(&mut t, "ArrowLeft", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-2.0), Some(-1.0)));
    choose(&mut t, "First glyph", "Group");
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-1.0), Some(-1.0)));
}

/// Kerning a letter alone is a step like any other, also while the pair has no value: undo takes it back and leaves the text.
#[test]
fn a_letter_that_kerns_alone_is_one_step_whatever_the_value() {
    for value in [0, -30] {
        let mut t = started(font(), "n", "o");
        run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
        if value != 0 {
            run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": value}));
        }
        let shows = |t: &mut TestApp| (kern(t, "n", "o", 0), kern(t, "h", "o", 0), t.ok("ui.inspect", json!({}))["editText"].clone());
        let (before, was) = (steps(&t), shows(&mut t));
        key(&mut t, "Q", json!({}));
        assert_eq!((kern(&t, "n", "o", 0), steps(&t)), (Some(f64::from(value)), before + 1), "{value}");
        t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
        t.frames(4);
        assert_eq!((shows(&mut t), steps(&t)), (was, before), "{value}");
    }
}

/// Over the whole of a line the pointer shows that a press takes a gap, and the press takes the nearest one.
#[test]
fn the_pointer_takes_the_gap_between_the_middles_of_two_letters() {
    let mut t = started(font(), "n", "o");
    let held = rect(&mut t, "Kerning 0").center();
    let over = |x: f32| pos2(x, held.y - 40.0);
    for off in [-20.0, -10.0, 0.0, 10.0, 20.0] {
        assert_eq!(hover(&mut t, over(held.x + off)), CursorIcon::ResizeHorizontal, "{off}");
    }
    // Far enough to be nearer to the next gap, on the side where there is one.
    let mut taken = Vec::new();
    for off in [80.0, -80.0] {
        go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
        let from = rect(&mut t, "Kerning 0").center().x;
        let at = over(from + off);
        if hover(&mut t, at) == CursorIcon::ResizeHorizontal {
            drag(&mut t, PointerButton::Primary, at, at);
            let now = rect(&mut t, "Kerning 0").center().x;
            assert!((now - at.x).abs() < off.abs(), "{from} {} {now}", at.x);
            taken.push(now);
        }
    }
    assert!(!taken.is_empty());
}

/// A weight that has the kerning of another one says so and offers nothing to press.
#[test]
fn kerning_of_another_weight_is_locked() {
    let mut s = font();
    s.edit("link", |font| {
        let masters = std::sync::Arc::make_mut(&mut font.masters);
        masters[1].params.0.push(Param::new(LINK_WITH_FIRST_MASTER, Plist::Bool(true)));
        Ok(())
    })
    .unwrap();
    let mut t = started(s, "n", "o");
    let gap = rect(&mut t, "Kerning 0").center();
    let at = pos2(gap.x, gap.y - 40.0);
    assert_eq!(hover(&mut t, at), CursorIcon::ResizeHorizontal);
    let before = steps(&t);
    chord(&mut t, "2");
    let gap = rect(&mut t, "Kerning 0").center();
    assert_eq!(hover(&mut t, pos2(gap.x, gap.y - 40.0)), CursorIcon::Default);
    assert!(found(&mut t, "Kerning of ").is_some());
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Delete", json!({}));
    assert_eq!(steps(&t), before);
}

fn group_of(t: &TestApp, name: &str) -> Option<String> {
    GroupSide::Right.of(&t.app.session.font().unwrap().glyph(name).unwrap().kern_groups).map(str::to_string)
}

/// Delete with Alt on the canvas takes the held pair out of every weight, not points out of a drawing.
#[test]
fn delete_with_alt_on_the_canvas_takes_the_pair_out_of_every_weight() {
    let mut t = started(font(), "n", "o");
    for master in masters(&t.app.session) {
        run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -30, "master": master}));
    }
    key(&mut t, "Delete", json!({"alt": true}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n", "o", 1)), (None, None));
}

#[test]
fn every_control_of_all_groups_has_an_id_of_its_own() {
    let mut t = started(font(), "n", "o");
    for name in ["n", "h", "H", "o"] {
        run(&mut t, "kerning.setRightGroup", json!({"glyphs": [name], "group": name}));
        run(&mut t, "kerning.setPair", json!({"left": format!("@{name}"), "right": "o", "value": -30}));
    }
    t.ok("ui.key", json!({"key": "G"}));
    for _ in 0..6 {
        t.frame();
        assert_eq!(clashes(&t), [""; 0]);
    }
}

#[test]
fn a_pair_read_from_right_to_left_is_kerned_as_it_is_read() {
    let mut t = started(font_of(&[0x5E8, 0x5D0], &[]), "uni05E8", "uni05D0");
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!(kern_in(&t.app.session, Direction::Rtl, "uni05E8", "uni05D0", 0), Some(1.0), "the second letter goes left, so wider");
}

/// Kerning is of the letters one asked for, also when the font's features put others in their place.
#[test]
fn a_pair_asked_for_is_held_also_when_the_font_makes_other_letters_of_it() {
    let mut s = font();
    s.execute("glyph.newGlyph", &json!({"name": "n.alt"})).unwrap();
    s.execute("font.features.addFeature", &json!({"tag": "ccmp", "automatic": false, "code": "sub n by n.alt;"})).unwrap();
    let mut t = started(s, "n", "o");
    t.frames(8);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n.alt", "o", 0)), (Some(-1.0), None));
}

/// The lines of the canvas.
fn lines(t: &TestApp) -> Vec<String> {
    let state = whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    state["texts"]["texts"].as_array().unwrap().iter().map(|text| text["text"].as_str().unwrap().to_string()).collect()
}

/// Tab puts the next letter of the group in the place of the second glyph, Shift with Tab in the place of the first, in the
/// line itself. After the last letter comes the first; without a group the glyph stays.
#[test]
fn tab_puts_the_letters_of_a_group_in_the_pair() {
    let mut s = font();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "noo", "size": 200.0}]}})).unwrap();
    let mut t = started(s, "n", "o");
    let tab = |t: &mut TestApp, shift: bool| {
        key(t, "Tab", json!({"shift": shift}));
        t.frames(4);
        (held(t), lines(t))
    };
    let shows = |pair: &str| (pair.to_string(), vec![format!("{pair}o")]);
    assert_eq!(tab(&mut t, false), shows("no"));
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h", "H"], "group": "n"}));
    run(&mut t, "kerning.setLeftGroup", json!({"glyphs": ["o", "h"], "group": "o"}));
    assert_eq!(tab(&mut t, false), shows("nh"));
    assert_eq!(tab(&mut t, false), shows("no"));
    let seen: Vec<_> = (0..3).map(|_| tab(&mut t, true)).collect();
    assert_eq!(seen[2], shows("no"), "{seen:?}");
    assert!(["ho", "Ho"].into_iter().all(|pair| seen.contains(&shows(pair))), "{seen:?}");
}

/// Behind the held pair stand the letters that take its value: not the pair's own ones, nor one with a value of its own.
#[test]
fn the_letters_behind_a_pair_are_those_that_move_with_it() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h", "H"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -30}));
    run(&mut t, "kerning.setPair", json!({"left": "H", "right": "o", "value": 10}));
    let doc = Doc::read(&mut t.app.session, None).unwrap();
    let view = View { doc, weight: 0, store: Default::default() };
    let mut kern = Kern::default();
    let reach = kern.reach(&Target { line: 0, gap: 0, pair: ("n".into(), "o".into()), view });
    assert_eq!(reach.along(Side::Left).map(|n| &**n).collect::<Vec<_>>(), ["h"]);
    assert_eq!(reach.along(Side::Right).count(), 0);
    press(&mut t, "Show Group Members");
    let on = t.ok("ui.elements", json!({"limit": 2000}))["elements"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["label"] == "Show Group Members" && e["toggled"] == true);
    assert!(on, "the switch is on");
}

/// From the start every kerned gap of the line has its value under it, and Show Numbers takes them away.
#[test]
fn every_kerned_gap_has_its_value_until_the_numbers_are_off() {
    let mut s = font();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "nohn", "size": 200.0}]}})).unwrap();
    let first = masters(&s)[0].clone();
    for (left, right, value) in [("n", "o", -30), ("h", "n", -47)] {
        s.execute("kerning.setPair", &json!({"left": left, "right": right, "value": value, "master": first})).unwrap();
    }
    let mut t = started(s, "n", "o");
    // Beside the number, of whatever sign for minus.
    let shows = |t: &TestApp| t.frames.texts().iter().any(|run| run.text.ends_with("47") && run.text.chars().count() == 3);
    assert!(shows(&t));
    press(&mut t, "Show Numbers");
    assert!(!shows(&t));
}

/// Delete takes the kerning of the held pair out of the weight of its line, with Alt out of every weight, and never the
/// letter.
#[test]
fn delete_on_the_canvas_takes_the_kerning_away() {
    let mut s = font();
    for master in masters(&s) {
        s.execute("kerning.setPair", &json!({"left": "n", "right": "o", "value": -30, "master": master})).unwrap();
    }
    let mut t = started(s, "n", "o");
    key(&mut t, "Delete", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n", "o", 1)), (None, Some(-30.0)));
    key(&mut t, "Delete", json!({"alt": true}));
    assert_eq!(kern(&t, "n", "o", 1), None);
    let before = steps(&t);
    key(&mut t, "Delete", json!({}));
    assert_eq!(steps(&t), before, "nothing is left to delete");
    assert!(t.app.dialogs.open.is_none() && t.app.session.font().unwrap().glyph("n").is_some());
}

#[test]
fn groups_come_from_the_shapes_and_keep_the_pairs() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -30}));
    let before = steps(&t);
    key(&mut t, "G", json!({}));
    press(&mut t, "Right side");
    press(&mut t, "Groups from Shapes…");
    t.frames(4);
    assert_eq!((group_of(&t, "n"), steps(&t)), (None, before), "the dialog asks first");
    press(&mut t, "Create 2 Groups");
    assert!(group_of(&t, "n").is_some() && group_of(&t, "h") == group_of(&t, "n"));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-30.0), Some(-30.0)));
    assert_eq!(steps(&t), before + 1);
}

/// A font of boxes with these names and characters; `\0` stands for none.
fn boxes(letters: &[(&str, char)]) -> Session {
    let mut s = Session::with_document();
    for (i, (name, c)) in letters.iter().enumerate() {
        let width = 300.0 + 10.0 * i as f64;
        if s.font().unwrap().glyph(name).is_none() {
            s.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
        }
        s.execute("path.addRectangle", &json!({"glyph": name, "x": 40, "y": 0, "width": width, "height": 500})).unwrap();
        s.execute("spacing.setWidth", &json!({"glyphs": [name], "value": width + 80.0})).unwrap();
        if *c != '\0' {
            let code = format!("{:04X}", u32::from(*c));
            s.execute("glyph.setUnicodes", &json!({"glyphs": [name], "unicodes": [code]})).unwrap();
        }
    }
    s
}

/// The first weight of [`boxes`], as places read it.
pub(super) fn view_of(letters: &[(&str, char)]) -> View {
    let doc = Doc::read(&mut boxes(letters), None).unwrap();
    View { doc, weight: 0, store: Rc::default() }
}

/// Edit with Kern over Latin, Hebrew and Arabic letters, at the pair of `first` and `second` as one reads them.
fn turned(first: &str, second: &str) -> TestApp {
    let mut s = boxes(&[
        ("n", 'n'),
        ("o", 'o'),
        ("one", '1'),
        ("alef-hb", 'א'),
        ("dalet-hb", 'ד'),
        ("resh-hb", 'ר'),
        ("alef-ar", 'ا'),
        ("beh-ar", 'ب'),
        ("beh-ar.init", '\0'),
        ("reh-ar", 'ر'),
        ("reh-ar.fina", '\0'),
        ("waw-ar", 'و'),
        ("waw-ar.fina", '\0'),
    ]);
    s.execute("font.features.update", &json!({})).unwrap();
    started(s, first, second)
}

/// What applies between two letters read from right to left, in the order one reads.
fn kern_left(t: &TestApp, first: &str, second: &str) -> Option<f64> {
    kern_in(&t.app.session, Direction::Rtl, first, second, 0)
}

/// How far the letter `second` begins left of `first` in `text`, set with the compiled font.
fn set(t: &mut TestApp, text: &str, first: &str, second: &str) -> f64 {
    let out = t.app.session.execute("textPreview.layout", &json!({"text": text})).unwrap();
    assert_eq!(out["shaped"], true, "{out}");
    let x = |name: &str| {
        let glyphs = out["lines"][0]["glyphs"].as_array().unwrap();
        glyphs.iter().find(|g| g["name"] == name).unwrap_or_else(|| panic!("no {name} in {out}"))["x"].as_f64().unwrap()
    };
    x(first) - x(second)
}

#[test]
fn a_hebrew_pair_comes_out_in_the_font_as_it_was_kerned() {
    let mut t = turned("resh-hb", "alef-hb");
    let before = set(&mut t, "\u{5e8}\u{5d0}", "resh-hb", "alef-hb");
    key(&mut t, "ArrowRight", json!({"shift": true}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern_left(&t, "resh-hb", "alef-hb"), kern_left(&t, "alef-hb", "resh-hb")), (Some(-9.0), None));
    assert_eq!(kern(&t, "alef-hb", "resh-hb", 0), None, "nothing goes to the other direction");
    assert!((set(&mut t, "\u{5e8}\u{5d0}", "resh-hb", "alef-hb") - (before - 9.0)).abs() < 0.01);
}

#[test]
fn arabic_pairs_kern_in_their_joined_forms() {
    let mut t = turned("reh-ar.fina", "alef-ar");
    let (reh, waw) = (set(&mut t, "برا", "reh-ar.fina", "alef-ar"), set(&mut t, "بوب", "waw-ar.fina", "beh-ar"));
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["waw-ar.fina", "beh-ar"]}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert!((set(&mut t, "برا", "reh-ar.fina", "alef-ar") - (reh - 1.0)).abs() < 0.01);
    assert!((set(&mut t, "بوب", "waw-ar.fina", "beh-ar") - (waw + 1.0)).abs() < 0.01);
    assert_eq!(kern_left(&t, "reh-ar", "alef-ar"), None, "the letter alone is a pair of its own");
}

#[test]
fn a_figure_beside_hebrew_is_left_alone() {
    let mut t = turned("alef-hb", "one");
    let before = steps(&t);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern_left(&t, "alef-hb", "one"), kern(&t, "alef-hb", "one", 0), steps(&t)), (None, None, before));
}

/// The font that shows, at the first weight.
fn view(t: &TestApp) -> View {
    let places = t.app.places.as_ref().unwrap();
    View { doc: Rc::clone(places.doc.as_ref().unwrap()), weight: 0, store: Rc::clone(&places.store) }
}

/// What somebody who marked nothing sees of a pair.
fn fresh(t: &TestApp, pair: &Pair) -> State {
    let view = view(t);
    let mut seen = Seen::default();
    seen.follow(&view.doc.font);
    seen.state(&view, pair)
}

/// The pairs one checked are the font's: they are there under another arrangement of the window, and a save writes them. The
/// pair Return goes to is not checked.
#[test]
fn the_checked_pairs_stay_with_the_font() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-kern-seen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Seen.glyphcraft");
    let (no, on): (Pair, Pair) = (("n".into(), "o".into()), ("o".into(), "n".into()));
    let mut t = started(font(), "n", "o");
    run(&mut t, "file.saveAs", json!({"path": path}));
    let before = steps(&t);
    key(&mut t, "Return", json!({}));
    run(&mut t, "places.arrange", json!({"window": {}}));
    assert!(kept(&t, NOTE).as_str().is_some_and(|note| !note.is_empty()), "another arrangement");
    run(&mut t, "file.save", json!({}));
    assert_eq!((steps(&t), t.app.session.active().unwrap().modified()), (before, false));

    let mut other = started(font(), "h", "o");
    run(&mut other, "file.open", json!({"path": path}));
    assert_eq!((fresh(&other, &no), fresh(&other, &on)), (State::Seen, State::New));
    run(&mut other, "kerning.setPair", json!({"left": "n", "right": "o", "value": -30}));
    assert_eq!(fresh(&other, &no), State::Changed);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The Text tool in `text`, with the caret where the arrow `on` brings it from the beginning of the line.
fn typing(mut session: Session, text: &str, on: &str) -> TestApp {
    session.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": text, "size": 200.0}]}})).unwrap();
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = session;
    t.frames(2);
    go(&mut t, json!({"place": "edit", "tool": "text"}));
    key(&mut t, "Home", json!({}));
    key(&mut t, on, json!({}));
    t
}

/// Long enough for a run of presses to end.
const RUN_OVER: usize = 60;

/// Alt with an arrow kerns the pair at the caret, as one step; the caret stays, and the value stands under the gap for a
/// while. Undo goes back through what was kerned and what was typed in the order it was done, also before the run is over.
#[test]
fn the_text_tool_kerns_the_pair_at_the_caret() {
    let mut t = typing(font(), "noh", "ArrowRight");
    let before = steps(&t);
    for _ in 0..10 {
        key(&mut t, "ArrowLeft", json!({"alt": true}));
    }
    key(&mut t, "ArrowLeft", json!({"alt": true, "shift": true}));
    let values = |t: &TestApp| t.frames.texts().iter().filter(|run| run.text == "\u{2212}20").count();
    let shown = values(&t);
    // The run is over after 0.7 s, and the value goes after 1.5.
    t.frames(100);
    assert_eq!((kern(&t, "n", "o", 0), steps(&t), values(&t) + 1), (Some(-20.0), before + 1, shown));
    t.ok("ui.text", json!({"text": "h"}));
    key(&mut t, "ArrowRight", json!({"alt": true}));
    let mut undo = || {
        t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
        t.frames(4);
        (kern(&t, "h", "o", 0), kern(&t, "n", "o", 0), lines(&t).remove(0))
    };
    assert_eq!(undo(), (None, Some(-20.0), "nhoh".to_string()), "the h stands where the caret was");
    assert_eq!(undo(), (None, Some(-20.0), "noh".to_string()));
    assert_eq!(undo(), (None, None, "noh".to_string()));
}

/// Without a pair at the caret, at the ends of a line and with letters selected, Alt with an arrow does nothing.
#[test]
fn a_caret_without_a_pair_kerns_nothing_and_stays() {
    for (name, mods, left) in [("Home", json!({}), "hnoh"), ("End", json!({}), "nohh"), ("End", json!({"shift": true}), "nh")] {
        let mut t = typing(font(), "noh", "ArrowRight");
        let before = steps(&t);
        key(&mut t, name, mods);
        for arrow in ["ArrowLeft", "ArrowRight"] {
            key(&mut t, arrow, json!({"alt": true}));
        }
        t.ok("ui.text", json!({"text": "h"}));
        t.frames(RUN_OVER);
        assert_eq!((steps(&t), lines(&t)), (before, vec![left.to_string()]), "{name}");
    }
}

/// In a line from right to left the letter after the caret goes where the arrow points, too.
#[test]
fn the_caret_kerns_a_line_from_right_to_left() {
    let mut t = typing(font_of(&[0x5E8, 0x5D0], &[]), "רא", "ArrowLeft");
    key(&mut t, "ArrowLeft", json!({"alt": true}));
    t.frames(RUN_OVER);
    assert_eq!(kern_in(&t.app.session, Direction::Rtl, "uni05E8", "uni05D0", 0), Some(1.0), "to the left, so wider");
}

/// The keys of the engine's kerning commands do at the caret what their commands say: the left pair is the one at the caret,
/// the right one that of the letter after it. A key of one's own counts before the built-in ones.
#[cfg(not(target_os = "macos"))]
#[test]
fn the_keys_of_the_kerning_commands_work_at_the_caret() {
    let mut t = typing(font(), "noh", "ArrowRight");
    let mods = || json!({"cmd": true, "alt": true});
    key(&mut t, "ArrowLeft", mods());
    key(&mut t, "Home", mods());
    t.frames(RUN_OVER);
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "o", "h", 0)), (Some(1.0), Some(-1.0)));
    let own = json!({"command": "kerning.decreaseLeftBy10", "shortcut": "Cmd+Alt+Left", "replace": true});
    t.ok("engine.execute", json!({"command": "settings.setShortcut", "params": own}));
    t.frames(2);
    key(&mut t, "ArrowLeft", mods());
    t.frames(RUN_OVER);
    assert_eq!(kern(&t, "n", "o", 0), Some(-9.0));
}

/// The four kerning chords as a keyboard off the Mac sends them, with Ctrl and Cmd both held: the Text tool keeps them from
/// whatever else has those keys.
#[cfg(not(target_os = "macos"))]
#[test]
fn the_text_tool_claims_the_chords_of_the_kerning_commands() {
    let mut t = typing(font(), "noh", "ArrowRight");
    let pairs = |t: &TestApp| (kern(t, "n", "o", 0).unwrap_or(0.0), kern(t, "o", "h", 0).unwrap_or(0.0));
    for (name, shift, after) in
        [("ArrowLeft", false, (1.0, 0.0)), ("ArrowRight", true, (-9.0, 0.0)), ("End", false, (-9.0, 1.0)), ("Home", true, (-9.0, -9.0))]
    {
        key(&mut t, name, json!({"cmd": true, "ctrl": true, "alt": true, "shift": shift}));
        t.frames(RUN_OVER);
        assert_eq!(pairs(&t), after, "{name}");
    }
}

#[test]
fn the_walk_through_a_line_of_members_steps_over_the_pairs_turned_round() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    press(&mut t, "Add Line with Group Members");
    // The line reads h o n o. To its last gap, then one back, over the pair turned round.
    for _ in 0..40 {
        key(&mut t, "ArrowDown", json!({}));
    }
    assert_eq!(held(&mut t), "no");
    key(&mut t, "ArrowUp", json!({}));
    assert_eq!(held(&mut t), "ho");
}
