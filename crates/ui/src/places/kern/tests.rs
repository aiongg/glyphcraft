//! Kern, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::rc::Rc;

use glyphcraft_engine::Session;
use glyphcraft_spacing::kerning::{Direction, KernIndex};
use serde_json::json;

use super::seen::{NOTE, Seen, State};
use super::values::Pair;
use crate::places::shared::doc::Doc;
use crate::places::shared::store::View;
use crate::places::testing::{element, enter, go, kept, key, steps, window};
use crate::testing::TestApp;

/// What applies between two letters in a drawing.
fn kern(t: &TestApp, left: &str, right: &str, master: usize) -> Option<f64> {
    let font = t.app.session.font().unwrap();
    let id = font.masters[master].id.clone();
    KernIndex::new(font).lookup(Direction::Ltr, &id, left, right).unwrap().map(|a| a.value)
}

fn run(t: &mut TestApp, command: &str, params: serde_json::Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(2);
}

/// The window in Kern, at n and the o beside it.
fn started() -> TestApp {
    let mut t = window();
    go(&mut t, json!({"place": "kern", "pair": ["n", "o"]}));
    t
}

#[test]
fn a_run_of_arrows_kerns_the_pair_in_the_held_weight_as_one_step() {
    let mut t = started();
    let before = steps(&t);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({"shift": true}));
    key(&mut t, "ArrowRight", json!({"alt": true}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n", "o", 1)), (Some(-24.0), None));
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert_eq!(kern(&t, "n", "o", 0), None);
}

#[test]
fn a_weight_between_the_drawings_kerns_every_drawing_it_is_made_of() {
    let mut t = started();
    go(&mut t, json!({"place": "kern", "glyph": "n", "weight": 1}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "n", "o", 1)), (Some(-5.0), Some(-5.0)));
}

#[test]
fn the_groups_share_a_value_until_one_letter_kerns_alone_and_goes_back() {
    let mut t = started();
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Q", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-5.0), Some(-5.0)));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-15.0), Some(-5.0)), "only n");
    key(&mut t, "Q", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-5.0), Some(-5.0)), "with its group again");
}

#[test]
fn a_typed_number_is_the_value_and_0_takes_it_away() {
    let mut t = started();
    enter(&mut t, "Kerning 0", "-40");
    assert_eq!(kern(&t, "n", "o", 0), Some(-40.0));
    key(&mut t, "0", json!({}));
    assert_eq!(kern(&t, "n", "o", 0), None);
}

#[test]
fn typed_letters_are_the_pair_and_a_word_gives_its_pairs_one_after_the_other() {
    let mut t = started();
    enter(&mut t, "Type a pair or more", "ho");
    key(&mut t, "ArrowRight", json!({}));
    enter(&mut t, "Type a pair or more", "noho");
    key(&mut t, "ArrowDown", json!({}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern(&t, "h", "o", 0), kern(&t, "o", "h", 0), kern(&t, "n", "o", 0)), (Some(5.0), Some(-5.0), None));
}

/// First values go to the groups, and a value that is there stays.
#[test]
fn first_values_fill_what_is_missing_and_make_no_exceptions() {
    let mut t = started();
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -7}));
    enter(&mut t, "Type a pair or more", "noo");
    let more = element(&mut t, "Order, and this list");
    t.ok("ui.click", json!({"element": more}));
    t.frames(3);
    let first = element(&mut t, "First values where there are none");
    t.ok("ui.click", json!({"element": first}));
    t.frames(4);
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-7.0), Some(-7.0)));
    let font = t.app.session.font().unwrap();
    let own = font.kerning.ltr.0.iter().flat_map(|m| &m.firsts).any(|f| f.first == "n");
    assert!(!own, "n has no pair of its own");
}

