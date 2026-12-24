#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::dock::PanelState;
use serde_json::{Value, json};

use super::*;
use crate::places::testing::{go, key, started};
use crate::testing::TestApp;

fn state(t: &TestApp, panel: PanelId) -> PanelState {
    t.app.view.workspace.layout().panel_state(&panel)
}

fn toggle(t: &mut TestApp, panel: &str) {
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": panel}}));
    t.frames(3);
}

fn edit() -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t
}

/// Every id names one panel, begins with `edit.`, and an old panel goes to one panel only.
#[test]
fn the_list_of_panels_is_sound() {
    for def in PANELS {
        assert!(def.id.starts_with("edit."), "{}", def.id);
        assert_eq!(PanelId::from_id(def.id), Some(def.panel()));
        assert_eq!(PANELS.iter().filter(|other| other.id == def.id).count(), 1, "{}", def.id);
        assert!(crate::icons::boxed_id(def.icon) != crate::icons::boxed_id("close"), "{}", def.id);
    }
    for old in PanelId::ALL {
        let goes = PANELS.iter().filter(|def| def.old().contains(old) || def.replaces.contains(old)).count();
        assert!(goes <= 1, "{old:?} goes to {goes} panels");
    }
    assert!(panels::default_workspace().validate().is_ok());
}

#[test]
fn a_panel_opened_in_another_place_opens_edit_with_it() {
    let mut t = started();
    toggle(&mut t, "edit.history");
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "edit");
    assert_eq!(state(&t, PanelId::Own("edit.history")), PanelState::Front);
    toggle(&mut t, "edit.history");
    assert_eq!(state(&t, PanelId::Own("edit.history")), PanelState::Hidden);
    go(&mut t, json!({"place": "space"}));
    assert_eq!(state(&t, panels::LETTERS), PanelState::Hidden, "the panels are Edit's");
}

/// Kern brings Pairs in front of Letters and takes it back; whoever goes back to Letters while Kern is on keeps them.
#[test]
fn pairs_follow_the_kern_tool_unless_the_person_put_them_behind() {
    let mut t = edit();
    assert_eq!(state(&t, panels::LETTERS), PanelState::Front);
    key(&mut t, "K", json!({}));
    t.frames(2);
    assert_eq!(state(&t, panels::PAIRS), PanelState::Front);
    key(&mut t, "V", json!({}));
    t.frames(2);
    assert_eq!(state(&t, panels::LETTERS), PanelState::Front);

    let mut dock = Dock::default();
    let mut workspace = panels::default_workspace();
    dock.follow(&mut workspace, "kern");
    activate(&mut workspace, panels::LETTERS);
    dock.picked(panels::LETTERS);
    dock.follow(&mut workspace, "select");
    dock.follow(&mut workspace, "kern");
    assert_eq!(in_front_of(&workspace, panels::PAIRS), Some(panels::LETTERS));
}

#[test]
fn an_old_panel_opens_as_the_one_that_took_its_place() {
    let mut t = edit();
    toggle(&mut t, "kerningWindow");
    assert_eq!(state(&t, PanelId::KerningWindow), PanelState::Hidden);
    assert_eq!(state(&t, panels::PAIRS), PanelState::Front);
    toggle(&mut t, "textPreview");
    assert_eq!(state(&t, PanelId::Own("edit.preview")), PanelState::Front);
    assert!(t.app.view.panel_shows(PanelId::TextPreview), "its view model follows the font");
}

/// An arrangement of another version: a panel this one does not know is left out, the others stay.
#[test]
fn kept_panels_survive_a_panel_that_is_gone() {
    let mut dock = Dock::default();
    assert_eq!(dock.stored(), None);
    dock.weights = false;
    let mut kept = dock.stored().unwrap();
    let text = kept["workspace"].to_string().replace("edit.pairs", "edit.gone");
    kept["workspace"] = serde_json::from_str::<Value>(&text).unwrap();
    dock.take(Some(&kept));
    assert!(!dock.weights);
    assert!(dock.workspace().layout().contains(&panels::LETTERS));
    assert!(dock.workspace().validate().is_ok());
    dock.take(Some(&json!({"workspace": 7})));
    assert_eq!(*dock.workspace(), panels::default_workspace());
}

#[test]
fn hiding_the_panels_leaves_the_canvas_and_the_tools_in_the_row() {
    let mut t = edit();
    assert!(t.app.view.lent.rail.is_some());
    key(&mut t, "Backslash", json!({}));
    t.frames(2);
    assert!(t.app.view.lent.rail.is_none());
    key(&mut t, "Backslash", json!({}));
    t.frames(2);
    assert!(t.app.view.lent.rail.is_some());
}
