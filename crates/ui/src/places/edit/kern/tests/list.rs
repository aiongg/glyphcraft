//! The tab Pairs of the panel Kerning, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::cell::RefCell;

use glyphcraft_spacing::kerning::Direction;
use serde_json::{Value, json};

use super::{RECORD, boxes, group_of, held, kern, kern_in, run, started};
use crate::places::edit::frame::panels::PAIRS;
use crate::places::testing::{
    choose, choose_in_bar, chord, element, enter, every_row_works, font, found, go, hover, key, masters, press, rect, said, steps, two_axes,
};
use crate::places::tokens::{part, size};
use crate::testing::TestApp;

thread_local! {
    static HELD: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Shows the pairs of the choice `which`.
pub(super) fn list(t: &mut TestApp, which: &str) {
    choose(t, "Which pairs", which);
}

/// Presses the row whose name starts with `row`, with the keys `held`.
fn row(t: &mut TestApp, row: &str, held: Value) {
    let mut params = held;
    params["element"] = json!(element(t, row));
    t.ok("ui.click", params);
    t.frames(4);
}

/// Opens the menu behind the three dots at the tab Kerning.
fn dots(t: &mut TestApp) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let at = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap();
    // The panels at the left stand before 400 points; the one at the top is that of the pairs.
    let buttons = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Panel Menu" && e["rect"].is_array() && at(e, 0) < 400.0);
    let id = buttons.min_by(|a, b| at(a, 1).total_cmp(&at(b, 1))).unwrap_or_else(|| panic!("no menu in {all}"))["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Types the value in the field of the row whose name starts with `name`.
fn value_of(t: &mut TestApp, name: &str, text: &str) {
    let middle = rect(t, name).center().y;
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let fields = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Kerning" && e["rect"].is_array());
    let far = |e: &Value| ((e["rect"][1].as_f64().unwrap() + e["rect"][3].as_f64().unwrap()) as f32 / 2.0 - middle).abs();
    // The form in Properties has a field of the same name.
    let id = fields.filter(|e| e["rect"][0].as_f64().unwrap() < 400.0).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
}

/// n, h and H beside o, each kerned by another value at Light.
fn kerned() -> TestApp {
    let mut t = started(font(), "n", "o");
    for (left, value) in [("n", -10), ("h", -20), ("H", -30)] {
        run(&mut t, "kerning.setPair", json!({"left": left, "right": "o", "value": value}));
    }
    list(&mut t, "All pairs");
    t
}

fn values(t: &TestApp, master: usize) -> [Option<f64>; 3] {
    ["n", "h", "H"].map(|left| kern(t, left, "o", master))
}

#[test]
fn the_arrows_and_a_typed_value_go_to_every_chosen_pair() {
    let mut t = kerned();
    row(&mut t, "no ", json!({}));
    row(&mut t, "ho ", json!({"cmd": true}));
    let before = steps(&t);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({}));
    row(&mut t, "Ho ", json!({"cmd": true}));
    assert_eq!(values(&t, 0), [Some(-12.0), Some(-22.0), Some(-30.0)], "each as far from where it was");
    assert_eq!(steps(&t), before + 1);
    value_of(&mut t, "Ho ", "-45");
    assert_eq!(values(&t, 0), [Some(-45.0); 3]);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(values(&t, 0), [Some(-12.0), Some(-22.0), Some(-30.0)]);
    assert_eq!(values(&t, 1), [None; 3], "only at the held weight");
}

#[test]
fn delete_with_alt_takes_the_chosen_pairs_out_of_every_weight() {
    let mut t = kerned();
    let bold = masters(&t.app.session)[1].clone();
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -5, "master": bold}));
    row(&mut t, "no ", json!({}));
    key(&mut t, "Delete", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n", "o", 1)), (None, Some(-5.0)));
    row(&mut t, "no ", json!({}));
    row(&mut t, "ho ", json!({"cmd": true}));
    key(&mut t, "Delete", json!({"alt": true}));
    assert_eq!((values(&t, 0), values(&t, 1)), ([None, None, Some(-30.0)], [None; 3]));
}

