#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::dock::{DockPlacement, DockSide, PanelState, Target};
use serde_json::{Value, json};

use super::*;
use crate::places::testing::{chord, drag, found, go, hover, key, pick_row, press, rect, scroll_to, started, steps};
use crate::testing::TestApp;
use crate::testing::native::NativeApp;

fn state(t: &TestApp, panel: PanelId) -> PanelState {
    t.app.view.workspace.layout().panel_state(&panel)
}

/// Whether `panel` shows, in its place or beside the column of icons.
fn is_open(t: &TestApp, panel: &'static str) -> bool {
    t.app.places.as_ref().unwrap().dock.is_open(PanelId::Own(panel))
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

/// Every id names one panel, begins with `edit.`, and an old panel is replaced by one and shown by one at most.
#[test]
fn the_list_of_panels_is_sound() {
    for def in PANELS {
        assert!(def.id.starts_with("edit."), "{}", def.id);
        assert_eq!(PanelId::from_id(def.id), Some(def.panel()));
        assert_eq!(PANELS.iter().filter(|other| other.id == def.id).count(), 1, "{}", def.id);
        assert!(crate::icons::boxed_id(def.icon) != crate::icons::boxed_id("close"), "{}", def.id);
    }
    for old in PanelId::ALL {
        let replaced = PANELS.iter().filter(|def| def.replaces.contains(old)).count();
        let shown = PANELS.iter().filter(|def| def.old().contains(old)).count();
        assert!(replaced <= 1 && shown <= 1, "{old:?}: replaced by {replaced} panels, shown by {shown}");
    }
    assert!(panels::default_workspace().validate().is_ok());
}

/// An old panel that is replaced and stands nowhere as itself: what does all it did.
const DONE_BY: &[(PanelId, &str)] = &[
    (PanelId::Sidebar, "the place Glyphs: its sets; `edit.names`: the fields of a letter"),
    (PanelId::KerningPairsPreview, "Pairs: every pair with its value"),
    (PanelId::KerningGroupsEditor, "Pairs: the page of the groups"),
    (PanelId::GlyphMetrics, "Properties with the tool Space"),
    (PanelId::Stroke, "Properties: Stroke"),
    (PanelId::Attributes, "Properties: Fill, Stroke and Attributes of a path"),
    (PanelId::SmartComponent, "Properties: a smart component"),
    (PanelId::AnchorContext, "Properties: Context of an anchor"),
    (PanelId::Selections, "Properties: its menu"),
    (PanelId::ShapeOrder, "Layers: the shapes of the letter"),
    (PanelId::ReferenceFont, "Layers: what stands behind"),
    (PanelId::Measurements, "Properties: the master in use"),
    (PanelId::Transformations, "Transform: its three tabs"),
    (PanelId::FitCurve, "Properties: Curvature; Transform: Harmonize Curves"),
];

/// Whoever replaces a panel says where its work went, or shows it as it was under More.
#[test]
fn no_old_panel_is_replaced_without_its_work() {
    for old in PANELS.iter().flat_map(|def| def.replaces) {
        let whole = PANELS.iter().any(|def| def.old().contains(old));
        let done = DONE_BY.iter().any(|(panel, _)| panel == old);
        assert!(whole != done, "{old:?}: shown as it was: {whole}, done elsewhere: {done}");
    }
}

/// Whether Properties has a section with this head.
fn section(t: &mut TestApp, head: &str) -> bool {
    let at = t.app.view.workspace.layout().panel_state(&panels::PROPERTIES);
    assert_eq!(at, PanelState::Front);
    found(t, head).is_some()
}

/// What the old panels set of a stroke, an anchor and a path with colors is there while such a thing is selected.
#[test]
fn properties_has_the_sections_of_what_is_selected() {
    let mut t = edit();
    let run = |t: &mut TestApp, id: &str, params: Value| {
        t.ok("engine.execute", json!({"command": id, "params": params}));
        t.frames(4);
    };
    let light = t.app.session.font().unwrap().masters[0].id.clone();
    chord(&mut t, "a");
    t.frames(3);
    assert!(!section(&mut t, "Thickness") && !section(&mut t, "Context") && !section(&mut t, "Attributes"));
    run(&mut t, "path.setStroke", json!({"glyph": "n", "layer": light, "shapes": [0], "width": 40}));
    assert!(section(&mut t, "Thickness"));

    run(&mut t, "anchor.add", json!({"glyph": "n", "layer": light, "name": "*top", "x": 100, "y": 500}));
    t.app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Anchor("*top".into())]));
    t.frames(4);
    assert!(section(&mut t, "Context") && !section(&mut t, "Thickness"));

    run(&mut t, "layers.addBackupLayer", json!({"glyphs": ["n"], "master": light}));
    let copy = t.app.session.font().unwrap().glyph("n").unwrap().layers.iter().find(|l| !l.is_master_layer()).unwrap().id.clone();
    run(&mut t, "layer.convertToColor", json!({"glyph": "n", "layer": copy}));
    run(&mut t, "layers.select", json!({"glyphs": ["n"], "layer": copy}));
    // The path alone: with the anchor beside it several things are selected.
    t.app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Shape(0)]));
    t.frames(4);
    assert!(section(&mut t, "Attributes"));
}

