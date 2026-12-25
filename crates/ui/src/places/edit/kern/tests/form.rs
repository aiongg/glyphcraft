//! The held pair in Properties (card P20).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use serde_json::{Value, json};

use super::{boxes, held, kern, run, started};
use crate::places::testing::{element, font, found, go, key, masters, press, reveal, steps};
use crate::testing::TestApp;

/// Presses Exception in the section `glyph`: First glyph or Second glyph.
pub(super) fn exception(t: &mut TestApp, glyph: &str) {
    choose(t, glyph, "Exception");
}

/// Presses `how`, Group or Exception, in the section `glyph`, scrolled into view.
pub(super) fn choose(t: &mut TestApp, glyph: &str, how: &str) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let all = all["elements"].as_array().unwrap();
    let top = |e: &Value| e["rect"][1].as_f64().unwrap_or(f64::MAX);
    let head = all.iter().find(|e| e["label"] == glyph).unwrap_or_else(|| panic!("no `{glyph}`"));
    let under = all.iter().filter(|e| e["label"] == how && top(e) >= top(head));
    let id = under.min_by(|a, b| top(a).total_cmp(&top(b))).unwrap()["id"].clone();
    reveal(t, &id);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// n and h in one group, kerned with o by -30.
fn grouped() -> TestApp {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -30}));
    t
}

/// An exception has a value of its own and stands in the list of them; deleted there, the glyph has that of its group.
#[test]
fn a_glyph_becomes_an_exception_and_goes_back_to_its_group() {
    let mut t = grouped();
    exception(&mut t, "First glyph");
    key(&mut t, "ArrowLeft", json!({}));
    t.frames(60);
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0)), (Some(-31.0), Some(-30.0)));
    let before = steps(&t);
    let trash = json!(element(&mut t, "Delete Exception"));
    reveal(&mut t, &trash);
    press(&mut t, "Delete Exception");
    assert_eq!((kern(&t, "n", "o", 0), steps(&t)), (Some(-30.0), before + 1));
}

/// The trash can beside the value, and Delete, take an exception away as the one in the list of them does. Halfway between
/// Light and Bold the pair of the group in Bold, which has no exception, stays.
#[test]
fn an_exception_that_is_deleted_at_its_value_leaves_the_value_of_the_group() {
    for (weight, how) in [(0, "trash"), (0, "key"), (1, "trash"), (1, "key")] {
        let mut t = grouped();
        let bold = masters(&t.app.session)[1].clone();
        run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -25, "master": bold}));
        run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -100}));
        go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"], "weight": weight}));
        t.frames(4);
        let before = steps(&t);
        if how == "key" {
            key(&mut t, "Delete", json!({}));
        } else {
            let all = t.ok("ui.elements", json!({"limit": 2000}));
            // The list of pairs, at the left, has one of the same name.
            let left = |e: &Value| e["rect"][0].as_f64().unwrap_or(0.0);
            let trash = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Delete Pair" && left(e) > 400.0).unwrap();
            let id = trash["id"].clone();
            t.ok("ui.click", json!({"element": id}));
            t.frames(4);
        }
        let values = [0, 1].map(|master| ["n", "h"].map(|left| kern(&t, left, "o", master)));
        assert_eq!((values, steps(&t)), ([[Some(-30.0); 2], [Some(-25.0); 2]], before + 1), "weight {weight}, {how}");
    }
}