/// The list of exceptions has the letters that left their group; without its exception a letter follows the group again.
#[test]
fn a_deleted_exception_gives_the_letter_back_to_its_group() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -30}));
    run(&mut t, "kerning.setPair", json!({"left": "h", "right": "o", "value": -10}));
    list(&mut t, "Exceptions");
    assert!(found(&mut t, "no ").is_none(), "the pair of the group is none");
    row(&mut t, "ho ", json!({}));
    key(&mut t, "Backspace", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-30.0), Some(-30.0)));
}

#[test]
fn pairs_copied_at_one_weight_are_pasted_at_another() {
    let mut t = kerned();
    row(&mut t, "no ", json!({}));
    row(&mut t, "ho ", json!({"cmd": true}));
    chord(&mut t, "C");
    assert!(said(&mut t).as_str().is_some_and(|s| s.ends_with(": 2")), "{}", said(&mut t));
    // The window's clipboard is not the test's: the same text comes from the engine.
    let pairs = json!([{"left": "n", "right": "o"}, {"left": "h", "right": "o"}]);
    let copied = t.app.session.execute("kerning.copyPairs", &json!({"pairs": pairs})).unwrap();
    HELD.with(|held| *held.borrow_mut() = copied["text"].as_str().map(str::to_string));
    t.app.clipboard_reader = Some(|| Ok(HELD.with(|held| held.borrow().clone())));
    chord(&mut t, "2");
    chord(&mut t, "V");
    t.frames(3);
    assert_eq!(values(&t, 1), [Some(-10.0), Some(-20.0), None]);
}

/// A text on the clipboard has one direction, so a cut takes away the pairs of that direction only.
#[test]
fn a_cut_of_both_directions_keeps_the_pairs_it_did_not_copy() {
    let mut s = boxes(&[("n", 'n'), ("o", 'o'), ("resh-hb", 'ר'), ("alef-hb", 'א')]);
    s.execute("font.features.update", &json!({})).unwrap();
    let mut t = started(s, "n", "o");
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -10}));
    run(&mut t, "kerning.setPair", json!({"left": "resh-hb", "right": "alef-hb", "value": -20, "direction": "rtl"}));
    list(&mut t, "All pairs");
    row(&mut t, "no ", json!({}));
    chord(&mut t, "A");
    chord(&mut t, "X");
    let hebrew = kern_in(&t.app.session, Direction::Rtl, "resh-hb", "alef-hb", 0);
    assert_eq!((kern(&t, "n", "o", 0), hebrew), (None, Some(-20.0)));
}

/// A text on the clipboard has the values of one master, so a cut takes them from that one only.
#[test]
fn a_cut_between_the_masters_deletes_nothing_and_asks_for_one() {
    let mut t = kerned();
    let bold = masters(&t.app.session)[1].clone();
    for (left, value) in [("n", -5), ("h", -6)] {
        run(&mut t, "kerning.setPair", json!({"left": left, "right": "o", "value": value, "master": bold}));
    }
    let all = ([Some(-10.0), Some(-20.0), Some(-30.0)], [Some(-5.0), Some(-6.0), None]);
    // Light, Medium, which has no drawing, and Bold.
    go(&mut t, json!({"place": "edit", "weight": 1}));
    row(&mut t, "no ", json!({}));
    let before = steps(&t);
    chord(&mut t, "X");
    assert_eq!((values(&t, 0), values(&t, 1), steps(&t)), (all.0, all.1, before));
    assert!(said(&mut t).as_str().is_some_and(|s| s.contains("choose a master")), "{}", said(&mut t));
    go(&mut t, json!({"place": "edit", "weight": 2}));
    row(&mut t, "ho ", json!({}));
    chord(&mut t, "X");
    assert_eq!((values(&t, 0), values(&t, 1)), (all.0, [Some(-5.0), None, None]), "in Bold");
}

