//! The kerning groups: the tab of the panel Kerning (card K2) and the large view (cards K4 and K10).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use egui::{PointerButton, Rect, pos2};
use serde_json::json;

use super::{group_of, kern, run, started};
use crate::places::testing::{drag, enter, font, found, hover, key, press, steps, type_into};
use crate::testing::TestApp;

/// n and h share their right side, and H has a group of its own; both groups are kerned with o. The tab shows the right
/// sides, with the group of H.
fn grouped() -> TestApp {
    let mut t = started(font(), "n", "o");
    for (glyphs, group, value) in [(vec!["n", "h"], "n", -30), (vec!["H"], "H", -70)] {
        run(&mut t, "kerning.setRightGroup", json!({"glyphs": glyphs, "group": group}));
        run(&mut t, "kerning.setPair", json!({"left": format!("@{group}"), "right": "o", "value": value}));
    }
    key(&mut t, "G", json!({}));
    press(&mut t, "Right side");
    t
}

/// Where the controls called exactly `name` stand, from the top down.
fn called(t: &mut TestApp, name: &str) -> Vec<Rect> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["visible"] == true && e["label"] == name);
    let at = |rect: &serde_json::Value, i: usize| rect[i].as_f64().unwrap() as f32;
    let rects = named.map(|e| &e["rect"]).map(|r| Rect::from_min_max(pos2(at(r, 0), at(r, 1)), pos2(at(r, 2), at(r, 3))));
    let mut rects: Vec<Rect> = rects.collect();
    rects.sort_by(|a, b| a.top().total_cmp(&b.top()));
    rects
}

/// [`called`] left of `before`.
fn left_of(t: &mut TestApp, before: f32, name: &str) -> Vec<Rect> {
    called(t, name).into_iter().filter(|rect| rect.right() <= before).collect()
}

/// Presses the middle of `rect`.
fn click(t: &mut TestApp, rect: Rect) {
    t.ok("ui.click", json!({"x": rect.center().x, "y": rect.center().y}));
    t.frames(4);
}

/// The large view of the group of n and h, with its part `part`. Gives the room under its bar.
fn large(t: &mut TestApp, part: &str) -> Rect {
    let edge = edge(t);
    let row = left_of(t, edge, "h")[0];
    click(t, row);
    press(t, "Open Large View");
    let close = found(t, "Close Large View").unwrap();
    let bar = found(t, "Group name").unwrap();
    let segment = called(t, part).into_iter().find(|rect| rect.left() > edge && rect.top() < bar.bottom()).unwrap();
    click(t, segment);
    Rect::from_min_max(pos2(edge, bar.bottom()), pos2(close.right(), f32::INFINITY))
}

/// The right end of the panel Kerning.
fn edge(t: &mut TestApp) -> f32 {
    found(t, "Delete Group").unwrap().right() + 12.0
}

#[test]
fn a_glyph_dragged_onto_a_group_goes_into_it_and_the_group_it_leaves_empty_goes() {
    let mut t = grouped();
    let edge = edge(&mut t);
    // The row of the group of H, and under it the glyph.
    let of_h = left_of(&mut t, edge, "H");
    assert_eq!(of_h.len(), 2, "{of_h:?}");
    let to = left_of(&mut t, edge, "h")[0].center();
    let before = steps(&t);
    drag(&mut t, PointerButton::Primary, of_h[1].center(), to);
    assert_eq!((group_of(&t, "H").as_deref(), kern(&t, "H", "o", 0), steps(&t)), (Some("n"), Some(-30.0), before + 1));
    assert!(!serde_json::to_string(&t.app.session.font().unwrap().kerning).unwrap().contains("@H"), "its pairs went with it");
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!((group_of(&t, "H").as_deref(), kern(&t, "H", "o", 0)), (Some("H"), Some(-70.0)));
}

#[test]
fn a_glyph_dragged_onto_no_group_is_in_none_and_keeps_its_kerning() {
    let mut t = grouped();
    let edge = edge(&mut t);
    let glyph = left_of(&mut t, edge, "H")[1].center();
    let to = left_of(&mut t, edge, "No Group")[0].center();
    drag(&mut t, PointerButton::Primary, glyph, to);
    assert_eq!((group_of(&t, "H"), kern(&t, "H", "o", 0)), (None, Some(-70.0)));
}

#[test]
fn a_search_finds_a_group_by_any_of_its_glyphs() {
    let mut t = grouped();
    let edge = edge(&mut t);
    enter(&mut t, "Find group or glyph", "n");
    assert!(left_of(&mut t, edge, "No Group").is_empty());
    assert_eq!(left_of(&mut t, edge, "h").len(), 1, "the row of the group n names its other glyph");
}

/// Esc closes the view, and the canvas is there again.
#[test]
fn the_large_view_renames_the_group_with_its_pairs_and_closes_with_escape() {
    let mut t = grouped();
    press(&mut t, "Open Large View");
    assert!(found(&mut t, "Accented forms with base").is_some());
    enter(&mut t, "Group name", "stem");
    assert_eq!((group_of(&t, "H").as_deref(), kern(&t, "H", "o", 0)), (Some("stem"), Some(-70.0)));
    press(&mut t, "Members");
    key(&mut t, "Escape", json!({}));
    assert!(found(&mut t, "Accented forms with base").is_none());
}

/// Of the group of n and h, h has an exception.
#[test]
fn the_pairs_of_a_group_change_in_place_and_an_exception_goes_back_to_it() {
    let mut t = grouped();
    run(&mut t, "kerning.setPair", json!({"left": "h", "right": "o", "value": -10}));
    let room = large(&mut t, "Pairs");
    press(&mut t, "Show Exceptions");
    let fields = |t: &mut TestApp| -> Vec<(String, Rect)> {
        let all = t.ok("ui.elements", json!({"role": "spinButton", "prefix": "Kerning"}));
        let at = |rect: &serde_json::Value, i: usize| rect[i].as_f64().unwrap() as f32;
        let one = |e: &serde_json::Value| {
            let r = &e["rect"];
            (e["id"].as_str().unwrap().to_string(), Rect::from_min_max(pos2(at(r, 0), at(r, 1)), pos2(at(r, 2), at(r, 3))))
        };
        let mut all: Vec<_> = all["elements"].as_array().unwrap().iter().filter(|e| e["rect"].is_array()).map(one).collect();
        all.retain(|(_, rect)| room.contains(rect.center()));
        all.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
        all
    };
    let [whole, own] = <[_; 2]>::try_from(fields(&mut t)).unwrap();
    let before = steps(&t);
    type_into(&mut t, &whole.0, "-50");
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0), steps(&t)), (Some(-50.0), Some(-10.0), before + 1));
    hover(&mut t, own.1.center());
    let trash = called(&mut t, "Delete Exception").into_iter().find(|rect| rect.y_range().contains(own.1.center().y)).unwrap();
    click(&mut t, trash);
    assert_eq!((kern(&t, "h", "o", 0), steps(&t)), (Some(-50.0), before + 2));
}
