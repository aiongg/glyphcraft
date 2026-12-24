//! The panel Checks and the sign at the held letter, as a person uses them.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::Duration;

use craft::host::{Host, Picked, ScriptedFiles};
use egui::{Rect, pos2};
use glyphcraft_model::{Path, Shape};
use serde_json::{Value, json};

use super::clear_of;
use super::found::large;
use crate::app::APP;
use crate::places::testing::{found, go, hover, press, rect, started, steps, written};
use crate::shell::dock::PanelId;
use crate::shell::font_info_tabs::{EntryKey, EntryKind};
use crate::testing::TestApp;

/// A path that is open is left out of the files.
const FAULT: &str = "Open paths";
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

/// The buttons called just `name`, with the places they stand at.
fn buttons(t: &mut TestApp, name: &str) -> Vec<(Value, Rect)> {
    let all = t.ok("ui.elements", json!({"role": "button", "limit": 2000}));
    let at = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap() as f32;
    let place = |e: &Value| Rect::from_min_max(pos2(at(e, 0), at(e, 1)), pos2(at(e, 2), at(e, 3)));
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name);
    named.map(|e| (e.clone(), place(e))).collect()
}

fn click(t: &mut TestApp, (button, _): (Value, Rect)) {
    assert_eq!(button["enabled"], true, "{button}");
    t.ok("ui.click", json!({"element": button["id"]}));
    t.frames(4);
}

/// Presses the one of the three segments called `name`.
fn about(t: &mut TestApp, name: &str) {
    let (_, files) = buttons(t, "Files").remove(0);
    let beside = |at: &Rect| (at.top() - files.top()).abs() < 1.0;
    let segment = buttons(t, name).into_iter().find(|(_, at)| beside(at)).unwrap();
    click(t, segment);
}

/// Presses the icon `name` of the row `row`, which shows while the pointer is on it.
fn icon(t: &mut TestApp, row: &str, name: &str) {
    let row = rect(t, row);
    hover(t, row.center());
    t.frames(2);
    let icon = buttons(t, name).into_iter().find(|(_, at)| row.contains(at.center())).unwrap();
    click(t, icon);
}

/// Whether Fix All in the bottom row can be pressed.
fn fix_all(t: &mut TestApp) -> bool {
    buttons(t, "Fix All").iter().any(|(button, _)| button["enabled"] == true)
}

/// Whether the row `row` shows, with the number `count`.
fn counts(t: &mut TestApp, row: &str, count: usize) -> bool {
    found(t, row).is_some_and(|at| written(t, at).contains(&count.to_string()))
}

fn held(t: &TestApp) -> Arc<str> {
    Arc::clone(&t.app.places.as_ref().unwrap().first.focus.glyph)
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
    press(&mut t, "Check Again");
    assert!(wait(&mut t, |t| found(t, "Checks: Faults: ").is_some()), "the font and its files were looked at");
    assert!(found(&mut t, FAULT).is_some());
    t.frames(20);
    assert!(!fix_all(&mut t), "Fix All is not tried");
    // Another font, and nothing begins by itself again.
    t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["o"], "value": 700}}));
    t.frames(10);
    assert!(found(&mut t, "Checks: Not checked yet").is_some());
}

#[test]
fn a_fault_shows_its_glyphs_leads_there_and_is_repaired_in_one_step() {
    let mut t = faulty(&["n", "o"], "h");
    open(&mut t);
    // One in each letter and weight.
    assert!(wait(&mut t, |t| counts(t, FAULT, 4)));
    press(&mut t, FAULT);
    let row = rect(&mut t, FAULT);
    let under = |at: &Rect| at.top() >= row.bottom() - 1.0 && at.top() < row.bottom() + row.height() && row.x_range().contains(at.center().x);
    let glyph = buttons(&mut t, "o").into_iter().find(|(_, at)| under(at)).unwrap();
    click(&mut t, glyph);
    assert_eq!(&*held(&t), "o", "a press on the glyph holds it");
    let before = steps(&t);
    icon(&mut t, FAULT, "Fix");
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
    assert!(wait(&mut t, fix_all));
    assert!(found(&mut t, "Faults: 2").is_some(), "the sign has the number of the list");
    let before = steps(&t);
    press(&mut t, "Fix All");
    assert_eq!(steps(&t), before + 1);
    let shapes = |t: &TestApp| t.app.session.font().unwrap().glyph("o").unwrap().layers.iter().map(|l| l.shapes.len()).max();
    assert_eq!(shapes(&t), Some(2), "nothing melted");
    assert!(!fix_all(&mut t), "off until the font was looked at again, and where nothing can be repaired");
    assert!(wait(&mut t, |t| found(t, "Faults: ").is_none()));
}

/// A new font has the alphabet, most of it not drawn: one row that leads to those letters.
#[test]
fn letters_without_a_drawing_are_one_row_and_no_fault() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n", "tool": "select"}));
    open(&mut t);
    let count = crate::places::release::letters::empty(&t.app.session).len();
    assert!(count > 1);
    assert!(wait(&mut t, |t| counts(t, "Empty glyphs", count)));
    assert_eq!(buttons(&mut t, "Empty glyphs").len(), 1);
    press(&mut t, "Empty glyphs");
    t.frames(3);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "glyphs");
}