fn click(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// The kerning group of a letter's right side.
fn right_group(t: &TestApp, glyph: &str) -> Option<String> {
    t.app.session.font().unwrap().glyph(glyph).unwrap().kern_groups.right.clone()
}

#[test]
fn picked_letters_become_a_group_with_the_first_ones_kerning_and_one_leaves_with_it() {
    let mut t = started();
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -30}));
    run(&mut t, "kerning.setPair", json!({"left": "h", "right": "H", "value": 8}));
    let before = steps(&t);
    click(&mut t, "Groups");
    enter(&mut t, "Type letters to pick", "nh");
    click(&mut t, "New group of these 2");
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-30.0), Some(-30.0)));
    assert_eq!((kern(&t, "h", "H", 0), kern(&t, "n", "H", 0)), (Some(8.0), None), "h keeps what only it had");
    assert!(right_group(&t, "h").is_some() && right_group(&t, "h") == right_group(&t, "n"));
    assert_eq!(steps(&t), before + 1);
    enter(&mut t, "Type letters to pick", "h");
    click(&mut t, "Take out of the group");
    assert_eq!((kern(&t, "h", "o", 0), right_group(&t, "h")), (Some(-30.0), None));
    assert_eq!(steps(&t), before + 2);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert_eq!((kern(&t, "h", "o", 0), right_group(&t, "n")), (None, None));
}

#[test]
fn groups_come_from_the_shapes_and_keep_the_pairs() {
    let mut t = started();
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -30}));
    let before = steps(&t);
    click(&mut t, "Groups");
    click(&mut t, "Make groups from the shapes");
    t.frames(4);
    assert!(right_group(&t, "n").is_some() && right_group(&t, "h") == right_group(&t, "n"));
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
pub fn view_of(letters: &[(&str, char)]) -> View {
    let doc = Doc::read(&mut boxes(letters), None).unwrap();
    View { doc, weight: 0, store: Rc::default() }
}

/// The window in Kern over Latin, Hebrew and Arabic letters, at the pair of `first` and `second` as one reads them.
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
    let mut t = TestApp::with(s);
    run(&mut t, "window.newWindow", json!({"on": true}));
    go(&mut t, json!({"place": "kern", "pair": [first, second]}));
    t
}

/// What applies between two letters read from right to left, in the order one reads.
fn kern_left(t: &TestApp, first: &str, second: &str) -> Option<f64> {
    let font = t.app.session.font().unwrap();
    KernIndex::new(font).lookup(Direction::Rtl, &font.masters[0].id, first, second).unwrap().map(|a| a.value)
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
fn a_hebrew_pair_follows_the_arrow_and_comes_out_so_in_the_font() {
    let mut t = turned("resh-hb", "alef-hb");
    let before = set(&mut t, "רא", "resh-hb", "alef-hb");
    key(&mut t, "ArrowRight", json!({"shift": true}));
    assert_eq!(kern_left(&t, "resh-hb", "alef-hb"), Some(-20.0), "the second letter goes right, to the first");
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern_left(&t, "resh-hb", "alef-hb"), kern_left(&t, "alef-hb", "resh-hb")), (Some(-15.0), None));
    assert_eq!(kern(&t, "alef-hb", "resh-hb", 0), None, "nothing goes to the other direction");
    assert!((set(&mut t, "רא", "resh-hb", "alef-hb") - (before - 15.0)).abs() < 0.01);
}

#[test]
fn a_hebrew_group_is_on_the_side_of_the_gap_and_one_letter_kerns_alone_and_goes_back() {
    let mut t = turned("resh-hb", "alef-hb");
    // The first letter stands at the right: its left side is at the gap.
    run(&mut t, "kerning.setLeftGroup", json!({"glyphs": ["resh-hb", "dalet-hb"], "group": "resh"}));
    enter(&mut t, "Kerning 0", "-40");
    assert_eq!((kern_left(&t, "resh-hb", "alef-hb"), kern_left(&t, "dalet-hb", "alef-hb")), (Some(-40.0), Some(-40.0)));
    key(&mut t, "E", json!({}));
    key(&mut t, "ArrowLeft", json!({}));
    assert_eq!((kern_left(&t, "resh-hb", "alef-hb"), kern_left(&t, "dalet-hb", "alef-hb")), (Some(-35.0), Some(-40.0)), "only resh");
    key(&mut t, "E", json!({}));
    assert_eq!(kern_left(&t, "resh-hb", "alef-hb"), Some(-40.0), "with its group again");
    key(&mut t, "0", json!({}));
    assert_eq!((kern_left(&t, "resh-hb", "alef-hb"), kern_left(&t, "dalet-hb", "alef-hb")), (None, None));
}

