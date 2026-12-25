//! What ends in "…" outside the menu bar (`rows_tests`): the buttons of every place and panel, the rows of the menus those
//! open, and the context menu of the canvas. Each opens something or says why it can't.
//!
//! A menu whose opener does not say that it opens one (no `expanded` in `ui.elements`) is not gone through.

use std::sync::Arc;

use craft::host::{Host, ScriptedFiles};
use egui::{Key, Modifiers};
use serde_json::{Value, json};

use super::rows_tests::{Held, SETTLE, WINDOWS, holding, lacks};
use crate::app::APP;
use crate::dialogs::closing_tests::{app, openings};
use crate::places::testing::{go, said, steps, window};
use crate::places::{PLACES, panels_tests};
use crate::shell::dock::PanelId;
use crate::testing::TestApp;
use craft::ui::testing::input::key_press;

/// Where one looks: a place, or a panel beside a letter in Edit.
#[derive(Clone, Copy, Debug)]
enum At {
    Place(&'static str),
    Panel(PanelId),
}

impl At {
    fn window(self) -> TestApp {
        let mut t = match self {
            At::Place(id) => {
                let mut t = window();
                go(&mut t, json!({"place": id, "glyph": "n"}));
                t
            }
            At::Panel(panel) => {
                let mut t = edit();
                panels_tests::open(&mut t, panel);
                t
            }
        };
        t.app.host = Arc::new(Host::builder(APP).files(Arc::new(ScriptedFiles::held())).build());
        t
    }
}

/// Edit over a font that has something for every panel.
fn edit() -> TestApp {
    let mut t = app(None, true);
    go(&mut t, json!({"place": "edit", "glyph": "A"}));
    t
}

/// A control by its role and name.
type Control = (String, String);

fn control(e: &Value) -> Control {
    let text = |key: &str| e[key].as_str().unwrap_or_default().to_string();
    (text("role"), text("label"))
}

/// The controls one can press.
fn controls(t: &mut TestApp) -> Vec<Value> {
    let all = t.ok("ui.elements", json!({"limit": 2000}))["elements"].as_array().cloned().unwrap();
    let presses = |role: &str| role.ends_with("utton") || role.starts_with("menuItem");
    all.into_iter().filter(|e| e["visible"] == true && e["enabled"] == true && e["role"].as_str().is_some_and(presses)).collect()
}

fn dotted(t: &mut TestApp) -> Vec<Control> {
    let mut found: Vec<Control> = controls(t).iter().map(control).filter(|(_, name)| name.ends_with('…')).collect();
    found.sort();
    found.dedup();
    found
}

/// What tells whether something opened: every element with its state, and the open dialogs.
fn sight(t: &mut TestApp) -> (Vec<Value>, usize) {
    let mut all = t.ok("ui.elements", json!({"limit": 2000}))["elements"].as_array().cloned().unwrap();
    for e in &mut all {
        if let Some(e) = e.as_object_mut() {
            e.remove("id");
            e.remove("rect");
        }
    }
    (all, openings(t).len())
}

fn press(t: &mut TestApp, what: &Control) -> bool {
    let Some(id) = controls(t).iter().find(|e| control(e) == *what).map(|e| e["id"].clone()) else { return false };
    let pressed = t.call("ui.click", json!({ "element": id }))["ok"] == true;
    t.frames(SETTLE);
    pressed
}

/// How many dialogs stand on the screen: a place shows some by itself, as Add Glyphs, which [`openings`] does not know.
fn dialogs_shown(t: &mut TestApp) -> usize {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().filter(|e| e["role"] == "dialog" || e["role"] == "alertDialog").count()
}

/// What pressing `what` does wrong.
fn leads_nowhere(t: &mut TestApp, what: &Control) -> Option<String> {
    t.app.status.clear();
    let (before, dialogs, shown, done) = (sight(t), openings(t), dialogs_shown(t), steps(t));
    if !press(t, what) {
        return Some("cannot be pressed".to_string());
    }
    let said = said(t);
    let words = format!("{} {said}", t.app.status);
    // What a command answers with may lead on: a new font to Glyphs, and there to a dialog.
    if openings(t) == dialogs {
        t.frames(SETTLE);
    }
    // A dialog asks for its folder itself, without `picks`.
    let opened = openings(t) != dialogs
        || dialogs_shown(t) > shown
        || t.app.picks.waiting()
        || t.app.host.files().pending_pick().is_some();
    if lacks(&words) {
        Some(format!("lacks a parameter: {words}"))
    } else if opened {
        None
    } else if t.app.session.active().is_some_and(|d| d.history.undo.len() != done) {
        Some("does its work without asking".to_string())
    } else if sight(t) == before && t.app.status.is_empty() {
        Some("opens nothing and says nothing".to_string())
    } else {
        None
    }
}

/// What is wrong at `at`, and how many controls were pressed.
fn faults(at: At) -> (Vec<String>, usize) {
    // Edit's own controls show beside every panel; they are gone through once, for Edit.
    let edit: Vec<Control> = match at {
        At::Place(_) => Vec::new(),
        At::Panel(_) => controls(&mut edit()).iter().map(control).collect(),
    };
    let mut t = at.window();
    let mut found: Vec<(Option<Control>, Control)> =
        dotted(&mut t).into_iter().filter(|what| !edit.contains(what)).map(|what| (None, what)).collect();
    let mut openers: Vec<Control> = controls(&mut t).iter().filter(|e| e["expanded"] == false).map(control).collect();
    openers.retain(|opener| !edit.contains(opener));
    openers.sort();
    openers.dedup();
    let before = sight(&mut t);
    for opener in openers.into_iter().filter(|(_, name)| !name.ends_with('…')) {
        press(&mut t, &opener);
        let rows = dotted(&mut t).into_iter().filter(|(role, _)| role.starts_with("menuItem"));
        found.extend(rows.map(|row| (Some(opener.clone()), row)));
        t.frame_with(vec![key_press(Key::Escape, Modifiers::NONE)]);
        t.frames(SETTLE);
        if sight(&mut t) != before {
            t = at.window();
        }
    }
    let pressed = found.len();
    let mut faults = Vec::new();
    for (opener, what) in found {
        let mut t = at.window();
        if let Some(opener) = &opener {
            press(&mut t, opener);
        }
        if let Some(wrong) = leads_nowhere(&mut t, &what) {
            let from = opener.map(|(_, name)| format!("{name} > ")).unwrap_or_default();
            faults.push(format!("{at:?}: {from}{} {wrong}", what.1));
        }
    }
    (faults, pressed)
}

#[test]
fn what_ends_in_dots_in_places_and_panels_opens_something_or_says_why_it_cannot() {
    let places = PLACES.iter().map(|place| At::Place(place.id));
    let panels = PanelId::ALL.iter().copied().filter(|panel| *panel != PanelId::Document).map(At::Panel);
    let all: Vec<At> = places.chain(panels).collect();
    let (lists, pressed): (Vec<Vec<String>>, Vec<usize>) = std::thread::scope(|scope| {
        let queues = (0..2 * WINDOWS).map(|part| all.iter().copied().skip(part).step_by(2 * WINDOWS));
        let running: Vec<_> = queues.map(|queue| scope.spawn(move || queue.map(faults).collect::<Vec<_>>())).collect();
        running.into_iter().flat_map(|queue| queue.join().unwrap()).unzip()
    });
    let mut faults = lists.concat();
    faults.sort();
    assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
    // Fewer would mean that the walk no longer finds the controls.
    assert!(pressed.iter().sum::<usize>() > 15, "{pressed:?}");
}

#[test]
fn a_row_with_dots_in_the_context_menu_opens_something_or_says_why_it_cannot() {
    // On n: a corner, its left side, the empty middle, and nothing at all; an anchor and a guide added to it.
    let spots = [(50, 0), (50, 250), (250, 250), (900, 700), (200, 600), (700, 100)];
    let mut faults = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for held in [Held::Panels, Held::Letter] {
        for (x, y) in spots {
            let open = || {
                let mut t = holding(held);
                t.ok("engine.execute", json!({"command": "anchor.add", "params": {"glyph": "n", "name": "top", "x": 200, "y": 600}}));
                t.ok("engine.execute", json!({"command": "guide.add", "params": {"glyph": "n", "x": 700, "y": 0, "angle": 90}}));
                let menu = t.ok("ui.contextMenu.list", json!({ "x": x, "y": y }));
                (t, menu)
            };
            let (_, menu) = open();
            let sections = menu["sections"].as_array().cloned().unwrap_or_default();
            let items = sections.iter().flat_map(|s| s["items"].as_array().cloned().unwrap_or_default());
            let rows = items.filter(|i| i["enabled"] == true && i["label"].as_str().is_some_and(|l| l.ends_with('…')));
            for item in rows.filter(|i| i["choices"].is_null()) {
                // The same row does the same at every spot.
                if !seen.insert((format!("{held:?}"), item["command"].to_string())) {
                    continue;
                }
                let (mut t, _) = open();
                t.app.status.clear();
                let (dialogs, place) = (openings(&t), t.app.places.as_ref().map(|p| p.first.place));
                let reply = t.call("ui.contextMenu.invoke", json!({"command": item["command"]}));
                t.frames(SETTLE);
                let error = reply["error"].as_str().unwrap_or_default().to_string();
                let words = format!("{error} {}", t.app.status);
                let opened = openings(&t) != dialogs
                    || t.app.picks.waiting()
                    || reply["result"]["picker"] == true
                    || t.app.places.as_ref().map(|p| p.first.place) != place;
                if lacks(&words) || (!opened && words.trim().is_empty()) {
                    faults.push(format!("{held:?} at {x}, {y}: {} ({}) {words}", item["label"], item["command"]));
                }
            }
        }
    }
    assert!(seen.len() >= 2, "{seen:?}");
    assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
}