/// What no new panel does yet opens as it was, filled, and from the command it always had.
#[test]
fn panels_without_a_successor_open_under_more() {
    let mut t = edit();
    for (old, new) in [
        ("preview", "edit.instances"),
        ("hintingWaterfall", "edit.hinting"),
        ("glyphSources", "edit.sources"),
        ("dimensions", "edit.dimensions"),
        ("selectionInfo", "edit.names"),
        ("pairsAndPhrases", "edit.pairLists"),
    ] {
        toggle(&mut t, old);
        assert_eq!(state(&t, PanelId::Own(new)), PanelState::Front, "{old}");
        assert!(t.app.view.panel_shows(PanelId::from_id(old).unwrap()), "{old}: its view model follows the font");
        toggle(&mut t, new);
        assert_eq!(state(&t, PanelId::Own(new)), PanelState::Hidden, "{new}");
    }
}

#[test]
fn a_panel_opened_in_another_place_opens_edit_with_it() {
    let mut t = started();
    toggle(&mut t, "edit.history");
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "edit");
    assert!(is_open(&t, "edit.history"));
    toggle(&mut t, "edit.history");
    assert!(!is_open(&t, "edit.history"));
    go(&mut t, json!({"place": "weights"}));
    assert_eq!(state(&t, panels::LETTERS), PanelState::Hidden, "the panels are Edit's");
}

/// The commands that opened the old panels of the kerning, with their shortcuts, bring the panel Kerning in front from any
/// place.
#[test]
fn the_kerning_commands_bring_the_panel_kerning_in_front() {
    let shows = |panel: PanelId| json!({"panel": panel.id(), "show": true});
    for (command, params, old) in [
        ("window.kerning", json!({}), PanelId::KerningWindow),
        ("window.kerningPairsPreview", json!({}), PanelId::KerningPairsPreview),
        ("dialog.kerningGroupsEditor", json!({"side": "right"}), PanelId::KerningGroupsEditor),
        ("window.togglePanel", shows(PanelId::KerningWindow), PanelId::KerningWindow),
    ] {
        let mut t = started();
        go(&mut t, json!({"place": "weights"}));
        for _ in 0..2 {
            t.ok("engine.execute", json!({"command": command, "params": params}));
            t.frames(3);
            assert_eq!(t.app.places.as_ref().unwrap().first.place, "edit", "{command}");
            assert_eq!(state(&t, panels::PAIRS), PanelState::Front, "{command}");
            assert_eq!(state(&t, old), PanelState::Hidden, "{command}");
        }
        assert!(!is_open(&t, panels::TABLE), "{command}");
    }
}

