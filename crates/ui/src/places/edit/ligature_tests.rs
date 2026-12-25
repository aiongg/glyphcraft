//! Make Ligature in the window: which letters it joins, what shows after it, and what undo and redo bring back.

use egui::{Event, Modifiers, PointerButton, Pos2, pos2};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::Shape;
use serde_json::json;

use super::ligature::{MAKE, WITH_PREVIOUS, row};
use super::part_tests::on_screen;
use super::texts::RECORD;
use crate::places::testing::{chord, font, found, go, key, pick_row, press, rect, said, steps};
use crate::testing::TestApp;

/// Edit over the letters n, o, h and H in two weights, at the first letter of `text`.
fn at(text: &str) -> TestApp {
    with(text, font())
}

fn with(text: &str, s: Session) -> TestApp {
    sized(text, 60.0, s)
}

fn sized(text: &str, size: f32, mut s: Session) -> TestApp {
    s.execute("glyph.addGlyphs", &json!({"text": "space acutecomb", "onExisting": "keep"})).unwrap();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": text, "size": size}]}})).unwrap();
    let mut t = TestApp::with(s);
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": text.chars().next().unwrap().to_string(), "fit": false}));
    t.frames(4);
    t
}

/// Text, with the letters from the `from`th one selected, `many` of them.
fn select(t: &mut TestApp, from: usize, many: usize) {
    key(t, "t", json!({}));
    key(t, "Home", json!({}));
    for _ in 0..from {
        key(t, "ArrowRight", json!({}));
    }
    for _ in 0..many {
        key(t, "ArrowRight", json!({"shift": true}));
    }
}

fn invoke(t: &mut TestApp, command: &str) {
    t.ok("ui.menu.invoke", json!({"command": command}));
    t.frames(6);
}

fn held(t: &TestApp) -> String {
    t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false).to_string()
}

fn has(t: &TestApp, glyph: &str) -> bool {
    t.app.session.font().unwrap().glyph(glyph).is_some()
}

/// The features of the first text.
fn features(t: &TestApp) -> Vec<String> {
    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    state["texts"]["texts"][0]["features"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()).collect()
}

#[test]
fn selected_letters_become_a_ligature_and_undo_selects_them_again() {
    let mut t = at("ohno");
    select(&mut t, 1, 2);
    let before = steps(&t);
    invoke(&mut t, MAKE);
    assert!(has(&t, "h_n.liga"), "{}", t.app.status);
    assert_eq!((held(&t).as_str(), steps(&t)), ("h_n.liga", before + 1), "one step, and it is held");
    assert!(features(&t).is_empty(), "programs have liga on by themselves");
    let shown = said(&mut t).to_string();
    assert!(shown.contains("Ligature h_n.liga in Ligatures"), "the feature goes by its name: {shown}");
    // The held ligature counts as its letters.
    assert_eq!(row(&t.app, MAKE).as_deref(), Some("Make Ligature hno"));
    assert_eq!(row(&t.app, WITH_PREVIOUS).as_deref(), Some("Make Ligature ohn"));
    chord(&mut t, "z");
    t.frames(4);
    assert!(!has(&t, "h_n.liga"));
    // The same letters are selected: the command takes them again.
    invoke(&mut t, MAKE);
    assert!(has(&t, "h_n.liga") && !has(&t, "n_o.liga"), "{}", t.app.status);
    chord(&mut t, "z");
    t.frames(4);
    key(&mut t, "z", json!({"cmd": true, "shift": true}));
    t.frames(4);
    assert_eq!(held(&t), "h_n.liga", "redo shows it");
}

#[test]
fn a_ligature_the_font_has_is_shown_without_a_step() {
    let mut t = at("ohno");
    t.ok("engine.execute", json!({"command": "glyph.makeLigature", "params": {"letters": ["h", "n"], "feature": "dlig"}}));
    t.frames(4);
    select(&mut t, 1, 2);
    let before = steps(&t);
    invoke(&mut t, MAKE);
    assert_eq!((held(&t).as_str(), steps(&t)), ("h_n", before));
    assert_eq!(features(&t), ["dlig"], "its feature goes on in the line");
}

#[test]
fn a_held_letter_joins_the_next_one_or_the_one_before() {
    let mut t = at("hno");
    invoke(&mut t, MAKE);
    assert_eq!(held(&t), "h_n.liga", "{}", t.app.status);
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!(held(&t), "h");
    key(&mut t, "Escape", json!({}));
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false}));
    t.ok("engine.execute", json!({"command": WITH_PREVIOUS, "params": {}}));
    t.frames(6);
    assert_eq!(held(&t), "h_n.liga", "{}", t.app.status);
}

#[test]
fn the_pair_with_kerning_becomes_a_ligature() {
    let mut t = at("hno");
    go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
    t.frames(4);
    invoke(&mut t, MAKE);
    assert_eq!(held(&t), "n_o.liga", "{}", t.app.status);
}

/// Where the first o of the line begins on the screen.
fn begins(t: &mut TestApp) -> f32 {
    // The o is held before Spacing is on: that tool offers a letter that is not held in a line of its own.
    go(t, json!({"place": "edit", "tool": "select", "glyph": "o", "fit": false}));
    go(t, json!({"place": "edit", "tool": "space", "side": "left"}));
    t.frames(4);
    rect(t, "Left of o").left()
}

