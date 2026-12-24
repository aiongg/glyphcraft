//! The Kern tool, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::rc::Rc;

use egui::{CursorIcon, PointerButton, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_model::Param;
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_spacing::LINK_WITH_FIRST_MASTER;
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex};
use serde_json::{Value, json};

mod list;
mod sheet;

use super::members::merge;
use super::seen::{NOTE, Seen, State};
use super::values::Pair;
use super::{Kern, Target};
use crate::places::edit::texts::RECORD;
use crate::places::shared::doc::Doc;
use crate::places::shared::line::Side;
use crate::places::shared::store::View;
use crate::places::testing::{
    clashes, drag, element, enter, font, font_of, found, go, hover, kept, key, masters, press, rect, said, steps, two_axes,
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
    press(&mut t, "Order");
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let mut rows = all["elements"].as_array().unwrap().iter().filter(|e| e["role"].as_str().is_some_and(|r| r.starts_with("menuItem")));
    let row = rows.next_back().unwrap_or_else(|| panic!("no menu in {all}"))["id"].clone();
    t.ok("ui.click", json!({"element": row}));
    t.frames(4);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Tab", json!({}));
    assert!(kern(&t, "n", "o", 0).is_some_and(|value| value < 0.0));
}

#[test]
fn arrows_kern_the_gap_in_the_weight_of_its_line_as_one_step() {
    let mut t = started(font(), "n", "o");
    let before = steps(&t);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({"shift": true}));
    key(&mut t, "ArrowRight", json!({"alt": true}));
    key(&mut t, "Tab", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n", "o", 1)), (Some(-24.0), None));
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(kern(&t, "n", "o", 0), None);
}

#[test]
fn a_typed_value_and_the_buttons_of_the_options_row_kern_and_0_takes_it_away() {
    let mut t = started(font(), "n", "o");
    enter(&mut t, "Kerning value", "-40");
    assert_eq!(kern(&t, "n", "o", 0), Some(-40.0));
    press(&mut t, "Wider");
    press(&mut t, "Wider");
    press(&mut t, "Closer");
    assert_eq!(kern(&t, "n", "o", 0), Some(-35.0));
    key(&mut t, "0", json!({}));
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
    key(&mut t, "0", json!({}));
    assert!(found(&mut t, "Weights that change").is_none());
    go(&mut t, json!({"place": "edit", "axes": {"wdth": 88}, "weight": 0}));
    t.frames(4);
    assert!(found(&mut t, "Weights that change: Regular, Narrow Regular").is_some());
    for (how, value) in [("arrow", Some(-20.0)), ("typed", Some(-50.0)), ("button", Some(-55.0)), ("none", None)] {
        let before = steps(&t);
        match how {
            "arrow" => key(&mut t, "ArrowLeft", json!({"shift": true})),
            "typed" => enter(&mut t, "Kerning value", "-50"),
            "button" => press(&mut t, "Closer"),
            _ => key(&mut t, "0", json!({})),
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
    let value = rect(&mut t, "0 at the gap");
    let from = pos2(value.center().x, value.top() - 40.0);
    drag(&mut t, PointerButton::Primary, from, pos2(from.x + 30.0, from.y));
    assert!(kern(&t, "n", "o", 0).is_some_and(|v| v > 0.0), "{:?}", kern(&t, "n", "o", 0));
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(kern(&t, "n", "o", 0), None);
}

#[test]
fn a_group_shares_the_value_until_one_letter_kerns_alone_and_comes_back() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    key(&mut t, "ArrowLeft", json!({}));
    press(&mut t, "Kern n alone");
    key(&mut t, "ArrowLeft", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-10.0), Some(-5.0)));
    press(&mut t, "Kern n with group");
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-5.0), Some(-5.0)));
}