/// The kerning of text set from top to bottom is in the table alone, which opens from the menu of the panel Kerning and
/// keeps the panel as it is.
#[test]
fn the_kerning_table_opens_from_the_panel_kerning() {
    let mut t = edit();
    t.ok("engine.execute", json!({"command": "kerning.setPair", "params": {"left": "n", "right": "o", "value": -30, "direction": "vertical"}}));
    key(&mut t, "K", json!({}));
    t.frames(3);
    let names: Vec<String> = menu_rows(t.app.places.as_ref().unwrap()).into_iter().map(|row| row.label).collect();
    assert!(names.iter().any(|name| name == "Kerning") && !names.iter().any(|name| name == "Kerning Table"), "{names:?}");

    // Of the menus of the panels at the left, that of the upper one.
    let all = t.ok("ui.elements", json!({"limit": 2000}))["elements"].as_array().cloned().unwrap();
    let at = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap();
    let menus = all.iter().filter(|e| e["label"] == "Panel Menu" && e["rect"].is_array() && at(e, 0) < 400.0);
    let menu = menus.min_by(|a, b| at(a, 1).total_cmp(&at(b, 1))).unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": menu}));
    t.frames(4);
    press(&mut t, "Kerning Table…");
    t.frames(4);
    assert!(is_open(&t, panels::TABLE) && t.app.view.panel_shows(PanelId::KerningWindow));

    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.letters", "show": true}}));
    t.ok("engine.execute", json!({"command": "window.kerning", "params": {"direction": "vertical", "select": [{"left": "n", "right": "o"}]}}));
    t.frames(3);
    assert_eq!((t.app.models.kerning_window.rows.len(), t.app.models.kerning_window.selected.len()), (1, 1));
    assert!(is_open(&t, panels::TABLE));
    assert_eq!(state(&t, panels::LETTERS), PanelState::Front, "a row of the table does not bring the panel in front");
}

/// One command goes to Edit from another place and opens a panel there, as the buttons of Font Info do.
#[test]
fn a_panel_opens_with_the_step_that_leads_to_edit() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "color": "layers"}));
    assert_eq!(state(&t, panels::LAYERS), PanelState::Front);
    go(&mut t, json!({"place": "weights"}));
    assert_eq!(state(&t, panels::LAYERS), PanelState::Hidden, "the panels are Edit's");
}

/// A panel of the column of icons and one over the canvas both leave Properties in front.
#[test]
fn opened_panels_never_cover_properties() {
    let mut t = edit();
    for panel in ["edit.checks", "edit.history"] {
        toggle(&mut t, panel);
        assert!(is_open(&t, panel), "{panel}");
        assert_eq!(state(&t, panels::PROPERTIES), PanelState::Front, "{panel}");
        assert_eq!(state(&t, panels::LAYERS), PanelState::Front, "{panel}");
    }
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
    assert!(is_open(&t, "edit.preview"));
    toggle(&mut t, "edit.textPreview");
    assert!(t.app.view.panel_shows(PanelId::TextPreview), "as it was, under More: its view model follows the font");
    toggle(&mut t, "measurements");
    assert_eq!(state(&t, panels::PROPERTIES), PanelState::Front);
}

/// An arrangement kept before the column of icons gives way to the one Edit begins with.
#[test]
fn an_arrangement_without_a_version_leads_to_the_default() {
    let dock = Dock { weights: false, ..Dock::default() };
    let mut kept = dock.stored().unwrap();
    kept.as_object_mut().unwrap().remove("version");
    let mut taken = Dock::default();
    taken.take(Some(&kept));
    assert_eq!(*taken.workspace(), panels::default_workspace());
    assert!(taken.weights);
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
    toggle(&mut t, "edit.tables");
    toggle(&mut t, "edit.weights");
    let reply = save_as(&mut t, "Drawing");
    assert!(t.app.dialogs.open.is_none(), "{reply}");
    let row = |t: &mut TestApp| t.ok("ui.menu.list", json!({})).to_string().contains("Drawing");
    assert!(row(&mut t));

    t.ok("ui.menu.invoke", json!({"command": "view.resetWindow"}));
    t.frames(3);
    assert_eq!(state(&t, PanelId::Own("edit.tables")), PanelState::Hidden);
    key(&mut t, "t", json!({}));
    t.ok("ui.text", json!({"text": "hoho"}));
    key(&mut t, "Escape", json!({}));
    t.frames(3);
    let written = texts(&mut t);
    assert!(written.to_string().contains("hoho"), "{written}");
    let work = |t: &TestApp| t.app.places.as_ref().unwrap().stored_value()["work"].clone();
    let kept = work(&t);
    assert_eq!(kept["edit.texts"], written);
    arrange(&mut t, json!({"name": "Drawing"}));
    assert_eq!(work(&t), kept);
    assert!(!t.app.places.as_ref().unwrap().setups.named[0].window.to_string().contains("\"texts\""));
    assert_eq!(state(&t, PanelId::Own("edit.tables")), PanelState::Front);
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
    assert!(found(&mut t, "New Version").is_some());
}

