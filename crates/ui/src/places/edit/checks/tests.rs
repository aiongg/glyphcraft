//! The panel Checks and the sign at the held letter, as a person uses them.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::Duration;

use craft::behavior::dock::PanelState;
use egui::{Rect, pos2};
use glyphcraft_model::{Path, Shape};
use serde_json::json;

use super::clear_of;
use super::found::large;
use crate::places::testing::{found, go, press, rect, started, steps};
use crate::shell::dock::PanelId;
use crate::shell::font_info_tabs::{EntryKey, EntryKind};
use crate::testing::TestApp;

/// A path that is open is left out of the files.
const FAULT: &str = "Open lines";
/// A point on another one changes nothing in them.
const DETAIL: &str = "Coincident points";

/// Edit at `held`, with an open path in each of `letters`, in every weight.
fn faulty(letters: &[&str], held: &str) -> TestApp {
    changed(letters, held, |path| path.closed = false)
}

/// Edit at `held`, with a point that lies on another one in each of `letters`, in every weight.
fn untidy(letters: &[&str], held: &str) -> TestApp {
    changed(letters, held, |path| {
        if let Some(first) = path.nodes.first().cloned() {
            path.nodes.insert(0, first);
        }
    })
}

fn changed(letters: &[&str], held: &str, change: impl Fn(&mut Path)) -> TestApp {
    let mut t = started();
    for name in letters {
        t.app
            .session
            .edit("another drawing", |font| {
                let mut glyph = font.glyph_mut(name)?;
                for layer in &mut glyph.layers {
                    if let Some(Shape::Path(path)) = layer.shapes.first_mut() {
                        change(path);
                    }
                }
                Ok(())
            })
            .unwrap();
    }
    go(&mut t, json!({"place": "edit", "glyph": held, "tool": "select"}));
    t
}

fn open(t: &mut TestApp) {
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.checks", "show": true}}));
    t.frames(3);
}

/// Runs frames until `done`, or for half a minute; the checks run on other threads.
fn wait(t: &mut TestApp, mut done: impl FnMut(&mut TestApp) -> bool) -> bool {
    for _ in 0..600 {
        if done(t) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
        t.frames(2);
    }
    false
}

fn closed(t: &TestApp, name: &str) -> bool {
    let layers = &t.app.session.font().unwrap().glyph(name).unwrap().layers;
    layers.iter().filter(|layer| layer.is_master_layer()).all(|layer| matches!(&layer.shapes[0], Shape::Path(path) if path.closed))
}

/// The button Fix all once it can be pressed: its number, and none when there is nothing to repair.
fn fix_all(t: &mut TestApp) -> Option<String> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let label = |e: &serde_json::Value| e["label"].as_str().filter(|label| label.starts_with("Fix all ")).map(str::to_string);
    all["elements"].as_array().unwrap().iter().find_map(label)
}

/// Where the picture of `name` stands under the first line that starts with `kind`.
fn picture(t: &mut TestApp, kind: &str, name: &str) -> (String, Rect) {
    let line = rect(t, kind);
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let mut found: Vec<(String, Rect)> = all["elements"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["label"].as_str().is_some_and(|label| label.starts_with(&format!("{name}: "))))
        .map(|e| {
            let at = |i: usize| e["rect"][i].as_f64().unwrap() as f32;
            (e["id"].as_str().unwrap().to_string(), Rect::from_min_max(pos2(at(0), at(1)), pos2(at(2), at(3))))
        })
        .filter(|(_, at)| at.top() >= line.bottom() - 1.0)
        .collect();
    found.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
    found.first().cloned().unwrap()
}

/// Nobody is made to wait for minutes, or to lose the window for want of memory, by going to Release. The held letter
/// goes on having its sign.
#[test]
fn a_large_font_is_checked_only_when_one_asks() {
    let mut t = faulty(&["n"], "n");
    assert!(!large(t.app.session.font().unwrap()));
    t.app
        .session
        .edit("very many glyphs", |font| {
            for i in 0..10_000 {
                font.add_glyph(&format!("many{i:05}"), vec![], 500.0)?;
            }
            Ok(())
        })
        .unwrap();
    assert!(large(t.app.session.font().unwrap()));
    assert!(wait(&mut t, |t| found(t, "Faults: ").is_some()), "the sign at the held letter");
    for page in ["checks", "files", "checks"] {
        go(&mut t, json!({"place": "release", "page": page}));
        t.frames(10);
        assert!(found(&mut t, "Checks: Not checked yet").is_some(), "{page}");
    }
    assert!(found(&mut t, FAULT).is_none());
    press(&mut t, "Check now");
    assert!(wait(&mut t, |t| found(t, "Checks: Faults: ").is_some()), "the font and its files were looked at");
    assert!(found(&mut t, FAULT).is_some());
    assert!(found(&mut t, "Check now").is_none());
    t.frames(20);
    assert_eq!(fix_all(&mut t), None, "Fix all is not tried");
    // Another font, and nothing begins by itself again.
    t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["o"], "value": 700}}));
    t.frames(10);
    assert!(found(&mut t, "Check now").is_some());
}