/// A change of the font takes the pick away. The rows stay chosen, and the list keeps the keyboard.
#[test]
fn a_cut_takes_only_pairs_that_were_picked_in_the_list() {
    let mut t = kerned();
    row(&mut t, "no ", json!({}));
    run(&mut t, "kerning.setPair", json!({"left": "H", "right": "o", "value": -31}));
    chord(&mut t, "C");
    assert!(said(&mut t).as_str().is_some_and(|s| s.ends_with(": 1")), "{}", said(&mut t));
    chord(&mut t, "X");
    assert_eq!(values(&t, 0), [Some(-10.0), Some(-20.0), Some(-31.0)]);
    assert!(said(&mut t).as_str().is_some_and(|s| s.starts_with("Nothing was cut")), "{}", said(&mut t));
    row(&mut t, "ho ", json!({}));
    chord(&mut t, "X");
    assert_eq!(values(&t, 0), [Some(-10.0), None, Some(-31.0)]);
}

/// The pointer goes to the menu bar for it, which is no press somewhere else.
#[test]
fn cut_picked_in_the_menu_bar_takes_the_chosen_pairs() {
    let mut t = kerned();
    row(&mut t, "ho ", json!({}));
    choose_in_bar(&mut t, "Edit", "Cut");
    assert_eq!(values(&t, 0), [Some(-10.0), None, Some(-30.0)], "{}", said(&mut t));
}

#[test]
fn pairs_of_a_letter_the_font_lacks_stand_in_a_list_of_their_own() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.pastePairs", json!({"pairs": [{"left": "gone", "right": "o", "value": -20}, {"left": "n", "right": "o", "value": -5}]}));
    list(&mut t, "Unused");
    row(&mut t, "gone o", json!({}));
    key(&mut t, "Delete", json!({}));
    let left = t.app.session.execute("kerning.listPairs", &json!({})).unwrap();
    assert_eq!((left["total"].clone(), kern(&t, "n", "o", 0)), (json!(1), Some(-5.0)));
    assert!(found(&mut t, "gone o").is_none());
}

/// Picks a row of the menu behind the three dots at the tab of the panel.
fn more(t: &mut TestApp, entry: &str) {
    dots(t);
    press(t, entry);
}

/// A pair goes only when no letter gets another value, also when the pairs that cover it go in the same step.
#[test]
fn a_clean_up_deletes_what_the_groups_give_anyway_and_changes_no_value() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h", "H"], "group": "n"}));
    run(&mut t, "kerning.setLeftGroup", json!({"glyphs": ["o"], "group": "o"}));
    let pairs = [("@n", "@o", -30), ("n", "@o", -30), ("n", "o", -30), ("h", "@o", -10), ("h", "o", -10), ("H", "o", -5), ("gone", "o", -1)];
    let pairs: Vec<Value> = pairs.iter().map(|(left, right, value)| json!({"left": left, "right": right, "value": value})).collect();
    run(&mut t, "kerning.pastePairs", json!({"pairs": pairs}));
    let before = (values(&t, 0), steps(&t));
    more(&mut t, "Clean Up Kerning…");
    assert!(found(&mut t, "Unused: 1").is_some() && found(&mut t, "Same as group: 3").is_some());
    press(&mut t, "Clean Up 4");
    assert_eq!((values(&t, 0), steps(&t)), (before.0, before.1 + 1));
    let left = t.app.session.execute("kerning.listPairs", &json!({"sort": "value"})).unwrap();
    let left: Vec<&str> = left["pairs"].as_array().unwrap().iter().map(|p| p["left"].as_str().unwrap()).collect();
    assert_eq!(left, ["@n", "h", "H"]);
}

#[test]
fn a_clean_up_keeps_a_value_given_just_before_it() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.pastePairs", json!({"pairs": [{"left": "@n", "right": "o", "value": -30}, {"left": "h", "right": "o", "value": -30}]}));
    list(&mut t, "All pairs");
    row(&mut t, "ho ", json!({}));
    more(&mut t, "Clean Up Kerning…");
    key(&mut t, "ArrowLeft", json!({}));
    press(&mut t, "Clean Up 1");
    assert_eq!(kern(&t, "h", "o", 0), Some(-31.0));
}

