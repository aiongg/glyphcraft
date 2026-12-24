//! No menu row leads nowhere: one with "…" opens a dialog, a window, a file window or a place, or says why it can't, and
//! nothing a person presses answers with a parameter it should have asked for.

use std::path::Path;
use std::sync::Arc;

use craft::behavior::dock::PanelState;
use craft::host::{Host, ScriptedFiles};
use craft::ui::runtime::commands::CommandRef;
use serde_json::{Value, json};

use crate::app::{APP, Msg, ViewMsg, files, menu_alternates};
use crate::dialogs::closing_tests::shows;
use crate::places::edit::frame::panels::PANELS;
use crate::places::testing::{font, go, steps, window};
use crate::shell::dock::PanelId;
use crate::testing::TestApp;

/// Frames in which an opened dialog shows.
pub(super) const SETTLE: usize = 4;
/// Windows that work through the rows side by side, for each state.
pub(super) const WINDOWS: usize = 4;

/// What the person has open and holds.
#[derive(Clone, Copy, Debug)]
pub(super) enum Held {
    /// The window with panels, at one letter.
    Panels,
    /// Edit, at one letter.
    Letter,
    /// Kern, at one pair.
    Pair,
}

pub(super) fn holding(held: Held) -> TestApp {
    let mut t = match held {
        Held::Panels => TestApp::with(font()),
        Held::Letter | Held::Pair => window(),
    };
    match held {
        Held::Panels => {
            t.app.sent.push(Msg::View(ViewMsg::SelectGlyph("n".into())));
            t.frames(2);
        }
        Held::Letter => go(&mut t, json!({"place": "edit", "glyph": "n"})),
        Held::Pair => go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]})),
    }
    t.app.host = Arc::new(Host::builder(APP).files(Arc::new(ScriptedFiles::held())).build());
    // An empty clipboard: without a reader a paste waits for the window, which there is none of here.
    t.app.clipboard_reader = Some(|| Ok(None));
    t
}

/// The rows of the menu bar one can choose. Those of Help open pages in the browser, and one opens a folder.
fn rows(t: &mut TestApp) -> Vec<Value> {
    let menus = t.ok("ui.menu.list", json!({}));
    let menus = menus.as_array().unwrap().iter().filter(|menu| menu["title"] != "Help");
    let items = menus.flat_map(|menu| menu["items"].as_array().unwrap().clone());
    items.filter(|item| item["enabled"] == true && item["command"] != "script.openScriptsFolder").collect()
}

pub(super) fn lacks(error: &str) -> bool {
    error.contains("` is required")
}

/// What the row `item` does wrong. A window in which something opened is not used again.
fn leads_nowhere(t: &mut TestApp, item: &Value) -> (Option<String>, bool) {
    // The place that shows, Search, and the panels in front or open beside their icon.
    let place = |t: &TestApp| {
        let layout = t.app.view.workspace.layout();
        let all = PanelId::ALL.iter().copied().chain(PANELS.iter().map(|def| def.panel()));
        let front: Vec<PanelId> = all.filter(|p| layout.panel_state(p) == PanelState::Front).collect();
        (t.app.places.as_ref().map(|p| (p.first.place, p.search.open, p.dock.beside_its_icon())), front)
    };
    let (before, done) = (place(t), steps(t));
    t.app.status.clear();
    let mut params = json!({"command": item["command"]});
    if !item["params"].is_null() {
        params["params"] = item["params"].clone();
    }
    let reply = t.call("ui.menu.invoke", params);
    t.frames(SETTLE);
    let error = reply["error"].as_str().unwrap_or_default();
    let opened = shows(t) || t.app.picks.waiting() || reply["result"]["picker"] == true || place(t) != before;
    let wrong = if lacks(error) || lacks(&t.app.status) {
        Some(format!("lacks a parameter: {error}{}", t.app.status))
    } else if opened {
        None
    } else if t.app.session.active().is_some_and(|d| d.history.undo.len() != done) {
        Some("does its work without asking".to_string())
    } else if error.is_empty() && t.app.status.is_empty() {
        Some("opens nothing and says nothing".to_string())
    } else {
        None
    };
    (wrong, opened)
}

#[test]
fn a_row_with_dots_opens_something_or_says_why_it_cannot() {
    let faults: Vec<String> = std::thread::scope(|scope| {
        let work = |held: Held, part: usize| {
            move || {
                let mut t = holding(held);
                let rows: Vec<Value> = rows(&mut t).into_iter().filter(|i| i["label"].as_str().is_some_and(|l| l.ends_with('…'))).collect();
                assert!(rows.len() > 30, "{held:?}: {} rows", rows.len());
                let mut faults = Vec::new();
                for item in rows.iter().skip(part).step_by(WINDOWS) {
                    let (wrong, opened) = leads_nowhere(&mut t, item);
                    faults.extend(wrong.map(|wrong| format!("{held:?}: {} ({}) {wrong}", item["label"], item["command"])));
                    if opened {
                        t = holding(held);
                    }
                }
                faults
            }
        };
        let parts = [Held::Panels, Held::Letter].into_iter().flat_map(|held| (0..WINDOWS).map(move |part| (held, part)));
        let running: Vec<_> = parts.map(|(held, part)| scope.spawn(work(held, part))).collect();
        running.into_iter().flat_map(|window| window.join().unwrap()).collect()
    });
    assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
}

/// What `command` says it lacks when a person fires it.
fn asks_for(t: &mut TestApp, command: CommandRef) -> Option<String> {
    t.app.session = font();
    let error = match t.app.fired(command) {
        Err(error) => Some(error),
        Ok(None) => None,
        Ok(Some(Msg::Run(command))) if files::asks(&t.app.session, &command) => None,
        Ok(Some(Msg::Run(command))) => t.app.session.execute(&command.id, &command.params).err().map(|error| error.to_string()),
        Ok(Some(msg)) => t.app.run_now(msg, true).err(),
    };
    t.app.sent.clear();
    error.filter(|error| lacks(error))
}

/// The commands a click in the window fires without parameters, read from the source.
fn fired_alone(dir: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            fired_alone(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") && !path.to_string_lossy().contains("test") {
            let source = std::fs::read_to_string(&path).unwrap();
            let shipped = source.split("#[cfg(test)]\nmod ").next().unwrap_or_default().to_string();
            for line in shipped.lines().filter(|line| line.contains("fire(")) {
                found.extend(line.split("CommandRef::new(\"").skip(1).filter_map(|rest| rest.split('"').next()).map(str::to_string));
            }
        }
    }
}

#[test]
fn nothing_a_person_presses_answers_with_a_missing_parameter() {
    let mut buttons = Vec::new();
    fired_alone(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut buttons);
    assert!(buttons.len() > 10, "{buttons:?}");
    buttons.extend(menu_alternates::DIALOG_ROWS.iter().map(|(command, _)| (*command).to_string()));
    buttons.sort();
    buttons.dedup();
    let mut faults = Vec::new();
    for held in [Held::Panels, Held::Letter, Held::Pair] {
        let mut t = holding(held);
        let rows = rows(&mut t).into_iter().map(|item| CommandRef::with_params(item["command"].as_str().unwrap(), item["params"].clone()));
        for command in rows.chain(buttons.iter().map(|id| CommandRef::new(id.as_str()))) {
            let id = command.id.clone();
            faults.extend(asks_for(&mut t, command).map(|lack| format!("{held:?}: {id}: {lack}")));
        }
    }
    assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
}
