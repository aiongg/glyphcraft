//! The row that makes a part of the drawing: its name and count in all four places, why it is off, and what is there afterwards.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_model::LayerSide;
use glyphcraft_tools::Item;
use glyphcraft_window::tabs::TabAct;

use super::*;
use crate::places::doors;
use crate::places::testing::{go, key, masters, said, started, steps};
use crate::testing::TestApp;

/// The left foot of i, and its whole foot.
const FOOT: &[usize] = &[10, 11, 0];
const WHOLE_FOOT: &[usize] = &[10, 11, 0, 1, 2, 3];

fn run(t: &mut TestApp, id: &str, params: Value) {
    t.ok("engine.execute", json!({"command": id, "params": params}));
}

/// Draws a path in the master at the place `master`.
fn draw(t: &mut TestApp, name: &str, master: usize, points: &[(f64, f64)]) {
    if t.app.session.font().unwrap().glyph(name).is_none() {
        run(t, "glyph.newGlyph", json!({ "name": name }));
    }
    let nodes: Vec<Value> = points.iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
    let layer = masters(&t.app.session)[master].clone();
    run(t, "path.addPath", json!({"glyph": name, "layer": layer, "closed": true, "nodes": nodes}));
}

/// Edit, where i is a stem with equal serifs on its four corners, r one with a serif at its left foot, colon two equal
/// dots, and l a stem that has the serif of r in the first master alone. The masters have other stems and other serifs.
fn drawn() -> TestApp {
    let mut t = started();
    for (master, (w, reach, high)) in [(80.0, 40.0, 60.0), (160.0, 55.0, 85.0)].into_iter().enumerate() {
        let (l, r, top) = (100.0, 100.0 + w, 700.0);
        let (a, b) = (l - reach, r + reach);
        let up = top - high;
        draw(
            &mut t,
            "i",
            master,
            &[(a, 0.0), (b, 0.0), (b, high), (r, high), (r, up), (b, up), (b, top), (a, top), (a, up), (l, up), (l, high), (a, high)],
        );
        let foot = [(a, 0.0), (r, 0.0), (r, top), (l, top), (l, high), (a, high)];
        draw(&mut t, "r", master, &foot);
        let stem = [(l, 0.0), (r, 0.0), (r, top), (l, top)];
        draw(&mut t, "l", master, if master == 0 { &foot } else { &stem });
        for y in [0.0, 400.0] {
            draw(&mut t, "colon", master, &[(l, y), (l + w, y), (l + w, y + w), (l, y + w)]);
        }
    }
    t
}

fn nodes(at: &[usize]) -> Vec<Item> {
    at.iter().map(|node| Item::Point(0, *node)).collect()
}

fn hold(t: &mut TestApp, glyph: &str, items: Vec<Item>) {
    go(t, json!({"place": "edit", "glyph": glyph}));
    t.app.tools.selection = Selection::from_items(items);
}

/// Runs frames until the answer for what is selected is there: it is worked out on another thread.
fn answered(t: &mut TestApp) {
    for _ in 0..600 {
        t.frames(2);
        let question = selected(&t.app).unwrap();
        if t.app.makes.asked.fresh(&question) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("no answer for {:?}", selected(&t.app));
}

/// The row in the menu bar: its name, whether it can be chosen, and why not.
fn in_bar(t: &mut TestApp) -> Value {
    let bar = t.ok("ui.menu.list", json!({}));
    let rows: Vec<Value> = bar.as_array().unwrap().iter().flat_map(|menu| menu["items"].as_array().unwrap().clone()).collect();
    rows.into_iter().find(|row| row["command"] == MAKE).unwrap()
}

/// The names of what shows, and the ids they are reached by.
fn shown(t: &mut TestApp, name: &str) -> Vec<Value> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name).map(|e| e["id"].clone()).collect()
}

#[test]
fn the_name_follows_the_selection_and_counts_the_equal_drawings() {
    let mut t = drawn();
    let done = steps(&t);
    for (glyph, items, plain, counted) in [
        ("i", nodes(FOOT), "Make Corner Shape", "Make Corner Shape for 4 Corners"),
        ("i", nodes(WHOLE_FOOT), "Make Stroke End", "Make Stroke End for 2 Ends"),
        ("r", nodes(&[4, 5, 0]), "Make Corner Shape", "Make Corner Shape"),
        ("colon", nodes(&[0, 1, 2, 3]), "Make Component", "Make Component for 2 Drawings"),
        ("colon", vec![Item::Shape(0), Item::Shape(1)], "Make Component", "Make Component"),
    ] {
        hold(&mut t, glyph, items);
        assert_eq!(label(&t.app).as_deref(), Some(plain), "{glyph}, before the answer");
        answered(&mut t);
        assert_eq!((label(&t.app).as_deref(), lacks(&t.app)), (Some(counted), None), "{glyph}");
        let row = in_bar(&mut t);
        assert_eq!((&row["label"], &row["enabled"]), (&json!(counted), &json!(true)), "{glyph}");
    }
    assert_eq!(steps(&t), done, "asking changes nothing");
}