/// The three dots are a square at the end of the row of the tabs, and their menu collapses the column of the panel.
#[test]
fn the_three_dots_end_the_row_of_the_tabs_and_collapse_the_column() {
    let mut t = edit();
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let side = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap();
    let dots: Vec<&Value> = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Panel Menu").collect();
    // Glyphs, Properties and Layers.
    assert_eq!(dots.len(), 3, "{dots:?}");
    for e in &dots {
        assert_eq!((side(e, 2) - side(e, 0), side(e, 3) - side(e, 1)), (32.0, 32.0), "{e}");
    }
    // The tab, and not the panel, which has the same name.
    let elements = all["elements"].as_array().unwrap();
    let tab = elements.iter().find(|e| e["label"] == "Layers" && side(e, 3) - side(e, 1) < 40.0).unwrap();
    let middle = (side(tab, 1) + side(tab, 3)) / 2.0;
    let level = |e: &&Value| ((side(e, 1) + side(e, 3)) / 2.0 - middle).abs() <= 2.0;
    assert_eq!(dots.iter().copied().filter(level).count(), 1, "as high as the tab: {tab:?} {dots:?}");
    let last = dots.iter().max_by(|a, b| (side(a, 0) - side(a, 1)).total_cmp(&(side(b, 0) - side(b, 1)))).unwrap();
    t.ok("ui.click", json!({"element": last["id"]}));
    t.frames(4);
    press(&mut t, "Collapse to Icons");
    t.frames(3);
    let layout = t.app.view.workspace.layout();
    assert!(layout.opens_in_flyout(&panels::PROPERTIES) && layout.opens_in_flyout(&panels::LAYERS));
    assert!(!layout.opens_in_flyout(&panels::LETTERS));
}

/// A panel that opens beside the column of icons is measured in the pass that shows it: its three dots stand once, at its end.
#[test]
fn the_three_dots_of_a_panel_beside_its_icon_stand_once() {
    let mut t = edit();
    let layout = t.app.view.workspace.layout();
    let opens: Vec<&'static str> = PANELS.iter().filter(|def| layout.opens_in_flyout(&def.panel())).map(|def| def.id).collect();
    assert!(opens.contains(&"edit.preview"), "{opens:?}");
    for panel in opens {
        t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": panel}}));
        for _ in 0..4 {
            t.frame();
            assert_eq!(crate::places::testing::clashes(&t), [""; 0], "{panel}");
        }
        assert!(is_open(&t, panel), "{panel}");
        let layout = t.app.view.workspace.layout();
        let group = layout.group(&layout.place(&PanelId::Own(panel)).unwrap()).unwrap();
        assert_eq!(group.panels, [PanelId::Own(panel)], "an icon opens one panel");
        let end = t.app.places.as_ref().unwrap().dock.ends[&PanelId::Own(panel)];
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let mut dots = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Panel Menu");
        let side = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap() as f32;
        let over = |e: &Value| (side(e, 2) - end.x).abs() < 1.0 && (side(e, 3) - end.y).abs() < 1.0;
        assert!(dots.any(over), "{panel}: {end:?}");
    }
}