/// The number is that of the letters the value goes to: one with a value of its own is not among them.
#[test]
fn the_sign_counts_the_letters_that_move_together() {
    let mut t = started(font(), "n", "o");
    assert!(found(&mut t, "Kern n ").is_none(), "no group, no sign");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n"], "group": "n"}));
    assert!(found(&mut t, "Kern n ").is_none(), "nothing else is in the group");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h", "H"], "group": "n"}));
    assert!(found(&mut t, "Kern n alone, 3").is_some());
    assert!(found(&mut t, "Kern o ").is_none());
    press(&mut t, "Kern n alone");
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Tab", json!({}));
    go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["h", "o"]}));
    assert!(found(&mut t, "Kern h alone, 2").is_some(), "n has a value of its own");
    go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
    assert!(found(&mut t, "Kern n with group, 1").is_some());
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
        assert!(found(&mut t, "Kern n with group").is_some(), "{value}");
        assert_eq!((kern(&t, "n", "o", 0), steps(&t)), (Some(f64::from(value)), before + 1), "{value}");
        t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
        t.frames(4);
        assert!(found(&mut t, "Kern n alone").is_some(), "{value}");
        assert_eq!((shows(&mut t), steps(&t)), (was, before), "{value}");
    }
}

/// The first letter of a pair read from right to left stands at the right, with its sign and its group under it.
#[test]
fn both_groups_stand_under_their_letters_from_right_to_left_too() {
    let mut s = font_of(&[0x5E8, 0x5D0, 0x5D3, 0x5D1], &[]);
    s.execute("kerning.setLeftGroup", &json!({"glyphs": ["uni05E8", "uni05D3"], "group": "resh"})).unwrap();
    s.execute("kerning.setRightGroup", &json!({"glyphs": ["uni05D0", "uni05D1"], "group": "alef"})).unwrap();
    let mut t = started(s, "uni05E8", "uni05D0");
    let (resh, alef) = (rect(&mut t, "Kern \u{5E8} alone, 2"), rect(&mut t, "Kern \u{5D0} alone, 2"));
    assert!(alef.right() < resh.left(), "{alef:?} {resh:?}");
    let (resh, alef) = (rect(&mut t, "\u{5E8}: change group"), rect(&mut t, "\u{5D0}: change group"));
    assert!(alef.right() < resh.left(), "{alef:?} {resh:?}");
    let mut t = started(font(), "n", "o");
    assert!(rect(&mut t, "n: change group").right() < rect(&mut t, "o: change group").left());
}

/// Over the whole of a line the pointer shows that a press takes a gap, and the press takes the nearest one.
#[test]
fn the_pointer_takes_the_gap_between_the_middles_of_two_letters() {
    let mut t = started(font(), "n", "o");
    let held = rect(&mut t, "0 at the gap").center();
    let over = |x: f32| pos2(x, held.y - 40.0);
    for off in [-20.0, -10.0, 0.0, 10.0, 20.0] {
        assert_eq!(hover(&mut t, over(held.x + off)), CursorIcon::ResizeHorizontal, "{off}");
    }
    // Far enough to be nearer to the next gap, on the side where there is one.
    let mut taken = Vec::new();
    for off in [80.0, -80.0] {
        go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
        let from = rect(&mut t, "0 at the gap").center().x;
        let at = over(from + off);
        if hover(&mut t, at) == CursorIcon::ResizeHorizontal {
            drag(&mut t, PointerButton::Primary, at, at);
            let now = rect(&mut t, "0 at the gap").center().x;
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
    let gap = rect(&mut t, "0 at the gap").center();
    let at = pos2(gap.x, gap.y - 40.0);
    assert_eq!(hover(&mut t, at), CursorIcon::ResizeHorizontal);
    let before = steps(&t);
    key(&mut t, "3", json!({}));
    let gap = rect(&mut t, "0 at the gap").center();
    assert_eq!(hover(&mut t, pos2(gap.x, gap.y - 40.0)), CursorIcon::Default);
    assert!(found(&mut t, "Kerning of ").is_some() && found(&mut t, "Closer").is_none());
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "0", json!({}));
    assert_eq!(steps(&t), before);
}

#[test]
fn a_letter_added_from_the_pane_takes_the_groups_kerning() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -30}));
    press(&mut t, "n: change group");
    enter(&mut t, "Add glyphs", "h");
    assert_eq!(kern(&t, "h", "o", 0), None, "nothing before the button");
    press(&mut t, "Add h");
    assert_eq!(kern(&t, "h", "o", 0), Some(-30.0));
    assert!(!element(&mut t, "Kerning value").is_empty());
}