/// The right click, the three dots of Properties and Search have the row with its count as well, and a menu that is open gets
/// the count when it comes.
#[test]
fn every_way_in_shows_the_count() {
    const NAME: &str = "Make Corner Shape for 4 Corners";
    let mut t = drawn();
    let in_menu = |t: &TestApp| {
        let sections = &t.app.context_menus.canvas.as_ref().unwrap().sections;
        sections.iter().flat_map(|s| &s.items).filter(|i| i.command == MAKE).map(|i| i.label.to_string()).collect::<Vec<_>>()
    };
    hold(&mut t, "i", nodes(FOOT));
    // On the lower left node.
    t.ok("ui.contextMenu.list", json!({"x": 60, "y": 0}));
    assert_eq!(in_menu(&t).len(), 1, "one row, whatever was hit");
    answered(&mut t);
    t.frames(2);
    assert_eq!(in_menu(&t), [NAME]);
    key(&mut t, "Escape", json!({}));
    t.frames(2);

    hold(&mut t, "i", nodes(FOOT));
    answered(&mut t);
    let dots = shown(&mut t, "Panel Menu");
    let has = |t: &mut TestApp, id: &Value| {
        t.ok("ui.click", json!({"element": id}));
        t.frames(4);
        let rows = shown(t, NAME).len();
        key(t, "Escape", json!({}));
        t.frames(2);
        rows
    };
    let rows: usize = dots.iter().map(|id| has(&mut t, id)).sum();
    assert_eq!(rows, 1, "in Properties");

    hold(&mut t, "i", nodes(FOOT));
    answered(&mut t);
    key(&mut t, "K", json!({"cmd": true}));
    t.ok("ui.text", json!({"text": "make corner"}));
    t.frames(3);
    assert!(!shown(&mut t, NAME).is_empty(), "in Search");
}

#[test]
fn a_row_that_is_off_says_why() {
    let mut t = drawn();
    for (glyph, items, why) in [
        ("i", vec![], SELECT),
        ("i", nodes(&[0]), "at least two nodes"),
        ("i", nodes(&[0, 5]), "follow each other"),
        ("i", vec![Item::Point(0, 0), Item::Shape(0)], "one path, or whole paths"),
        // Older than the drawing.
        ("i", vec![Item::Point(7, 0), Item::Point(7, 1)], "one path, or whole paths"),
    ] {
        hold(&mut t, glyph, items.clone());
        t.frames(2);
        let said = lacks(&t.app).unwrap_or_default();
        assert!(said.contains(why), "{glyph} {items:?}: {said}");
        assert_eq!(in_bar(&mut t)["enabled"], json!(false), "{glyph} {items:?}");
    }
    // Only the engine finds this one: the end of the stem is plain already.
    hold(&mut t, "r", nodes(&[2, 3]));
    answered(&mut t);
    assert!(lacks(&t.app).unwrap().contains("plain already"));

    hold(&mut t, "i", nodes(FOOT));
    t.app.tab(TabAct::Side(LayerSide::Background));
    assert!(lacks(&t.app).is_some());
    t.app.tab(TabAct::Side(LayerSide::Foreground));
    run(&mut t, "glyph.toggleLocked", json!({"glyphs": ["i"]}));
    hold(&mut t, "i", nodes(FOOT));
    assert!(lacks(&t.app).unwrap().contains("locked"));
}

/// The part is made in one step and is selected, in the glyph that was open, and Add to Other Glyphs can be chosen.
#[test]
fn the_part_is_selected_and_can_go_to_other_glyphs() {
    for (glyph, items, part, words) in [
        ("i", nodes(FOOT), "_corner.i", "Corner shape made in 2 masters"),
        ("r", nodes(&[4, 5, 0]), "_corner.r", "Corner shape made in 2 masters"),
        ("colon", vec![Item::Shape(0)], "_part.colon", "Component made in 2 masters"),
    ] {
        // A part that draws the same would be used again.
        let mut t = drawn();
        hold(&mut t, glyph, items);
        answered(&mut t);
        let done = steps(&t);
        t.ok("ui.menu.invoke", json!({ "command": MAKE }));
        t.frames(3);
        assert_eq!(steps(&t), done + 1, "{glyph}: {}", t.app.status);
        let font = t.app.session.font().unwrap();
        assert!(font.glyph(part).is_some(), "{part}");
        assert_eq!(edited_glyph(font, &t.app.view), Some(glyph));
        let selection = &t.app.tools.selection;
        let held = if part.starts_with("_part") { &selection.shapes } else { &selection.hints };
        assert_eq!((held.len(), selection.points.len()), (1, 0), "{glyph}: {selection:?}");
        assert!(said(&mut t).to_string().contains(words), "{glyph}: {}", said(&mut t));
        if part.starts_with("_corner") {
            assert_eq!(doors::lacks(&t.app, doors::ADD), None, "{glyph}");
        }
    }
}

/// A master that is drawn otherwise keeps its drawing, and the window names it.
#[test]
fn a_master_that_does_not_match_is_named() {
    let mut t = drawn();
    hold(&mut t, "l", nodes(&[4, 5, 0]));
    answered(&mut t);
    t.ok("ui.menu.invoke", json!({ "command": MAKE }));
    t.frames(3);
    let said = said(&mut t).to_string();
    assert!(said.contains("Corner shape made in 1 of 2 masters") && said.contains("Bold doesn"), "{said}");
}
