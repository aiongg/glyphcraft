//! The panel Checks and the sign at the held letter, as a person uses them.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::Duration;

use craft::behavior::dock::PanelState;
use egui::{Rect, pos2};
use glyphcraft_model::{Path, Shape};
use serde_json::json;

use crate::places::testing::{element, found, go, press, rect, started, steps};
use crate::shell::dock::PanelId;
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
    press(&mut t, &format!("Fix 4, {FAULT}"));
    assert!(closed(&t, "n") && closed(&t, "o"));
    assert_eq!(steps(&t), before + 1);
    assert!(wait(&mut t, |t| found(t, FAULT).is_none()), "what is repaired leaves the list");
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
    let _ = element(&mut t, "Letter");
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