#[test]
fn kerning_is_taken_from_another_weight_for_all_or_the_chosen_pairs() {
    let mut t = kerned();
    chord(&mut t, "2");
    row(&mut t, "no ", json!({}));
    row(&mut t, "ho ", json!({"cmd": true}));
    more(&mut t, "Copy from Master…");
    press(&mut t, "Copy into Bold");
    assert_eq!(values(&t, 1), [Some(-10.0), Some(-20.0), None]);
    more(&mut t, "Copy from Master…");
    press(&mut t, "Only selected");
    press(&mut t, "Copy into Bold");
    assert_eq!(values(&t, 1), [Some(-10.0), Some(-20.0), Some(-30.0)]);
}

/// The pair of a glyph goes to its group, whose other glyphs get its value. There is nothing to do the second time.
#[test]
fn kerning_is_compressed_into_groups_as_one_step() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -30}));
    let before = steps(&t);
    more(&mut t, "Compress Kerning");
    assert_eq!((values(&t, 0), steps(&t)), ([Some(-30.0), Some(-30.0), None], before + 1));
    more(&mut t, "Compress Kerning");
    assert_eq!(steps(&t), before + 1, "{}", said(&mut t));
}

/// The right click on a pair renames the group it has its kerning from.
#[test]
fn a_group_is_renamed_from_a_pair() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -30}));
    list(&mut t, "All pairs");
    row(&mut t, "no ", json!({"button": "right"}));
    press(&mut t, "Rename Left Group…");
    let field = element(&mut t, "New name for the group");
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "m"}));
    t.frames(3);
    press(&mut t, "All Pairs");
    assert!(group_of(&t, "h").is_some_and(|group| group.contains('m')));
    assert_eq!(kern(&t, "h", "o", 0), Some(-30.0));
}

#[test]
fn every_row_of_the_menu_does_something() {
    let chosen = || {
        let mut t = kerned();
        row(&mut t, "no ", json!({}));
        row(&mut t, "ho ", json!({"cmd": true}));
        t
    };
    every_row_works(chosen, dots);
}

/// The dialogs are opened for the chosen pairs, as the font keeps them.
#[test]
fn a_dialog_of_the_menu_is_opened_for_the_chosen_pairs() {
    let mut t = kerned();
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["H"], "group": "H"}));
    run(&mut t, "kerning.setPair", json!({"left": "@H", "right": "o", "value": -40}));
    row(&mut t, "no ", json!({}));
    row(&mut t, "Ho ", json!({"cmd": true}));
    more(&mut t, "Remove Small Values…");
    assert!(found(&mut t, "Only Chosen Pairs").is_some());
    enter(&mut t, "Smaller Than", "100");
    press(&mut t, "Preview");
    press(&mut t, "Apply");
    assert_eq!(kern(&t, "h", "o", 0), Some(-20.0), "not chosen");
    assert_eq!(kern(&t, "n", "o", 0), None);
}

/// Going through the pairs and changing one checks none of them. Return checks the chosen pair and goes to the next one.
#[test]
fn return_checks_a_pair_and_the_arrows_only_move() {
    let mut t = kerned();
    press(&mut t, "Sort Pairs");
    press(&mut t, "By Value");
    row(&mut t, "Ho ", json!({}));
    for name in ["ArrowDown", "ArrowLeft", "ArrowDown", "ArrowUp", "ArrowUp"] {
        key(&mut t, name, json!({}));
    }
    t.frames(4);
    assert!(found(&mut t, "Checked pairs: 0 / 3").is_some());
    key(&mut t, "Return", json!({}));
    t.frames(4);
    assert!(found(&mut t, "Checked pairs: 1 / 3").is_some());
    assert_eq!(held(&mut t), "ho", "the pair after Ho in the list");
}