/// The icon of a panel with something to tell has a dot at its upper right and says it in its name. The open panel keeps its
/// title, and the dot goes with its reason.
#[test]
fn the_dot_on_an_icon_says_why_and_goes_with_its_reason() {
    let dots = |t: &mut TestApp, at: egui::Rect| -> Vec<egui::Pos2> {
        t.frames.record_paint();
        t.frame();
        let mut paint = t.frames.take_paint().unwrap();
        paint.textures_delta.clear();
        let warn = [crate::places::tokens::LIGHT.warn, crate::places::tokens::DARK.warn];
        let dot = |shape: egui::Shape| match shape {
            egui::Shape::Circle(c) if c.radius == 3.0 && warn.contains(&c.fill) && at.contains(c.center) => Some(c.center),
            _ => None,
        };
        paint.shapes.into_iter().filter_map(|s| dot(s.shape)).collect()
    };
    let mut t = edit();
    t.app.places.as_mut().unwrap().dock.dotted = vec![("edit.checks", "2 findings".into())];
    t.frames(2);
    let icon = crate::places::testing::rect(&mut t, "Checks: 2 findings");
    let at = dots(&mut t, icon);
    assert!(matches!(at[..], [at] if at.x > icon.center().x && at.y < icon.center().y), "{at:?} in {icon:?}");
    toggle(&mut t, "edit.checks");
    t.frames(3);
    assert!(is_open(&t, "edit.checks"));
    assert_eq!(crate::places::testing::found(&mut t, "Checks: 2 findings"), None, "the title of the open panel");
    assert_eq!(dots(&mut t, icon).len(), 1);
    t.app.places.as_mut().unwrap().dock.dotted.clear();
    t.frames(2);
    assert!(dots(&mut t, icon).is_empty());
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
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.tables"}}));
    t.frames(4);
    let windows = t.windows();
    assert_eq!(windows.len(), 1);
    let mac = cfg!(target_os = "macos");
    let command = egui::Modifiers { alt: false, ctrl: !mac, shift: false, mac_cmd: mac, command: true };
    t.press(windows[0], egui::Key::W, command);
    assert!(t.windows().is_empty());
    assert_eq!(t.app.view.workspace.layout().panel_state(&PanelId::Own("edit.tables")), PanelState::Hidden);
    assert_eq!(t.app.session.documents().len(), 1);
}

/// The search called from a floating panel over the middle of the window gets the keyboard, and nothing lies over it.
#[test]
fn the_search_opens_in_front_of_a_floating_panel() {
    let mut t = NativeApp::places();
    t.ok("engine.execute", json!({"command": "places.go", "params": {"place": "edit"}}));
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.tables"}}));
    t.frames(4);
    let windows = t.windows();
    assert_eq!(windows.len(), 1);
    t.take_commands();
    let mac = cfg!(target_os = "macos");
    let command = egui::Modifiers { alt: false, ctrl: !mac, shift: false, mac_cmd: mac, command: true };
    t.press(windows[0], egui::Key::K, command);
    assert!(t.app.places.as_ref().unwrap().search.open);
    let called =
        |(id, command): &(egui::ViewportId, egui::ViewportCommand)| *id == egui::ViewportId::ROOT && matches!(command, egui::ViewportCommand::Focus);
    assert!(t.take_commands().iter().any(called), "the main window asks for the keyboard");
    assert!(t.windows().is_empty());
    t.app.places.as_mut().unwrap().search.open = false;
    t.frames(4);
    assert_eq!(t.windows().len(), 1, "the panel is back");
}

/// Whether the button `name` answers the pointer that rests on it.
fn answers(t: &mut TestApp, name: &str) -> bool {
    let at = rect(t, name).center();
    hover(t, at) == egui::CursorIcon::PointingHand
}

/// [`answers`] for a button in Properties, scrolled into view.
fn answers_in_properties(t: &mut TestApp, name: &str) -> bool {
    scroll_to(t, name, "Properties");
    answers(t, name)
}

