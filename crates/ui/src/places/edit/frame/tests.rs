#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::dock::{DockPlacement, DockSide, PanelState, Target};
use serde_json::{Value, json};

use super::*;
use crate::places::testing::{chord, found, go, key, started};
use crate::testing::TestApp;
use crate::testing::native::NativeApp;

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

fn arrange(t: &mut TestApp, params: Value) {
    t.ok("engine.execute", json!({"command": "places.arrange", "params": params}));
    t.frames(3);
}

fn texts(t: &mut TestApp) -> Value {
    t.ok("ui.inspect", json!({}))["places"]["window"]["first"]["states"]["edit"]["texts"].clone()
}

/// Asks for a name as the menu row does, and answers with `name`.
fn save_as(t: &mut TestApp, name: &str) -> Value {
    arrange(t, json!({}));
    t.ok("ui.dialog.set", json!({"field": "saveAs", "value": name}));
    let reply = t.call("ui.dialog.confirm", json!({}));
    t.frames(3);
    reply
}

/// A workspace is the panels alone: the texts on the canvas and their undo stay when another one is taken.
#[test]
fn a_workspace_is_saved_taken_and_deleted_and_leaves_the_texts() {
    let mut t = edit();
    toggle(&mut t, "edit.history");
    toggle(&mut t, "edit.weights");
    let reply = save_as(&mut t, "Drawing");
    assert!(t.app.dialogs.open.is_none(), "{reply}");
    let row = |t: &mut TestApp| t.ok("ui.menu.list", json!({})).to_string().contains("Drawing");
    assert!(row(&mut t));

    t.ok("ui.menu.invoke", json!({"command": "view.resetWindow"}));
    t.frames(3);
    assert_eq!(state(&t, PanelId::Own("edit.history")), PanelState::Hidden);
    key(&mut t, "t", json!({}));
    t.ok("ui.text", json!({"text": "hoho"}));
    key(&mut t, "Escape", json!({}));
    t.frames(3);
    let written = texts(&mut t);
    assert!(written.to_string().contains("hoho"), "{written}");
    arrange(&mut t, json!({"name": "Drawing"}));
    assert_eq!(state(&t, PanelId::Own("edit.history")), PanelState::Front);
    assert!(!t.app.places.as_ref().unwrap().dock.weights);
    assert_eq!(texts(&mut t), written);
    chord(&mut t, "z");
    assert!(!texts(&mut t).to_string().contains("hoho"), "the typing is taken back after the change of workspace");

    arrange(&mut t, json!({"remove": "Drawing"}));
    assert!(!row(&mut t));
}

/// A name of nothing but spaces is refused, and the question stays.
#[test]
fn a_workspace_needs_a_name() {
    let mut t = edit();
    save_as(&mut t, "  ");
    assert!(t.app.dialogs.open.is_some());
    assert!(t.app.places.as_ref().unwrap().setups.named.is_empty());
}

/// Properties goes over to the column of the letters; both sides still show, and the canvas has the room between.
#[test]
fn a_panel_moves_to_the_other_side() {
    let mut t = edit();
    let to = Target::at(panels::LETTERS, DockPlacement::Split(DockSide::Center));
    t.app.view.workspace.apply(Action::move_panel(panels::PROPERTIES, to), false, |p| p.permissions()).unwrap();
    t.app.view_changed();
    t.frames(3);
    assert_eq!(in_front_of(&t.app.view.workspace, panels::LETTERS), Some(panels::PROPERTIES));
    assert_eq!(state(&t, panels::LAYERS), PanelState::Front);
    assert!(found(&mut t, "Keep a version").is_some());
}

/// The dock at the smallest usual window: every panel of the start shows, and the canvas keeps its least width.
#[test]
fn a_small_window_has_room_for_the_canvas() {
    let mut t = edit();
    t.frames.window(vec2(1180.0, 760.0));
    t.frames(3);
    assert!(t.app.view.canvas.rect.width() >= size::MIDDLE_MIN, "{:?}", t.app.view.canvas.rect);
    for panel in [panels::LETTERS, panels::PROPERTIES, panels::LAYERS] {
        assert_eq!(state(&t, panel), PanelState::Front);
    }
}

/// A floating panel is a window of the system; Close pressed in it closes the panel and not the font.
#[test]
fn close_in_a_floating_panel_closes_the_panel() {
    let mut t = NativeApp::places();
    t.ok("engine.execute", json!({"command": "places.go", "params": {"place": "edit"}}));
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.preview"}}));
    t.frames(4);
    let windows = t.windows();
    assert_eq!(windows.len(), 1);
    let mac = cfg!(target_os = "macos");
    let command = egui::Modifiers { alt: false, ctrl: !mac, shift: false, mac_cmd: mac, command: true };
    t.press(windows[0], egui::Key::W, command);
    assert!(t.windows().is_empty());
    assert_eq!(t.app.view.workspace.layout().panel_state(&PanelId::Own("edit.preview")), PanelState::Hidden);
    assert_eq!(t.app.session.documents().len(), 1);
}