/// Whatever tool was on, a press on a pair holds it with Kerning on: Properties says for both of its glyphs whether it has
/// the value of the group or is an exception.
#[test]
fn a_pressed_pair_says_in_properties_whether_it_is_an_exception() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -30}));
    run(&mut t, "kerning.setPair", json!({"left": "h", "right": "o", "value": -10}));
    list(&mut t, "All pairs");
    for tool in ["select", "text", "space"] {
        for (pair, on) in [("no", "Group"), ("ho", "Exception")] {
            go(&mut t, json!({"place": "edit", "tool": tool}));
            run(&mut t, "window.togglePanel", json!({"panel": PAIRS.id(), "show": true}));
            row(&mut t, &format!("{pair} "), json!({}));
            assert_eq!(t.app.places.as_ref().unwrap().first.made["edit"].held_tool(), "kern", "{tool}, {pair}");
            assert_eq!(held(&mut t), pair, "{tool}");
            let all = t.ok("ui.elements", json!({"limit": 2000}));
            let sides = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Group" || e["label"] == "Exception");
            let chosen: Vec<&str> = sides.filter(|e| e["toggled"] == true).filter_map(|e| e["label"].as_str()).collect();
            assert_eq!(chosen, [on], "{tool}, {pair}: o has no group");
        }
    }
}

/// h is in the group of n and has its own value with o. Its row has the sign, which says at the pointer what it is.
#[test]
fn the_row_of_an_exception_has_a_sign_and_no_other_row() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    for (left, value) in [("@n", -30), ("h", -10), ("H", -20)] {
        run(&mut t, "kerning.setPair", json!({"left": left, "right": "o", "value": value}));
    }
    list(&mut t, "All pairs");
    for (pair, sign) in [("no ", false), ("ho ", true), ("Ho ", false)] {
        let row = rect(&mut t, pair);
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let all = all["elements"].as_array().unwrap();
        let named = all.iter().filter_map(|e| e["label"].as_str()).find(|label| label.starts_with(pair)).unwrap();
        assert_eq!(named.ends_with("Exception"), sign, "{named}");
        let at = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap_or(f64::NAN) as f32;
        let field = all.iter().find(|e| e["label"] == "Kerning" && row.contains(egui::pos2(at(e, 0), (at(e, 1) + at(e, 3)) / 2.0))).unwrap();
        let place = egui::pos2(at(field, 0) - part::M - size::icon() / 2.0, row.center().y);
        // Properties of the held pair has the word too.
        let says = |t: &TestApp| t.frames.texts().iter().filter(|run| run.text == "Exception").count();
        let before = says(&t);
        hover(&mut t, place);
        t.frames.advance(2.0);
        t.frames(3);
        assert_eq!(says(&t) - before, usize::from(sign), "{pair}");
        hover(&mut t, egui::Pos2::ZERO);
        t.frames(3);
    }
}

/// o is an exception beside the group of n and h. That group shows as n while it has the name of n, and under another name as h,
/// which stands first in the font.
#[test]
fn a_group_in_a_pair_shows_as_the_glyph_of_its_name_else_as_its_first() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setLeftGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["o", "H"], "group": "o"}));
    for (left, value) in [("@o", -30), ("o", -10)] {
        run(&mut t, "kerning.setPair", json!({"left": left, "right": "@n", "value": value}));
    }
    for (shown, other) in [("on ", "oh "), ("oh ", "on ")] {
        for which in ["All pairs", "Exceptions"] {
            list(&mut t, which);
            assert_eq!((found(&mut t, shown).is_some(), found(&mut t, other).is_some()), (true, false), "{which}: {shown}");
        }
        if shown == "on " {
            run(&mut t, "kerning.renameGroup", json!({"side": "right", "from": "n", "to": "stem", "scope": "font"}));
        }
    }
}