/// The number of the group stands in the form, and a new line has the pair of every glyph of it.
#[test]
fn a_line_with_the_pair_of_every_glyph_of_the_group() {
    let mut t = grouped();
    // The state has no lines as long as nobody wrote any: the pair stands in a word the font is shown with.
    let lines = |t: &TestApp| {
        let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
        state["texts"]["texts"].as_array().into_iter().flatten().map(|text| text["text"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let before = lines(&t);
    let undo = steps(&t);
    press(&mut t, "Add Line with Group Members");
    let after = lines(&t);
    assert!(after.len() > before.len(), "{before:?} {after:?}");
    let last = after.last().unwrap();
    assert!(last.len() == 4 && last.contains("no") && last.contains("ho"), "{last}");
    assert_eq!(steps(&t), undo, "the font stays as it is");
}

/// A group with more pairs than a line has room for goes on in further lines, whole pairs in each. Letters that reach over
/// their line show whole when it is in use: nothing is painted over them.
#[test]
fn a_line_of_many_members_wraps_and_shows_its_accents() {
    let names: Vec<(String, char)> = ('A'..='Z').chain('a'..='z').map(|c| (c.to_string(), c)).collect();
    let mut session = boxes(&names.iter().map(|(name, c)| (name.as_str(), *c)).collect::<Vec<_>>());
    let members: Vec<&str> = names.iter().map(|(name, _)| name.as_str()).filter(|name| *name != "o").collect();
    for name in &members {
        session.execute("path.addRectangle", &json!({"glyph": name, "x": 60, "y": 700, "width": 100, "height": 500})).unwrap();
    }
    session.execute("kerning.setRightGroup", &json!({"glyphs": members, "group": "n"})).unwrap();
    let mut t = started(session, "n", "o");
    press(&mut t, "Add Line with Group Members");
    t.frames(4);

    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    let last = state["texts"]["texts"].as_array().unwrap().last().unwrap().clone();
    let rows: Vec<Vec<char>> = last["text"].as_str().unwrap().split('\n').map(|row| row.chars().collect()).collect();
    let mut firsts: Vec<String> = rows.iter().flatten().step_by(2).map(char::to_string).collect();
    firsts.sort_unstable();
    let mut all = members.clone();
    all.sort_unstable();
    assert_eq!(firsts, all, "every member once");
    assert!(rows.iter().all(|row| row.iter().skip(1).step_by(2).all(|c| *c == 'o')), "whole pairs: {rows:?}");
    let paper = t.app.view.canvas.rect;
    let font = t.app.session.font().unwrap();
    let width = |c: &char| font.glyph(&c.to_string()).unwrap().layers[0].width;
    let scale = last["size"].as_f64().unwrap() / f64::from(font.units_per_em);
    for row in &rows {
        assert!(row.iter().map(width).sum::<f64>() * scale < f64::from(paper.width()), "{row:?} on {paper:?}");
    }
    assert!(rows.len() > 1 && rows[0].len() >= 4, "as many as fit: {rows:?}");

    // On to the first pair of the new text, which brings it into use.
    let first: String = rows[0].iter().skip(if rows[0][0] == 'n' { 2 } else { 0 }).take(2).collect();
    for _ in 0..40 {
        if held(&mut t) == first {
            break;
        }
        key(&mut t, "ArrowDown", json!({}));
    }
    assert_eq!(held(&mut t), first);
    t.frames.record_paint();
    t.frame();
    let mut paint = t.frames.take_paint().unwrap();
    // Nobody draws this frame; egui wants to be told that its textures are not needed.
    paint.textures_delta.clear();
    let shown = |s: &egui::epaint::ClippedShape| s.shape.visual_bounding_rect().intersect(s.clip_rect);
    let tall = |s: &egui::epaint::ClippedShape| {
        matches!(s.shape, egui::Shape::Mesh(_)) && f64::from(s.shape.visual_bounding_rect().height()) > 1_100.0 * scale
    };
    let letters: Vec<usize> = (0..paint.shapes.len()).filter(|i| tall(&paint.shapes[*i])).collect();
    assert!(letters.len() > 2, "the letters of the text");
    for i in letters {
        let letter = shown(&paint.shapes[i]);
        let over = paint.shapes[i + 1..].iter().find(|s| {
            let both = shown(s).intersect(letter);
            matches!(&s.shape, egui::Shape::Rect(r) if r.fill.is_opaque()) && both.width() > 1.0 && both.height() > 1.0
        });
        assert!(over.is_none(), "{:?} lies over the letter at {letter:?}", over.map(|s| &s.shape));
    }
}

/// Show Kerning Groups opens the large view of the group of the glyph, with the list of the groups beside it.
#[test]
fn the_groups_open_from_the_pair() {
    let mut t = grouped();
    press(&mut t, "Show Kerning Groups");
    t.frames(4);
    assert!(found(&mut t, "Find group or glyph").is_some());
    assert!(found(&mut t, "Group name").is_some() && found(&mut t, "Accented forms with base").is_some());
}