#[test]
fn a_letter_pressed_in_its_group_is_taken_out() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -30}));
    press(&mut t, "n: change group");
    press(&mut t, "Take out h");
    assert!(found(&mut t, "Keep h").is_some());
    assert_eq!(kern(&t, "h", "o", 0), Some(-30.0), "nothing before the button");
    press(&mut t, "Take out h");
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-30.0), Some(-30.0)), "it takes the kerning it has with it");
    let font = t.app.session.font().unwrap();
    let group = |name: &str| GroupSide::Right.of(&font.glyph(name).unwrap().kern_groups).map(str::to_string);
    assert_eq!((group("n").as_deref(), group("h")), (Some("n"), None));
}

fn group_of(t: &TestApp, name: &str) -> Option<String> {
    GroupSide::Right.of(&t.app.session.font().unwrap().glyph(name).unwrap().kern_groups).map(str::to_string)
}

/// A right click on a letter of a group takes it out: in Properties once the button says so, in All groups at once.
#[test]
fn a_right_click_takes_a_letter_out_of_its_group() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h", "H"], "group": "n"}));
    let right = |t: &mut TestApp, name: &str| {
        // The letter stands in the list of letters too; Properties is at the right.
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let named = all["elements"].as_array().unwrap().iter().filter(|e| e["visible"] == true && e["label"] == name);
        let last = named.max_by(|a, b| a["rect"][0].as_f64().unwrap().total_cmp(&b["rect"][0].as_f64().unwrap())).unwrap();
        t.ok("ui.click", json!({"element": last["id"], "button": "right"}));
        t.frames(4);
    };
    right(&mut t, "h");
    assert_eq!(group_of(&t, "h").as_deref(), Some("n"), "it shows first what that changes");
    press(&mut t, "Take out h");
    assert_eq!((group_of(&t, "h"), group_of(&t, "n").as_deref()), (None, Some("n")));
    key(&mut t, "G", json!({}));
    let before = steps(&t);
    right(&mut t, "H");
    assert_eq!((group_of(&t, "H"), group_of(&t, "n").as_deref(), steps(&t)), (None, Some("n"), before + 1));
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