#[test]
fn a_fault_shows_with_its_letters_leads_there_and_is_repaired_in_one_step() {
    let mut t = faulty(&["n", "o"], "h");
    open(&mut t);
    // One in each letter and weight.
    assert!(wait(&mut t, |t| found(t, &format!("{FAULT}: 4")).is_some()));
    let (id, _) = picture(&mut t, FAULT, "o");
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
    let focus = |t: &TestApp| Arc::clone(&t.app.places.as_ref().unwrap().first.focus.glyph);
    assert_eq!(&*focus(&t), "o", "a press on the picture holds its letter");
    let before = steps(&t);
    press(&mut t, &format!("Fix, {FAULT}"));
    assert!(wait(&mut t, |t| closed(t, "n") && closed(t, "o")));
    assert_eq!(steps(&t), before + 1);
    assert!(wait(&mut t, |t| found(t, FAULT).is_none()), "what is repaired leaves the list");
}

/// An o whose hole is drawn the same way round as the shape around it, in both weights.
#[test]
fn fix_all_opens_a_hole_in_one_step_and_goes() {
    let mut t = started();
    t.app
        .session
        .edit("a hole", |font| {
            for layer in &mut font.glyph_mut("o")?.layers {
                let mut inner = layer.shapes[0].clone();
                if let Shape::Path(path) = &mut inner {
                    path.nodes.iter_mut().for_each(|node| (node.x, node.y) = (node.x * 0.5 + 125.0, node.y * 0.5 + 125.0));
                }
                layer.shapes.push(inner);
            }
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "edit", "glyph": "o", "tool": "select"}));
    open(&mut t);
    assert!(wait(&mut t, |t| fix_all(t).is_some()));
    assert_eq!(fix_all(&mut t).as_deref(), Some("Fix all 2"));
    assert!(found(&mut t, "Faults: 2").is_some(), "the sign has the number of the list");
    let before = steps(&t);
    press(&mut t, "Fix all 2");
    assert_eq!(steps(&t), before + 1);
    let shapes = |t: &TestApp| t.app.session.font().unwrap().glyph("o").unwrap().layers.iter().map(|l| l.shapes.len()).max();
    assert_eq!(shapes(&t), Some(2), "nothing melted");
    // Without a number it stays until the font is looked at again.
    assert!(wait(&mut t, |t| found(t, "Fix all").is_none()), "no button where nothing can be repaired");
    assert!(wait(&mut t, |t| found(t, "Faults: ").is_none()));
}

/// A new font has the alphabet, most of it not drawn: one gray line that leads to those letters.
#[test]
fn letters_without_a_drawing_are_one_line_and_no_fault() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n", "tool": "select"}));
    open(&mut t);
    let count = crate::places::release::letters::empty(&t.app.session).len();
    assert!(count > 1);
    assert!(wait(&mut t, |t| found(t, &format!("{count} glyphs are empty")).is_some()));
    assert!(found(&mut t, "Empty glyphs").is_none());
    press(&mut t, &format!("{count} glyphs are empty"));
    t.frames(3);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "glyphs");
}

#[test]
fn an_ignored_fault_leaves_the_list_and_comes_back_with_the_ignored() {
    let mut t = faulty(&["n"], "h");
    open(&mut t);
    assert!(wait(&mut t, |t| found(t, &format!("{FAULT}: 2")).is_some()));
    t.ok("engine.execute", json!({"command": "audit.ignoreIssue", "params": {"check": "check.outlines.openPath", "glyph": "n"}}));
    assert!(wait(&mut t, |t| found(t, FAULT).is_none()));
    press(&mut t, "List of checks");
    press(&mut t, "Show ignored");
    assert!(wait(&mut t, |t| found(t, FAULT).is_some()));
    assert!(found(&mut t, &format!("{FAULT}: ")).is_none(), "it does not count");
}