/// Under Glyph the buttons of a row are about the held glyph alone; under Font about all of its kind.
#[test]
fn a_fault_is_ignored_in_one_glyph_or_in_all_and_comes_back_with_the_ignored() {
    let mut t = faulty(&["n", "o"], "n");
    open(&mut t);
    assert!(wait(&mut t, |t| counts(t, FAULT, 4)));
    about(&mut t, "Glyph");
    assert!(counts(&mut t, FAULT, 2));
    icon(&mut t, FAULT, "Ignore");
    assert!(wait(&mut t, |t| found(t, FAULT).is_none()));
    about(&mut t, "Font");
    assert!(counts(&mut t, FAULT, 2), "that of o stays");
    icon(&mut t, FAULT, "Ignore");
    assert!(wait(&mut t, |t| found(t, FAULT).is_none()));

    // The dots at the tab of this panel stand over its segments.
    let (_, files) = buttons(&mut t, "Files").remove(0);
    let over = |at: &Rect| at.top() < files.top() && at.left() < files.right() + 40.0 && at.right() > files.left();
    let dots = buttons(&mut t, "Panel Menu").into_iter().filter(|(_, at)| over(at)).max_by(|a, b| a.1.top().total_cmp(&b.1.top()));
    click(&mut t, dots.unwrap());
    press(&mut t, "Show Ignored");
    assert!(wait(&mut t, |t| found(t, FAULT).is_some()));
    icon(&mut t, FAULT, "Stop Ignoring");
    assert!(wait(&mut t, |t| counts(t, FAULT, 4)));
}

#[test]
fn the_sign_at_the_held_letter_counts_its_faults_and_opens_the_list() {
    let mut t = faulty(&["n"], "n");
    assert!(wait(&mut t, |t| found(t, "Faults: ").is_some()));
    press(&mut t, "Faults: ");
    assert!(t.app.places.as_ref().unwrap().dock.is_open(PanelId::Own("edit.checks")));
    assert!(wait(&mut t, |t| found(t, FAULT).is_some()));
    // The list is about the held letter: h has no such fault.
    go(&mut t, json!({"place": "edit", "glyph": "h"}));
    assert!(found(&mut t, FAULT).is_none());
    about(&mut t, "Font");
    assert!(wait(&mut t, |t| counts(t, FAULT, 2)));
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
fn what_makes_no_file_wrong_shows_but_has_no_sign_and_no_part_in_fix_all() {
    let mut t = untidy(&["n"], "n");
    open(&mut t);
    assert!(wait(&mut t, |t| counts(t, DETAIL, 2)));
    assert!(found(&mut t, "Faults: ").is_none(), "no sign at the letter");
    t.frames(20);
    assert!(!fix_all(&mut t), "although the point could be taken out");
}

#[test]
fn the_report_is_saved_as_what_its_name_ends_in() {
    let mut t = faulty(&["n"], "n");
    let path = std::env::temp_dir().join(format!("glyphcraft-checks-{}.txt", std::process::id()));
    t.app.host =
        Arc::new(Host::builder(APP).files(Arc::new(ScriptedFiles::answering([Picked::Saved { path: path.clone(), file_type: None }]))).build());
    go(&mut t, json!({"place": "release", "page": "checks"}));
    assert!(wait(&mut t, |t| found(t, FAULT).is_some()));
    press(&mut t, "Panel Menu");
    press(&mut t, "Save Report");
    assert!(wait(&mut t, |_| path.exists()));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("check.outlines.openPath"), "{text}");
    let _ = std::fs::remove_file(&path);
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
    assert!(wait(&mut t, |t| found(t, "Missing glyphs in features").is_some()));
    press(&mut t, "Missing glyphs in features");
    t.frames(8);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "features");
    let view = &t.app.view.font_info.features;
    assert_eq!(view.selected, [key(&t, "ss02")]);
    assert!(view.jump.is_none(), "the code showed and took the place");
}

#[test]
fn a_mark_the_features_leave_apart_is_a_row() {
    let mut t = started();
    let run = |t: &mut TestApp, command: &str, params: Value| {
        t.ok("engine.execute", json!({"command": command, "params": params}));
    };
    run(&mut t, "glyph.addGlyphs", json!({"text": "acutecomb"}));
    for layer in crate::places::testing::masters(&t.app.session) {
        run(&mut t, "path.addRectangle", json!({"glyph": "acutecomb", "layer": layer, "x": 60, "y": 540, "width": 80, "height": 80}));
        for (glyph, name) in [("acutecomb", "_top"), ("n", "top")] {
            run(&mut t, "anchor.add", json!({"glyph": glyph, "layer": layer, "name": name, "x": 100, "y": 500}));
        }
    }
    assert!(super::unattached::unattached(&mut t.app.session).is_empty());
    // Written by hand, for another glyph: n is left out.
    let code = "markClass acutecomb <anchor 100 500> @TOP;\npos base o <anchor 200 500> mark @TOP;";
    run(&mut t, "font.features.addFeature", json!({"tag": "mark", "code": code}));
    let found = super::unattached::unattached(&mut t.app.session);
    assert_eq!(found.iter().map(|(base, mark)| (&**base, &**mark)).collect::<Vec<_>>(), [("n", "acutecomb")]);
}