/// The chip in Properties takes the ligature apart and joins it again. Its first letter is narrower, and the line stays.
#[test]
fn the_line_stays_when_the_chip_is_pressed() {
    let mut t = at("ohno");
    go(&mut t, json!({"place": "edit", "tool": "select", "glyph": "h", "fit": false}));
    t.frames(4);
    invoke(&mut t, MAKE);
    let before = begins(&mut t);
    for (from, to) in [("h_n.liga", "h"), ("h", "h_n.liga")] {
        go(&mut t, json!({"place": "edit", "tool": "select", "glyph": from, "fit": false}));
        t.frames(4);
        press(&mut t, "Standard Ligatures");
        t.frames(4);
        assert_eq!(held(&t), to, "{}", t.app.status);
        let now = begins(&mut t);
        assert!((now - before).abs() < 1.0, "from {from} to {to}: {before} became {now}");
    }
}

/// The ligature is wider than the letter that was held, and the line stays where it is, also after undo.
#[test]
fn the_line_stays_where_it_begins() {
    for kerning in [true, false] {
        let mut t = at("ohno");
        let before = begins(&mut t);
        if kerning {
            go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["h", "n"]}));
        } else {
            go(&mut t, json!({"place": "edit", "tool": "select", "glyph": "h", "fit": false}));
        }
        t.frames(4);
        invoke(&mut t, MAKE);
        assert_eq!(held(&t), "h_n.liga", "{}", t.app.status);
        let made = begins(&mut t);
        assert!((made - before).abs() < 1.0, "with Kerning {kerning}: {before} became {made}");
        chord(&mut t, "z");
        t.frames(4);
        assert!(!has(&t, "h_n.liga"));
        let undone = begins(&mut t);
        assert!((undone - before).abs() < 1.0, "undo with Kerning {kerning}: {before} became {undone}");
    }
}

#[test]
fn a_space_an_accent_and_one_letter_make_none() {
    for (text, from, many, why) in [
        ("h no", 0, 3, "A space can't be part of a ligature"),
        ("h\u{301}no", 1, 1, "An accent alone can't be part of a ligature"),
        ("hno", 0, 1, "Select letters side by side"),
        ("hno", 0, 0, "Select letters side by side"),
        // A new font has the letters a to z, and no figures.
        ("h1o", 0, 2, "Add the missing letters first"),
        ("hn\noo", 1, 2, "Select letters side by side"),
    ] {
        let mut t = at(text);
        select(&mut t, from, many);
        let before = steps(&t);
        let _ = t.call("engine.execute", json!({"command": MAKE, "params": {}}));
        t.frames(4);
        assert_eq!(steps(&t), before, "{text:?}");
        let shown = said(&mut t).to_string();
        assert!(shown.contains(why), "{text:?}: {shown}");
    }
}

fn right_click(t: &mut TestApp, at: Pos2) {
    let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(at)]);
    t.frame_with(vec![press(true)]);
    t.frame_with(vec![press(false)]);
    t.frames(4);
}

/// The right click with Text names the selected letters, and keeps them selected.
#[test]
fn the_right_click_with_text_shows_the_letters_it_joins() {
    let mut t = at("ohno");
    select(&mut t, 1, 2);
    let line = rect(&mut t, "Move Line");
    right_click(&mut t, pos2(line.right() + 60.0, line.center().y + 40.0));
    press(&mut t, "Make Ligature hn");
    t.frames(4);
    assert_eq!(held(&t), "h_n.liga", "{}", t.app.status);
}

/// Select has no drawing of a letter below 120 points, so the menu is that of the letters. The right click holds the letter.
#[test]
fn a_right_click_with_select_on_a_small_letter_offers_it_with_each_neighbor() {
    let mut t = sized("hno", 100.0, font());
    let n = on_n(&mut t);
    right_click(&mut t, n);
    assert_eq!(held(&t), "n");
    assert!(found(&mut t, "Make Ligature no").is_some(), "with the next one");
    press(&mut t, "Make Ligature hn");
    t.frames(4);
    assert_eq!(held(&t), "h_n.liga", "{}", t.app.status);
}

/// Select, and a point on the n of a line that begins with hn. The numbers of the spacing tool tell where the letters stand.
fn on_n(t: &mut TestApp) -> Pos2 {
    go(t, json!({"place": "edit", "tool": "space", "glyph": "h", "side": "left", "fit": false}));
    t.frames(4);
    let (left, right) = (rect(t, "Left of h"), rect(t, "Right of h"));
    key(t, "v", json!({}));
    t.frames(4);
    pos2(right.right() + 0.3 * (right.right() - left.left()), left.top() - 25.0)
}