/// The plus of a group makes its field ready to type.
#[test]
fn letters_are_typed_at_once_after_the_plus() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n"], "group": "n"}));
    press(&mut t, "n: change group");
    t.ok("ui.text", json!({"text": "h"}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
    press(&mut t, "Add h");
    assert_eq!(group_of(&t, "h").as_deref(), Some("n"));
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

/// Whether a control whose name starts with `name` shows without scrolling.
fn shows(t: &mut TestApp, name: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().any(|e| e["visible"] == true && e["label"].as_str().is_some_and(|n| n.starts_with(name)))
}

/// On a window of 1440 by 900 points a group of any size leaves the way to change it in sight.
#[test]
fn a_large_group_is_folded_until_one_asks_for_all_of_it() {
    let codes: Vec<u32> = (0x61..=0x7A).collect();
    let mut s = font_of(&codes, &[]);
    let names: Vec<String> = codes.iter().take(25).map(|c| format!("uni{c:04X}")).collect();
    s.execute("kerning.setRightGroup", &json!({"glyphs": names, "group": "a"})).unwrap();
    let mut t = started(s, "uni0061", "uni007A");
    t.frames.screen(vec2(1440.0, 900.0));
    t.frames(3);
    for name in ["Kern a alone, 25", "a: change group", "z: change group", "All groups"] {
        assert!(shows(&mut t, name), "{name}");
    }
    press(&mut t, "All 25");
    assert!(found(&mut t, "Fewer").is_some() && found(&mut t, "All 25").is_none());
}

#[test]
fn a_pair_read_from_right_to_left_is_kerned_as_it_is_read() {
    let mut t = started(font_of(&[0x5E8, 0x5D0], &[]), "uni05E8", "uni05D0");
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Tab", json!({}));
    assert_eq!(kern_in(&t.app.session, Direction::Rtl, "uni05E8", "uni05D0", 0), Some(5.0), "the second letter goes left, so wider");
}

#[test]
fn two_groups_that_join_keep_what_only_one_of_them_had() {
    let mut s = font();
    s.execute("kerning.setRightGroup", &json!({"glyphs": ["n"], "group": "n"})).unwrap();
    s.execute("kerning.setRightGroup", &json!({"glyphs": ["h"], "group": "h"})).unwrap();
    for (left, right, value) in [("@n", "o", -30), ("@h", "o", -10), ("@h", "H", -20)] {
        s.execute("kerning.setPair", &json!({"left": left, "right": right, "value": value})).unwrap();
    }
    let steps = merge(s.font().unwrap(), GroupSide::Right, "h", "n", &masters(&s));
    s.execute("command.batch", &json!({"label": "Join", "steps": steps})).unwrap();
    for letter in ["n", "h"] {
        assert_eq!(kern_in(&s, Direction::Ltr, letter, "o", 0), Some(-30.0), "{letter}: the group joined counts");
        assert_eq!(kern_in(&s, Direction::Ltr, letter, "H", 0), Some(-20.0), "{letter}");
    }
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
    key(&mut t, "Tab", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n.alt", "o", 0)), (Some(-5.0), None));
}

/// Alt with Down goes through the group and comes back to its first letter, Alt with Up goes the other way.
#[test]
fn alt_and_the_arrows_go_through_the_letters_of_a_group() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h", "H"], "group": "n"}));
    let held = |t: &mut TestApp| ["n", "h", "H"].into_iter().find(|name| found(t, &format!("Kern {name} alone, 3")).is_some()).unwrap();
    let mut seen = Vec::new();
    for _ in 0..3 {
        key(&mut t, "ArrowDown", json!({"alt": true}));
        t.frames(4);
        seen.push(held(&mut t));
    }
    assert_eq!(seen[2], "n", "{seen:?}");
    assert!(seen.contains(&"h") && seen.contains(&"H"), "{seen:?}");
    key(&mut t, "ArrowUp", json!({"alt": true}));
    t.frames(4);
    assert_eq!(held(&mut t), seen[1]);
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
    press(&mut t, "Groups from shapes");
    t.frames(4);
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
    key(&mut t, "Tab", json!({}));
    assert_eq!((kern_left(&t, "resh-hb", "alef-hb"), kern_left(&t, "alef-hb", "resh-hb")), (Some(-15.0), None));
    assert_eq!(kern(&t, "alef-hb", "resh-hb", 0), None, "nothing goes to the other direction");
    assert!((set(&mut t, "\u{5e8}\u{5d0}", "resh-hb", "alef-hb") - (before - 15.0)).abs() < 0.01);
}

#[test]
fn arabic_pairs_kern_in_their_joined_forms() {
    let mut t = turned("reh-ar.fina", "alef-ar");
    let (reh, waw) = (set(&mut t, "برا", "reh-ar.fina", "alef-ar"), set(&mut t, "بوب", "waw-ar.fina", "beh-ar"));
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "Tab", json!({}));
    go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["waw-ar.fina", "beh-ar"]}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Tab", json!({}));
    assert!((set(&mut t, "برا", "reh-ar.fina", "alef-ar") - (reh - 5.0)).abs() < 0.01);
    assert!((set(&mut t, "بوب", "waw-ar.fina", "beh-ar") - (waw + 5.0)).abs() < 0.01);
    assert_eq!(kern_left(&t, "reh-ar", "alef-ar"), None, "the letter alone is a pair of its own");
}

#[test]
fn a_figure_beside_hebrew_is_left_alone() {
    let mut t = turned("alef-hb", "one");
    let before = steps(&t);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Tab", json!({}));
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

/// The pairs one looked at are the font's: they are there under another arrangement of the window, and a save writes them.
#[test]
fn the_pairs_looked_at_stay_with_the_font() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-kern-seen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Seen.glyphcraft");
    let (no, on): (Pair, Pair) = (("n".into(), "o".into()), ("o".into(), "n".into()));
    let mut t = started(font(), "n", "o");
    run(&mut t, "file.saveAs", json!({"path": path}));
    let before = steps(&t);
    key(&mut t, "Tab", json!({"shift": true}));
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