/// The strip that grips the divider between Properties and Layers.
fn divider_above_layers(t: &mut TestApp) -> egui::Rect {
    let layers = rect(t, "Layers");
    let all = t.ok("ui.elements", json!({"role": "splitter", "limit": 200}));
    let strip = |e: &Value| {
        let side = |i: usize| e["rect"][i].as_f64().map(|v| v as f32);
        Some(egui::Rect::from_min_max(egui::pos2(side(0)?, side(1)?), egui::pos2(side(2)?, side(3)?)))
    };
    let strips = all["elements"].as_array().unwrap().iter().filter_map(strip);
    let across = strips.filter(|strip| strip.width() > strip.height() && strip.x_range().contains(layers.center().x));
    let away = |strip: &egui::Rect| (strip.center().y - layers.top()).abs();
    across.min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or_else(|| panic!("no divider across the column in {all}"))
}

/// Three panels that open over the canvas each show their head.
#[test]
fn a_floating_panel_does_not_open_exactly_over_another() {
    let mut t = edit();
    for panel in ["edit.compare", "edit.bitmaps", "edit.tables"] {
        toggle(&mut t, panel);
        t.frames(2);
    }
    let corners: Vec<egui::Pos2> = t.app.view.workspace.layout().floating.iter().map(|window| window.rect.min).collect();
    assert_eq!(corners.len(), 3);
    for (nth, corner) in corners.iter().enumerate() {
        assert!(corners[nth + 1..].iter().all(|other| (other.y - corner.y).abs() >= 20.0), "{corners:?}");
    }
}

/// The icons stand between the canvas and Properties, and the panel of one opens over the canvas: Properties and Layers stay
/// in sight.
#[test]
fn a_panel_beside_its_icon_leaves_properties_in_sight() {
    let mut t = edit();
    t.frames.screen(vec2(1440.0, 900.0));
    t.frames(4);
    let properties = rect(&mut t, "Properties");
    toggle(&mut t, "edit.checks");
    t.frames(4);
    let end = t.app.places.as_ref().unwrap().dock.ends[&PanelId::Own("edit.checks")];
    assert!(end.x < properties.left(), "{end:?}, {properties:?}");
    assert_eq!(rect(&mut t, "Properties"), properties);
}

/// Properties takes 58 parts of the height and Layers 42, in a window of any height.
#[test]
fn properties_begins_higher_than_layers() {
    for high in [800.0, 900.0, 1400.0] {
        let mut t = edit();
        t.frames.screen(vec2(1440.0, high));
        t.frames(4);
        let [properties, layers] = ["Properties", "Layers"].map(|name| rect(&mut t, name));
        let at = divider_above_layers(&mut t).center().y;
        // The foot of the window stands under the column.
        let end = high - crate::places::tokens::size::foot();
        let share = (at - properties.top()) / (end - properties.top());
        assert!((share - 0.58).abs() < 0.02, "{high}: {share}, {properties:?}, {layers:?}");
    }
}

/// The divider takes the drag of a press on its lower edge and the header under it the click. Dropped where the divider
/// can't follow, the header must not keep that press: no control would show that the pointer is on it any more.
#[test]
fn the_pointer_finds_controls_after_a_divider_was_dropped_away_from_it() {
    let mut t = edit();
    t.frames.screen(vec2(1440.0, 900.0));
    // A path has its place and its size at the top.
    chord(&mut t, "a");
    t.frames(4);
    assert!(answers_in_properties(&mut t, "Keep proportions"));
    let layers = rect(&mut t, "Layers");
    // The lower half of the strip lies over the header of Layers.
    let strip = divider_above_layers(&mut t);
    let edge = egui::pos2(strip.center().x, strip.bottom() - 1.0);
    drag(&mut t, egui::PointerButton::Primary, edge, egui::pos2(edge.x, 890.0));
    assert!(rect(&mut t, "Layers").top() > layers.top() + 40.0, "the divider moved");
    assert!(answers_in_properties(&mut t, "Keep proportions"));
}