/// The small letters have a menu of their own, and the drawing has another: one right click opens one of them.
#[test]
fn a_right_click_on_the_drawing_opens_no_menu_of_the_letters_behind_it() {
    let mut t = sized("hno", 100.0, font());
    let n = on_n(&mut t);
    right_click(&mut t, n);
    press(&mut t, "Make Ligature hn");
    t.frames(4);
    go(&mut t, json!({"place": "edit", "glyph": "h_n.liga", "fit": true}));
    t.frames(4);
    let inside = on_screen(&t, 200.0, 250.0);
    right_click(&mut t, inside);
    // A row that only the menu of the drawing has.
    press(&mut t, "Add Guide");
    t.frames(4);
    assert!(found(&mut t, "Make Ligature").is_none(), "no second menu is left");
}

/// A ligature as small as the line shows it can be taken apart where it was made.
#[test]
fn the_menu_of_a_small_ligature_decomposes_it_in_every_master() {
    let mut t = sized("hno", 100.0, font());
    let n = on_n(&mut t);
    right_click(&mut t, n);
    assert!(found(&mut t, "Decompose Glyph").is_none(), "n has no parts");
    press(&mut t, "Make Ligature hn");
    t.frames(4);
    right_click(&mut t, n);
    press(&mut t, "Decompose Glyph");
    t.frames(6);
    let font = t.app.session.font().unwrap();
    let glyph = font.glyph("h_n.liga").unwrap();
    for master in font.masters.iter() {
        let shapes = &glyph.layer(&master.id).unwrap().shapes;
        assert!(!shapes.is_empty() && shapes.iter().all(|shape| matches!(shape, Shape::Path(_))), "{}: {}", master.name, t.app.status);
    }
}

#[test]
fn properties_switches_a_ligature_and_moves_it() {
    let mut t = at("hno");
    invoke(&mut t, MAKE);
    // Off in the line: its letters show, and the section stays.
    press(&mut t, "Standard Ligatures");
    t.frames(4);
    assert_eq!((held(&t).as_str(), features(&t)), ("h", vec!["-liga".to_string()]));
    press(&mut t, "Standard Ligatures");
    t.frames(4);
    assert_eq!((held(&t).as_str(), features(&t).len()), ("h_n.liga", 0));
    let before = steps(&t);
    // The section Features stands in the same panel.
    let lists = t.ok("ui.elements", json!({"role": "comboBox", "prefix": "Feature"}));
    let list = lists["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Feature").unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": list}));
    t.frames(4);
    pick_row(&mut t, "Discretionary");
    t.frames(4);
    assert_eq!((held(&t).as_str(), steps(&t)), ("h_n", before + 1), "{}", t.app.status);
    assert_eq!(features(&t), ["dlig"], "it stays in view");
    assert!(has(&t, "h_n") && !has(&t, "h_n.liga"));
}

#[test]
fn properties_of_a_selected_range_has_the_button() {
    let mut t = at("hno");
    select(&mut t, 0, 3);
    press(&mut t, "Make Ligature");
    t.frames(6);
    assert_eq!(held(&t), "h_n_o.liga", "{}", t.app.status);
}

/// A line that was written in after the ligature keeps what stands there when the step is taken back.
#[test]
fn undo_leaves_a_line_alone_that_was_written_in() {
    let mut t = at("hno");
    invoke(&mut t, MAKE);
    key(&mut t, "t", json!({}));
    key(&mut t, "Home", json!({}));
    t.ok("ui.text", json!({"text": "oo"}));
    t.frames(3);
    chord(&mut t, "z");
    chord(&mut t, "z");
    t.frames(4);
    assert!(!has(&t, "h_n.liga"));
    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    assert_eq!(state["texts"]["texts"][0]["text"], "hno");
}

/// A ligature that stands in the line by itself, as one that was put there from a panel, gives its letters to the longer one.
#[test]
fn a_ligature_in_the_line_and_a_letter_become_a_longer_one() {
    let mut s = font();
    s.execute("glyph.makeLigature", &json!({"letters": ["h", "n"]})).unwrap();
    let mut t = with("o/h_n.liga/o", s);
    let text = |t: &TestApp| {
        let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
        state["texts"]["texts"][0]["text"].as_str().unwrap().to_string()
    };
    let before = text(&t);
    assert!(before.contains("h_n.liga"), "{before}");
    select(&mut t, 1, 2);
    invoke(&mut t, MAKE);
    assert_eq!((held(&t).as_str(), text(&t).as_str()), ("h_n_o.liga", "ohno"), "{}", t.app.status);
    // Another one after it: each undo gives back its own letters.
    select(&mut t, 0, 2);
    invoke(&mut t, MAKE);
    assert!(has(&t, "o_h_n_o.liga"), "{}", t.app.status);
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!((has(&t, "o_h_n_o.liga"), text(&t).as_str()), (false, "ohno"));
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!((has(&t, "h_n_o.liga"), text(&t)), (false, before));
}

#[test]
fn seventeen_letters_are_too_many() {
    let mut t = at(&"h".repeat(17));
    select(&mut t, 0, 17);
    let before = steps(&t);
    let _ = t.call("engine.execute", json!({"command": MAKE, "params": {}}));
    t.frames(4);
    assert_eq!(steps(&t), before);
    let shown = said(&mut t).to_string();
    assert!(shown.contains("A ligature joins at most 16 letters"), "{shown}");
}