#[test]
fn the_sign_at_the_held_letter_counts_its_faults_and_opens_the_list() {
    let mut t = faulty(&["n"], "n");
    assert!(wait(&mut t, |t| found(t, "Faults: ").is_some()));
    press(&mut t, "Faults: ");
    let state = t.app.view.workspace.layout().panel_state(&PanelId::Own("edit.checks"));
    assert_eq!(state, PanelState::Front);
    assert!(wait(&mut t, |t| found(t, FAULT).is_some()));
    // The list is about the held letter: h, which has no such fault, has none in it.
    go(&mut t, json!({"place": "edit", "glyph": "h"}));
    assert!(found(&mut t, FAULT).is_none());
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let here = |e: &serde_json::Value| e["label"] == "Glyph" && !e["role"].as_str().is_some_and(|role| role.starts_with("menuItem"));
    assert!(all["elements"].as_array().unwrap().iter().any(here), "the choice stays");
}

/// The sign at the held letter stands off the boxes of parts to draw: right of them, else left, else where it was.
#[test]
fn the_sign_at_the_held_letter_stands_off_the_boxes_of_parts_to_draw() {
    let room = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 300.0));
    let at = |left: f32, right: f32| Rect::from_min_max(pos2(left, 100.0), pos2(right, 130.0));
    // What is asked, the sign, the boxes, and where the sign begins.
    for (what, sign, boxes, left) in [
        ("no box", at(100.0, 140.0), vec![], 100.0),
        ("a box elsewhere", at(100.0, 140.0), vec![at(200.0, 230.0)], 100.0),
        ("a box under its left half", at(100.0, 140.0), vec![at(90.0, 120.0)], 124.0),
        ("two boxes, the second in the way", at(100.0, 140.0), vec![at(130.0, 170.0), at(90.0, 120.0)], 174.0),
        ("a box at the right end", at(350.0, 390.0), vec![at(340.0, 380.0)], 296.0),
        ("a box as wide as the room", at(100.0, 140.0), vec![at(0.0, 400.0)], 100.0),
    ] {
        let stands = clear_of(sign, &boxes, room);
        assert_eq!((stands.left(), stands.top(), stands.size()), (left, sign.top(), sign.size()), "{what}");
    }
}

#[test]
fn what_makes_no_file_wrong_has_no_sign_and_waits_in_a_folded_group() {
    let mut t = untidy(&["n"], "n");
    open(&mut t);
    assert!(wait(&mut t, |t| found(t, "Details").is_some()));
    assert!(found(&mut t, DETAIL).is_none(), "the group is folded");
    assert!(found(&mut t, "Faults: ").is_none(), "no sign at the letter");
    assert!(found(&mut t, "Fix all").is_none(), "and nothing for Fix all, although the point could be taken out");
    press(&mut t, "Details");
    assert!(wait(&mut t, |t| found(t, &format!("{DETAIL}: 2")).is_some()));
}

/// Features opens at the entry with the fault, though another one was chosen there last, and its code shows the place.
#[test]
fn a_missing_letter_in_the_code_leads_to_its_line() {
    let mut t = started();
    for (tag, code) in [("ss01", "sub n by o;"), ("ss02", "sub h by o;\nsub n by nope;")] {
        t.ok("engine.execute", json!({"command": "font.features.addFeature", "params": {"tag": tag, "code": code}}));
    }
    let index = |t: &TestApp, tag: &str| t.app.session.font().unwrap().features.features.iter().position(|e| e.name == tag).unwrap();
    let key = |t: &TestApp, tag: &str| EntryKey { kind: EntryKind::Feature, name: tag.into(), index: index(t, tag) };
    t.app.view.font_info.features.selected = vec![key(&t, "ss01")];
    go(&mut t, json!({"place": "edit", "glyph": "n", "tool": "select"}));
    open(&mut t);
    assert!(wait(&mut t, |t| found(t, "Feature code names a missing glyph").is_some()));
    press(&mut t, "Feature code names a missing glyph");
    t.frames(8);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "features");
    let view = &t.app.view.font_info.features;
    assert_eq!(view.selected, [key(&t, "ss02")]);
    assert!(view.jump.is_none(), "the code showed and took the place");
}