/// One control of every kind in Transform answers the pointer.
#[test]
fn the_controls_of_transform_answer_the_pointer() {
    let mut t = edit();
    t.frames.screen(vec2(1440.0, 2400.0));
    t.frames(4);
    chord(&mut t, "a");
    toggle(&mut t, "edit.transform");
    t.frames(4);
    let field = t.ok("ui.elements", json!({"role": "spinButton", "prefix": "Scale"}));
    let side = |i: usize| field["elements"][0]["rect"][i].as_f64().unwrap() as f32;
    let field = egui::pos2((side(0) + side(2)) / 2.0, (side(1) + side(3)) / 2.0);
    assert_eq!(hover(&mut t, field), egui::CursorIcon::ResizeHorizontal);
    for name in ["Rotate Clockwise", "Slant Left", "Keep proportions", "Center for Rotate, Scale, Slant and Reflect 1"] {
        assert!(answers(&mut t, name), "{name}");
    }
}

/// Transform Each and Simplify Path ask for their numbers, about what is selected, before anything changes.
#[test]
fn the_rows_of_transform_with_dots_open_their_dialog() {
    let mut t = edit();
    chord(&mut t, "a");
    toggle(&mut t, "edit.transform");
    let before = steps(&t);
    let tab = rect(&mut t, "Pathfinder").center();
    let all = t.ok("ui.elements", json!({"prefix": "Panel Menu"}));
    let apart = |e: &Value| {
        let side = |i: usize| e["rect"][i].as_f64().unwrap() as f32;
        egui::pos2((side(0) + side(2)) / 2.0, (side(1) + side(3)) / 2.0).distance(tab)
    };
    let menu = all["elements"].as_array().unwrap().iter().min_by(|a, b| apart(a).total_cmp(&apart(b))).unwrap();
    t.ok("ui.click", json!({"element": menu["id"]}));
    t.frames(4);
    pick_row(&mut t, "Transform Each…");
    let open = t.ok("ui.dialog.inspect", json!({}));
    assert!(open["dialog"] == "dialog.transformEach" && open["params"]["glyph"] == "n", "{open}");
    t.ok("ui.dialog.cancel", json!({}));
    press(&mut t, "Pathfinder");
    press(&mut t, "Simplify Path…");
    let open = t.ok("ui.dialog.inspect", json!({}));
    assert!(open["dialog"] == "dialog.simplifyPath" && open["params"]["glyph"] == "n", "{open}");
    t.ok("ui.dialog.cancel", json!({}));
    assert_eq!(steps(&t), before);
}

/// The three tabs of Transform stand in the row of the dock, choose what shows, and pull the panel out as its own tab would.
#[test]
fn a_panel_is_pulled_out_by_the_tabs_it_has_inside() {
    let mut t = edit();
    toggle(&mut t, "edit.transform");
    press(&mut t, "Pathfinder");
    assert!(found(&mut t, "Remove Overlap").is_some());
    let at = rect(&mut t, "Pathfinder").center();
    drag(&mut t, egui::PointerButton::Primary, at, at + vec2(-320.0, 200.0));
    t.frames(3);
    let place = t.app.view.workspace.layout().place(&PanelId::Own("edit.transform"));
    assert!(matches!(place, Some(PanelPlace::Floating { .. })), "{place:?}");
}

/// Properties opens for each kind of thing with every control at one place.
#[test]
fn every_control_of_properties_has_an_id_of_its_own() {
    use glyphcraft_tools::{Item, Selection};
    let mut t = edit();
    let light = t.app.session.font().unwrap().masters[0].id.clone();
    t.ok("engine.execute", json!({"command": "anchor.add", "params": {"glyph": "n", "layer": light, "name": "top", "x": 100, "y": 500}}));
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "component": "o"}}));
    t.frames(4);
    let part = t.app.session.font().unwrap().glyph("n").unwrap().layers[0].shapes.len() - 1;
    let path: Vec<Item> = (0..4).map(|node| Item::Point(0, node)).collect();
    for held in [vec![], vec![Item::Point(0, 0)], path, vec![Item::Shape(part)], vec![Item::Anchor("top".into())]] {
        t.app.select(Selection::from_items(held.clone()));
        for _ in 0..5 {
            t.frame();
            assert_eq!(crate::places::testing::clashes(&t), [""; 0], "{held:?}");
        }
    }
}