#[test]
fn arabic_pairs_kern_in_their_joined_forms() {
    let mut t = turned("reh-ar.fina", "alef-ar");
    let (reh, waw) = (set(&mut t, "برا", "reh-ar.fina", "alef-ar"), set(&mut t, "بوب", "waw-ar.fina", "beh-ar"));
    key(&mut t, "ArrowRight", json!({}));
    go(&mut t, json!({"place": "kern", "pair": ["waw-ar.fina", "beh-ar"]}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert!((set(&mut t, "برا", "reh-ar.fina", "alef-ar") - (reh - 5.0)).abs() < 0.01);
    assert!((set(&mut t, "بوب", "waw-ar.fina", "beh-ar") - (waw + 5.0)).abs() < 0.01);
    assert_eq!(kern_left(&t, "reh-ar", "alef-ar"), None, "the letter alone is a pair of its own");
}

#[test]
fn the_pair_decides_the_direction_and_a_figure_beside_hebrew_is_left_alone() {
    let mut t = turned("n", "o");
    key(&mut t, "ArrowLeft", json!({}));
    go(&mut t, json!({"place": "kern", "pair": ["alef-hb", "one"]}));
    let before = steps(&t);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!((kern(&t, "n", "o", 0), steps(&t)), (Some(-5.0), before));
    enter(&mut t, "Type a pair or more", "רא");
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    assert_eq!(kern_left(&t, "resh-hb", "alef-hb"), Some(5.0), "typed as one reads");
}

/// The font that shows, at the first weight.
fn view(t: &TestApp) -> View {
    let places = t.app.places.as_ref().unwrap();
    View { doc: std::rc::Rc::clone(places.doc.as_ref().unwrap()), weight: 0, store: std::rc::Rc::clone(&places.store) }
}

/// What somebody who marked nothing sees of a pair.
fn fresh(t: &TestApp, pair: &Pair) -> State {
    let view = view(t);
    let mut seen = Seen::default();
    seen.follow(&view.doc.font);
    seen.state(&view, pair)
}

/// The place goes with the arrangement it stood in; the pairs looked at there are in the font.
#[test]
fn another_arrangement_keeps_the_pairs_looked_at() {
    let mut t = started();
    key(&mut t, "ArrowDown", json!({}));
    run(&mut t, "places.arrange", json!({"window": {}}));
    assert_eq!(kept(&t, NOTE).as_str().unwrap_or_default().lines().count(), 1);
}

#[test]
fn a_save_writes_the_pairs_looked_at_and_nothing_when_there_are_none() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-kern-seen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Seen.glyphcraft");
    let (no, on): (Pair, Pair) = (("n".into(), "o".into()), ("o".into(), "n".into()));
    let mut t = started();
    run(&mut t, "file.saveAs", json!({"path": path}));
    assert!(glyphcraft_engine::font_record::list(t.app.session.font().unwrap()).is_empty());
    let before = steps(&t);
    key(&mut t, "ArrowDown", json!({}));
    run(&mut t, "file.save", json!({}));
    assert_eq!((steps(&t), t.app.session.active().unwrap().modified()), (before, false));

    let mut other = started();
    run(&mut other, "file.open", json!({"path": path}));
    assert_eq!((fresh(&other, &no), fresh(&other, &on)), (State::Seen, State::New));
    run(&mut other, "kerning.setPair", json!({"left": "n", "right": "o", "value": -30}));
    assert_eq!(fresh(&other, &no), State::Changed);

    // A second place on the font adds its marks to the ones that are there.
    let mut second = Seen::default();
    second.mark(&view(&other), &on);
    let note = second.note(other.app.session.active().unwrap()).unwrap();
    run(&mut other, "font.record.note", json!({"name": NOTE, "value": note}));
    assert_eq!(kept(&other, NOTE).as_str().unwrap().lines().count(), 2);
    assert_eq!((fresh(&other, &no), fresh(&other, &on)), (State::Changed, State::Seen));
    let _ = std::fs::remove_dir_all(&dir);
}