/// Next Pair goes on where one chose the pair: in the order of the list, or along the line on the canvas.
#[test]
fn next_pair_follows_the_place_where_the_pair_was_chosen() {
    let mut s = font();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "noh", "size": 200.0}]}})).unwrap();
    let mut t = started(s, "n", "o");
    for (left, value) in [("n", -30), ("h", -20)] {
        run(&mut t, "kerning.setPair", json!({"left": left, "right": "o", "value": value}));
    }
    list(&mut t, "All pairs");
    press(&mut t, "Sort Pairs");
    press(&mut t, "By Value");
    row(&mut t, "no ", json!({}));
    press(&mut t, "Next Pair");
    assert_eq!(held(&mut t), "ho", "in the list");
    go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
    press(&mut t, "Next Pair");
    assert_eq!(held(&mut t), "oh", "along the line");
    assert!(found(&mut t, "Checked pairs: 0 / 2").is_some());
}

/// Every row has a box one checks and clears, and the bottom row counts them.
#[test]
fn a_pair_is_checked_and_unchecked_at_its_row() {
    let mut t = kerned();
    row(&mut t, "Ho ", json!({}));
    for (pressed, count) in [("Mark as Checked", 1), ("Mark as Checked", 2), ("Mark as Unchecked", 1)] {
        press(&mut t, pressed);
        assert!(found(&mut t, &format!("Checked pairs: {count} / 3")).is_some(), "{pressed}");
    }
}

/// The count goes with the boxes when a value changes and when one looks at another weight or another width.
#[test]
fn the_count_of_checked_pairs_follows_the_value_and_the_place_one_looks_at() {
    let mut s = two_axes();
    for (i, master) in masters(&s).into_iter().enumerate() {
        s.execute("kerning.setPair", &json!({"left": "n", "right": "o", "value": -10 * (i as i32 + 1), "master": master})).unwrap();
    }
    let mut t = started(s, "n", "o");
    list(&mut t, "All pairs");
    row(&mut t, "no ", json!({}));
    press(&mut t, "Mark as Checked");
    let counts = |t: &mut TestApp, count: usize, when: &str| {
        t.frames(4);
        assert!(found(t, &format!("Checked pairs: {count} / 1")).is_some(), "{when}");
    };
    counts(&mut t, 1, "checked");
    go(&mut t, json!({"place": "edit", "weight": 1}));
    counts(&mut t, 1, "another weight of the same row");
    go(&mut t, json!({"place": "edit", "axes": {"wdth": 75}, "weight": 0}));
    counts(&mut t, 0, "another width, with other values");
    go(&mut t, json!({"place": "edit", "axes": {"wdth": 100}, "weight": 0}));
    counts(&mut t, 1, "back");
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -99}));
    counts(&mut t, 0, "another value");
}

/// Add Pair puts the pair that is typed into the font with 0 and lists it alone.
#[test]
fn a_pair_that_is_added_is_in_the_font_and_in_the_list() {
    let mut t = started(font(), "n", "o");
    let before = steps(&t);
    press(&mut t, "Add Pair");
    t.ok("ui.text", json!({"text": "Hn"}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(8);
    assert_eq!((kern(&t, "H", "n", 0), steps(&t)), (Some(0.0), before + 1));
    assert!(found(&mut t, "Hn 0").is_some());
}

/// The order by the right glyph has the pairs that end alike under each other.
#[test]
fn pairs_stand_in_the_order_of_a_glyph() {
    let mut t = kerned();
    run(&mut t, "kerning.setPair", json!({"left": "o", "right": "H", "value": -5}));
    let mut order = |by: &str| {
        press(&mut t, "Sort Pairs");
        press(&mut t, by);
        let mut at: Vec<(f32, &str)> = ["no ", "ho ", "Ho ", "oH "].into_iter().map(|name| (rect(&mut t, name).top(), name)).collect();
        at.sort_by(|a, b| a.0.total_cmp(&b.0));
        at.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
    };
    assert_eq!(order("By Value"), ["Ho ", "ho ", "no ", "oH "]);
    let right = order("By Right Glyph");
    let alone = right.iter().position(|name| *name == "oH ").unwrap();
    assert!(alone == 0 || alone == 3, "{right:?}");
}
