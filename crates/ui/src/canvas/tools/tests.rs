//! The tools behind the canvas: pointer and key input through the toolbox, as the canvas and the control channel
//! hand it in.

use std::sync::Arc;

use craft::behavior::kurbo::{Affine, Point as KPoint};
use craft::behavior::{CanvasView, PointerButton};
use craft::host::Host;
use craft::keymap::{Chord, Key as CKey, Mods};
use craft::ui::canvas::{CanvasTool, ToolContext, ToolKey, ToolPointer};
use craft::ui::runtime::commands::CommandRef;
use egui::{Pos2, Rect, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Dimension, Layer, NodeKind, Shape};
use glyphcraft_tools::{Key, KeyEvent, Modifiers, PointerEvent, PointerKind};
use serde_json::{Value, json};

use super::ToolInput;
use super::bridge::ToolBridge;
use crate::app::{APP, GlyphCraftApp, Msg, Preview, ViewMsg};
use crate::canvas::ActiveTool;
use crate::canvas::camera::{Camera, Placed};

fn run(app: &mut GlyphCraftApp, id: &str, params: Value) {
    app.sent.push(Msg::run(id, params));
    app.drain();
    assert!(app.status.is_empty(), "{id}: {}", app.status);
}

fn shell(app: &mut GlyphCraftApp, id: &str, params: Value) {
    app.sent.push(Msg::Shell(CommandRef::with_params(id, params)));
    app.drain();
    assert!(app.status.is_empty(), "{id}: {}", app.status);
}

/// Glyph A with a 200-unit square (shape 0, its top right node at (300, 300) is node 2) and an open line (shape 1),
/// shown at one point per unit.
fn edit_app() -> GlyphCraftApp {
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
    app.drain();
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200}));
    run(&mut app, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": [{"x": 600, "y": 100}, {"x": 700, "y": 100}]}));
    app.view.canvas = CanvasView::new(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0)), KPoint::new(400.0, 400.0), 1.0);
    app
}

fn layer(app: &GlyphCraftApp) -> Layer {
    let font = app.session.font().unwrap();
    font.glyph("A").unwrap().layer(&font.masters[0].id).unwrap().clone()
}

fn node(app: &GlyphCraftApp, shape: usize, n: usize) -> (f64, f64) {
    match layer(app).shapes.get(shape) {
        Some(Shape::Path(p)) => (p.nodes[n].x, p.nodes[n].y),
        other => panic!("shape {shape} is not a path: {other:?}"),
    }
}

fn undo_steps(app: &GlyphCraftApp) -> usize {
    app.session.inspect()["documents"][0]["undo"].as_array().map_or(0, Vec::len)
}

fn call(app: &mut GlyphCraftApp, method: &str, params: Value) -> Value {
    crate::control::dispatch(app, method, &params).unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn pointer(app: &mut GlyphCraftApp, events: Value) -> Value {
    call(app, "ui.pointer", json!({ "events": events }))
}

fn selection(app: &GlyphCraftApp) -> Value {
    serde_json::to_value(&app.view.selected().selection).unwrap()
}

#[test]
fn an_open_contour_is_not_added_to_another_font_when_a_tool_is_picked_with_the_switch() {
    let mut app = edit_app();
    run(&mut app, "file.new", json!({}));
    shell(&mut app, "view.newTab", json!({"text": "A"}));
    run(&mut app, "document.activate", json!({"index": 0}));
    app.sent.push(Msg::View(ViewMsg::SelectTool("rapid")));
    app.drain();
    for (x, y) in [(400, 500), (500, 600), (600, 500)] {
        pointer(&mut app, json!([{"kind": "down", "x": x, "y": y}, {"kind": "up", "x": x, "y": y}]));
    }
    app.sent.push(Msg::run("document.activate", json!({"index": 1})));
    app.sent.push(Msg::View(ViewMsg::SelectTool("select")));
    app.drain();
    assert_eq!(app.status, glyphcraft_editing::selection::NOT_ADDED);
    assert_eq!(layer(&app).shapes.len(), 0);
    app.status.clear();
    run(&mut app, "document.activate", json!({"index": 0}));
    assert_eq!(layer(&app).shapes.len(), 2);
}

/// A press, a drag and a release on a node move it like `selection.move`, as one undo step; Escape in the middle
/// of a drag leaves the font and the selection as they were.
#[test]
fn a_drag_moves_like_the_command_in_one_undo_step_and_escape_undoes_it() {
    let mut app = edit_app();
    let before = layer(&app);
    let steps = undo_steps(&app);
    pointer(&mut app, json!([{"kind": "move", "x": 300, "y": 300}, {"kind": "down", "x": 300, "y": 300}]));
    assert_eq!(selection(&app), json!({"points": [[0, 2]]}), "the press selects the node");
    pointer(&mut app, json!([{"kind": "drag", "x": 320, "y": 300}]));
    assert_eq!(app.session.interaction(), Some("Move"), "a drag runs one interaction");
    pointer(&mut app, json!([{"kind": "drag", "x": 350, "y": 330}, {"kind": "up", "x": 350, "y": 330}]));
    assert_eq!(app.session.interaction(), None);
    assert_eq!(undo_steps(&app), steps + 1, "the drag is one undo step");
    let mut headless = edit_app();
    run(&mut headless, "selection.move", json!({"glyph": "A", "points": [[0, 2]], "dx": 50, "dy": 30}));
    assert_eq!(layer(&app), layer(&headless), "the drag gives the font the command gives");
    run(&mut app, "edit.undo", json!({}));
    assert_eq!(layer(&app), before);

    shell(&mut app, "selection.set", json!({"points": [[0, 2], [0, 3]]}));
    pointer(&mut app, json!([{"kind": "down", "x": 300, "y": 300}, {"kind": "drag", "x": 340, "y": 340}]));
    assert_ne!(layer(&app), before, "the preview shows the move");
    let state = call(&mut app, "ui.key", json!({"key": "Escape"}));
    assert_eq!(state["handled"], true, "{state}");
    assert_eq!(app.session.interaction(), None);
    assert_eq!(layer(&app), before);
    assert_eq!(selection(&app), json!({"points": [[0, 2], [0, 3]]}));
    pointer(&mut app, json!([{"kind": "up", "x": 340, "y": 340}]));
    assert_eq!(layer(&app), before, "the release after Escape does nothing");
}

/// Where the selected nodes stand: what Delete takes away.
fn held(app: &GlyphCraftApp) -> Vec<(f64, f64)> {
    app.view.selected().selection.points.iter().map(|&(shape, n)| node(app, shape, n)).collect()
}

fn show_glyph(app: &mut GlyphCraftApp, name: &str) {
    app.sent.push(Msg::View(ViewMsg::SelectGlyph(name.into())));
    app.drain();
}

/// Undo and redo bring back what was selected in the glyph they change, over one step and several. While another glyph
/// shows they bring nothing back.
#[test]
fn undo_and_redo_bring_back_what_was_selected() {
    let mut app = edit_app();
    let select = |app: &mut GlyphCraftApp, points: Value| shell(app, "selection.set", json!({ "points": points }));
    // The square is (100, 100), (300, 100), (300, 300), (100, 300).
    select(&mut app, json!([[0, 0]]));
    call(&mut app, "ui.key", json!({"key": "Delete"}));
    assert_eq!((path_xy(&app, 0).len(), held(&app)), (3, vec![]));
    select(&mut app, json!([[0, 1]]));
    assert_eq!(held(&app), [(300.0, 300.0)]);
    run(&mut app, "selection.move", json!({"glyph": "A", "points": [[0, 1]], "dx": 10, "dy": 0}));
    assert_eq!(held(&app), [(310.0, 300.0)]);
    select(&mut app, json!([[0, 2], [1, 0]]));

    run(&mut app, "edit.undo", json!({}));
    assert_eq!(held(&app), [(300.0, 300.0)], "as it was before the move");
    run(&mut app, "edit.undo", json!({}));
    assert_eq!(held(&app), [(100.0, 100.0)], "as it was before the node was deleted");
    run(&mut app, "edit.redo", json!({"steps": 2}));
    assert_eq!(held(&app), [(100.0, 300.0), (600.0, 100.0)], "as it was at the end");
    run(&mut app, "edit.undo", json!({"steps": 2}));
    assert_eq!(held(&app), [(100.0, 100.0)]);
    // Delete takes away what is marked, once more.
    call(&mut app, "ui.key", json!({"key": "Delete"}));
    assert!(!path_xy(&app, 0).contains(&(100.0, 100.0)));

    // Undone while another glyph is shown.
    show_glyph(&mut app, "B");
    run(&mut app, "edit.undo", json!({}));
    assert!(app.view.selected().selection.is_empty());
    show_glyph(&mut app, "A");
    assert!(app.view.selected().selection.is_empty());
}

/// Undo changed another glyph than the one that shows: what was selected there comes back when the window goes there for the undo,
/// and not when a person opens that glyph.
#[test]
fn undo_in_another_glyph_selects_what_it_changed_where_the_window_goes_there() {
    for goes in [true, false] {
        let mut app = edit_app();
        shell(&mut app, "selection.set", json!({"points": [[0, 1], [0, 2]]}));
        run(&mut app, "selection.move", json!({"glyph": "A", "points": [[0, 1], [0, 2]], "dx": 10, "dy": 0}));
        show_glyph(&mut app, "B");
        run(&mut app, "edit.undo", json!({}));
        assert!(app.view.selected().selection.is_empty());
        if goes {
            app.tools.go_to_changed();
        }
        show_glyph(&mut app, "A");
        let expected = if goes { json!({"points": [[0, 1], [0, 2]]}) } else { json!({}) };
        assert_eq!(selection(&app), expected, "the window goes there: {goes}");
    }
}

/// Undo and redo bring the selection back only when they change the open glyph.
#[test]
fn undo_of_a_step_that_left_the_glyph_alone_leaves_the_selection() {
    let mut app = edit_app();
    let select = |app: &mut GlyphCraftApp, node: usize| shell(app, "selection.set", json!({ "points": [[0, node]] }));
    select(&mut app, 1);
    run(&mut app, "selection.move", json!({"glyph": "A", "points": [[0, 1]], "dx": 10, "dy": 0}));
    select(&mut app, 2);
    run(&mut app, "path.addRectangle", json!({"glyph": "B", "x": 0, "y": 0, "width": 50, "height": 50}));
    select(&mut app, 3);
    run(&mut app, "edit.undo", json!({}));
    assert_eq!(selection(&app), json!({"points": [[0, 3]]}));
    run(&mut app, "edit.redo", json!({}));
    assert_eq!(selection(&app), json!({"points": [[0, 3]]}));
    run(&mut app, "edit.undo", json!({"steps": 2}));
    assert_eq!(selection(&app), json!({"points": [[0, 1]]}));
}

/// The step that adds an anchor takes in its name, and a new note that is left empty goes with its step: undo and the
/// note's end bring back what was selected before the add.
#[test]
fn a_named_anchor_and_a_note_left_empty_bring_back_what_was_selected_before_them() {
    let mut app = edit_app();
    let steps = undo_steps(&app);
    shell(&mut app, "selection.set", json!({"points": [[0, 2]]}));
    run(&mut app, "anchor.add", json!({"glyph": "A", "x": 100, "y": 500}));
    run(&mut app, "anchor.rename", json!({"glyph": "A", "anchor": "new anchor", "name": "top", "amend": true}));
    assert_eq!((undo_steps(&app), selection(&app)), (steps + 1, json!({"anchors": ["top"]})));
    run(&mut app, "edit.undo", json!({}));
    assert_eq!(selection(&app), json!({"points": [[0, 2]]}));
    run(&mut app, "edit.redo", json!({}));
    assert_eq!(selection(&app), json!({"anchors": ["top"]}));

    shell(&mut app, "selection.set", json!({"points": [[0, 1]]}));
    run(&mut app, "annotation.add", json!({"glyph": "A", "type": "text", "position": [10, 20]}));
    assert_eq!(selection(&app), json!({"annotations": [0]}));
    run(&mut app, "annotation.update", json!({"glyph": "A", "annotation": 0, "text": "", "amend": true}));
    assert_eq!((undo_steps(&app), selection(&app)), (steps + 1, json!({"points": [[0, 1]]})));
}

/// A command that names other things than the selected ones, or none, leaves the selection on the nodes it was on, though
/// their numbers change.
#[test]
fn the_selection_stays_on_its_nodes_when_their_numbers_change() {
    let mut app = edit_app();
    shell(&mut app, "selection.set", json!({"points": [[1, 1]]}));
    let edit = |app: &mut GlyphCraftApp, change: fn(&mut Vec<Shape>)| {
        app.session
            .edit("shapes", |font| {
                let first = font.masters[0].id.clone();
                change(&mut font.glyph_mut("A")?.layer_mut(&first).unwrap().shapes);
                Ok(())
            })
            .unwrap();
        app.drain();
    };
    edit(&mut app, |shapes| drop(shapes.remove(0)));
    assert_eq!((selection(&app), held(&app)), (json!({"points": [[0, 1]]}), vec![(700.0, 100.0)]));
    edit(&mut app, |shapes| {
        if let Some(Shape::Path(path)) = shapes.get_mut(0) {
            path.nodes.remove(0);
        }
    });
    assert_eq!(held(&app), [(700.0, 100.0)]);
    edit(&mut app, Vec::clear);
    assert!(app.view.selected().selection.is_empty());
    run(&mut app, "edit.undo", json!({"steps": 3}));
    assert_eq!((selection(&app), held(&app)), (json!({"points": [[1, 1]]}), vec![(700.0, 100.0)]));
}

/// A drag is one step however many previews it has; texts of the tabs, which are written into every step of the history
/// when the font is saved, take nothing away, and history that is cleared leaves the selection alone.
#[test]
fn a_drag_saved_texts_and_a_cleared_history_keep_the_selection() {
    let mut app = edit_app();
    pointer(&mut app, json!([{"kind": "move", "x": 300, "y": 300}, {"kind": "down", "x": 300, "y": 300}]));
    pointer(&mut app, json!([{"kind": "drag", "x": 320, "y": 300}, {"kind": "drag", "x": 330, "y": 310}, {"kind": "drag", "x": 350, "y": 330}]));
    pointer(&mut app, json!([{"kind": "up", "x": 350, "y": 330}]));
    assert_eq!(held(&app), [(350.0, 330.0)]);
    shell(&mut app, "selection.set", json!({"points": [[0, 0]]}));
    app.session.set_display_strings(vec!["HAH".into()]).unwrap();
    run(&mut app, "edit.undo", json!({}));
    assert_eq!(held(&app), [(300.0, 300.0)], "the node that was pressed");
    run(&mut app, "edit.redo", json!({}));
    assert_eq!(held(&app), [(100.0, 100.0)]);
    run(&mut app, "edit.clearHistory", json!({}));
    assert_eq!(held(&app), [(100.0, 100.0)]);
}

/// What is selected ahead for a command goes again when the command fails or changes nothing.
#[test]
fn a_selection_made_for_a_command_that_does_nothing_is_taken_back() {
    let mut app = edit_app();
    let ahead = || glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Point(1, 1)]);
    for params in
        [json!({"glyph": "A", "points": [[9, 9]], "dx": 5, "dy": 0}), json!({"glyph": "B", "side": "background", "points": [], "dx": 0, "dy": 0})]
    {
        shell(&mut app, "selection.set", json!({"points": [[0, 2]]}));
        super::apply::select_for_next(&mut app, ahead());
        let _ = app.apply_msg(Msg::run("selection.move", params));
        assert_eq!(selection(&app), json!({"points": [[0, 2]]}));
        app.status.clear();
    }
    super::apply::select_for_next(&mut app, ahead());
    run(&mut app, "glyph.addComponent", json!({"glyph": "A", "component": "B"}));
    assert_eq!(selection(&app), json!({"points": [[1, 1]]}));
    run(&mut app, "edit.undo", json!({}));
    assert_eq!(selection(&app), json!({"points": [[0, 2]]}));
}

/// A selection made for a command waits for that one, not for another that was sent before it, whether that one changes
/// the drawing or fails.
#[test]
fn a_selection_goes_with_its_own_command() {
    for (glyph, was) in [("A", json!({})), ("no such glyph", json!({"points": [[0, 2]]}))] {
        let mut app = edit_app();
        shell(&mut app, "selection.set", json!({"points": [[0, 2]]}));
        app.sent.push(Msg::run("edit.delete", json!({"glyph": glyph, "points": [[0, 0]]})));
        app.sent.push(Msg::View(ViewMsg::SelectForNext(Box::new(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Point(1, 1)])))));
        app.sent.push(Msg::run("glyph.addComponent", json!({"glyph": "A", "component": "B"})));
        app.drain();
        app.status.clear();
        assert_eq!(selection(&app), json!({"points": [[1, 1]]}), "{glyph}");
        run(&mut app, "edit.undo", json!({}));
        assert_eq!(selection(&app), was, "{glyph}");
    }
}

/// A rename leaves the selection on the glyph. Undo takes the name out of the tab, and what was selected goes with it.
#[test]
fn a_renamed_glyph_keeps_its_selection() {
    let mut app = edit_app();
    shell(&mut app, "view.newTab", json!({"glyphs": ["A", "B"]}));
    shell(&mut app, "selection.set", json!({"points": [[0, 2]]}));
    run(&mut app, "glyph.rename", json!({"glyph": "A", "newName": "A.x", "updateInfo": false}));
    assert_eq!(selection(&app), json!({"points": [[0, 2]]}));
    run(&mut app, "edit.undo", json!({}));
    show_glyph(&mut app, "B");
    assert!(app.view.selected().selection.is_empty());
}

/// Undo in a tab brings back what was selected in that tab; another tab with the same glyph stays on its own node.
#[test]
fn each_tab_keeps_its_own_selection() {
    let mut app = edit_app();
    shell(&mut app, "selection.set", json!({"points": [[0, 1]]}));
    // The new tab shows A alone, not the first tab, which holds other glyphs.
    show_glyph(&mut app, "B");
    shell(&mut app, "view.newTab", json!({"glyphs": ["A"]}));
    shell(&mut app, "selection.set", json!({"points": [[0, 3]]}));
    shell(&mut app, "view.showTab", json!({"index": 2}));
    show_glyph(&mut app, "A");
    shell(&mut app, "selection.set", json!({"points": [[0, 1]]}));
    run(&mut app, "edit.delete", json!({"glyph": "A", "points": [[0, 0]]}));
    shell(&mut app, "selection.set", json!({"points": [[0, 1]]}));
    shell(&mut app, "view.showTab", json!({"index": 3}));
    assert_eq!(held(&app), [(100.0, 300.0)]);

    // The step was made in the other tab: here the selection stays on its node.
    run(&mut app, "edit.undo", json!({}));
    assert_eq!((selection(&app), held(&app)), (json!({"points": [[0, 3]]}), vec![(100.0, 300.0)]));
    run(&mut app, "edit.redo", json!({}));
    shell(&mut app, "view.showTab", json!({"index": 2}));
    assert_eq!(held(&app), [(300.0, 300.0)]);
    run(&mut app, "edit.undo", json!({}));
    assert_eq!((selection(&app), held(&app)), (json!({"points": [[0, 1]]}), vec![(300.0, 100.0)]));
}

/// Two tabs on A: the second and the third.
fn two_tabs() -> GlyphCraftApp {
    let mut app = edit_app();
    show_glyph(&mut app, "B");
    shell(&mut app, "view.newTab", json!({"glyphs": ["A"]}));
    shell(&mut app, "view.showTab", json!({"index": 2}));
    show_glyph(&mut app, "A");
    app
}

/// A change that is still open when another tab is shown belongs to the tab it was made in, with what was selected there
/// when it began.
#[test]
fn a_change_ended_by_a_tab_switch_belongs_to_its_tab() {
    let mut app = two_tabs();
    shell(&mut app, "selection.set", json!({"points": [[0, 0]]}));
    app.sent.push(Msg::Change(Preview::Begin("change".into())));
    let delete = CommandRef::with_params("edit.delete", json!({"glyph": "A", "points": [[0, 0]]}));
    app.sent.push(Msg::Change(Preview::Update(delete)));
    shell(&mut app, "view.showTab", json!({"index": 3}));
    assert_eq!(app.session.interaction(), None);
    shell(&mut app, "view.showTab", json!({"index": 2}));
    assert!(app.view.selected().selection.is_empty());
    run(&mut app, "edit.undo", json!({}));
    assert_eq!((selection(&app), held(&app)), (json!({"points": [[0, 0]]}), vec![(100.0, 100.0)]));
}

/// A step the window has not heard of yet when another tab is shown belongs to the tab it was made in.
#[test]
fn a_step_made_right_before_a_tab_switch_belongs_to_its_tab() {
    let mut app = two_tabs();
    shell(&mut app, "selection.set", json!({"points": [[0, 0]]}));
    app.session.begin("change").unwrap();
    super::apply::sync(&mut app);
    app.session.preview("edit.delete", &json!({"glyph": "A", "points": [[0, 0]]})).unwrap();
    assert!(app.session.commit().unwrap());
    shell(&mut app, "view.showTab", json!({"index": 3}));
    shell(&mut app, "view.showTab", json!({"index": 2}));
    run(&mut app, "edit.undo", json!({}));
    assert_eq!((selection(&app), held(&app)), (json!({"points": [[0, 0]]}), vec![(100.0, 100.0)]));
}

/// A tab that goes behind another while an interaction runs keeps what was selected before the previews.
#[test]
fn a_tab_left_during_an_interaction_keeps_its_node() {
    let mut app = two_tabs();
    shell(&mut app, "selection.set", json!({"points": [[0, 1]]}));
    app.session.begin("change").unwrap();
    super::apply::sync(&mut app);
    app.session.preview("edit.delete", &json!({"glyph": "A", "points": [[0, 1]]})).unwrap();
    super::apply::sync(&mut app);
    assert!(app.view.selected().selection.is_empty());
    shell(&mut app, "view.showTab", json!({"index": 3}));
    app.session.cancel().unwrap();
    shell(&mut app, "view.showTab", json!({"index": 2}));
    assert_eq!((selection(&app), held(&app)), (json!({"points": [[0, 1]]}), vec![(300.0, 100.0)]));
}

/// A drag of a tool that is still open when another tab is shown ends without a change, and its tab keeps what was
/// selected before it.
#[test]
fn a_drag_ends_with_its_tab() {
    let mut app = two_tabs();
    shell(&mut app, "selection.set", json!({"points": [[0, 1]]}));
    let before = layer(&app);
    let delete = CommandRef::with_params("edit.delete", json!({"glyph": "A", "points": [[0, 1]]}));
    app.apply_msg(Msg::Preview(Preview::Begin("drag".into()))).unwrap();
    app.apply_msg(Msg::Preview(Preview::Update(delete))).unwrap();
    assert_ne!(layer(&app), before);
    shell(&mut app, "view.showTab", json!({"index": 3}));
    assert_eq!((app.session.interaction(), layer(&app)), (None, before));
    shell(&mut app, "view.showTab", json!({"index": 2}));
    assert_eq!((selection(&app), held(&app)), (json!({"points": [[0, 1]]}), vec![(300.0, 100.0)]));
}

/// A tab that shows while an interaction runs keeps its node when that ends, though the node has another number since the
/// tab showed last.
#[test]
fn a_tab_shown_during_an_interaction_stays_on_its_node() {
    let mut app = two_tabs();
    shell(&mut app, "selection.set", json!({"points": [[0, 1]]}));
    shell(&mut app, "view.showTab", json!({"index": 3}));
    run(&mut app, "edit.delete", json!({"glyph": "A", "points": [[0, 0]]}));
    app.session.begin("change").unwrap();
    shell(&mut app, "view.showTab", json!({"index": 2}));
    super::apply::sync(&mut app);
    assert_eq!(held(&app), [(300.0, 100.0)]);
    app.session.cancel().unwrap();
    super::apply::sync(&mut app);
    assert_eq!((selection(&app), held(&app)), (json!({"points": [[0, 0]]}), vec![(300.0, 100.0)]));
}

/// The nodes remembered for Font View are the same nodes after the glyph was changed there.
#[test]
fn remembered_nodes_follow_the_glyph() {
    let mut app = edit_app();
    let document = app.session.active().unwrap().id;
    let remembered = |app: &GlyphCraftApp| app.tools.remembered(document, app.session.font().unwrap().glyph("A").unwrap(), app.view.selected());
    shell(&mut app, "selection.set", json!({"points": [[0, 2]]}));
    assert_eq!(remembered(&app), Some([(0, 2)].into()));
    show_glyph(&mut app, "B");
    run(&mut app, "edit.delete", json!({"glyph": "A", "points": [[0, 0]]}));
    assert_eq!(remembered(&app), Some([(0, 1)].into()));
    run(&mut app, "edit.delete", json!({"glyph": "A", "points": [[0, 1]]}));
    assert_eq!(remembered(&app), None);
}

/// A glyph keeps its nodes under another name, and Undo of the step before that has them under the old one.
#[test]
fn nodes_stay_selected_when_their_glyph_gets_another_name() {
    let mut app = edit_app();
    shell(&mut app, "selection.set", json!({"points": [[0, 2]]}));
    app.run_now(Msg::run("glyph.rename", json!({"glyph": "A", "newName": "A.round", "updateInfo": false})), false).unwrap();
    app.drain();
    assert_eq!((app.view.selected().target().unwrap().glyph.as_str(), selection(&app)), ("A.round", json!({"points": [[0, 2]]})));
    app.run_now(Msg::run("edit.undo", json!({})), false).unwrap();
    app.drain();
    assert_eq!((app.view.selected().target().unwrap().glyph.as_str(), selection(&app)), ("A", json!({"points": [[0, 2]]})));
}

/// A drag that is open when another glyph is shown ends without a change, and nothing of it is selected there, also when the tool
/// takes it back only then.
#[test]
fn a_drag_ends_with_its_glyph() {
    let mut app = edit_app();
    shell(&mut app, "selection.set", json!({"points": [[0, 1]]}));
    let before = layer(&app);
    let delete = CommandRef::with_params("edit.delete", json!({"glyph": "A", "points": [[0, 1]]}));
    for cancels in [false, true] {
        app.apply_msg(Msg::Preview(Preview::Begin("drag".into()))).unwrap();
        app.apply_msg(Msg::Preview(Preview::Update(delete.clone()))).unwrap();
        app.apply_msg(Msg::View(ViewMsg::SelectGlyph("B".into()))).unwrap();
        if cancels {
            app.apply_msg(Msg::Preview(Preview::Cancel)).unwrap();
        }
        app.drain();
        assert_eq!((app.session.interaction(), layer(&app), selection(&app)), (None, before.clone(), json!({})), "{cancels}");
        show_glyph(&mut app, "A");
        shell(&mut app, "selection.set", json!({"points": [[0, 1]]}));
    }
}

fn press_and_release(app: &mut GlyphCraftApp, x: f64, y: f64) {
    pointer(app, json!([{"kind": "move", "x": x, "y": y}, {"kind": "down", "x": x, "y": y}, {"kind": "up", "x": x, "y": y}]));
}

fn path_xy(app: &GlyphCraftApp, shape: usize) -> Vec<(f64, f64)> {
    match layer(app).shapes.get(shape) {
        Some(Shape::Path(p)) => p.nodes.iter().map(|n| (n.x, n.y)).collect(),
        other => panic!("shape {shape} is not a path: {other:?}"),
    }
}

/// Undo and redo go through the nodes of the path being drawn, and the next click goes on from the end it has then.
/// Backspace removes the last node the same way.
#[test]
fn undo_redo_and_backspace_keep_the_drawing() {
    let mut app = edit_app();
    call(&mut app, "ui.tool.select", json!({"tool": "draw"}));
    let clicks = [(420.0, 150.0), (430.0, 220.0), (460.0, 260.0), (520.0, 240.0), (540.0, 170.0)];
    for (x, y) in clicks {
        press_and_release(&mut app, x, y);
    }
    assert_eq!(path_xy(&app, 2), clicks);
    run(&mut app, "edit.undo", json!({}));
    run(&mut app, "edit.undo", json!({}));
    press_and_release(&mut app, 500.0, 190.0);
    assert_eq!(path_xy(&app, 2), [clicks[0], clicks[1], clicks[2], (500.0, 190.0)], "the path goes on from its third node");
    run(&mut app, "edit.undo", json!({}));
    run(&mut app, "edit.redo", json!({}));
    press_and_release(&mut app, 560.0, 210.0);
    assert_eq!(path_xy(&app, 2).len(), 5);
    assert_eq!(layer(&app).shapes.len(), 3);

    // Backspace, down to the first node and beyond.
    for left in [4, 3, 2, 1] {
        call(&mut app, "ui.key", json!({"key": "Backspace"}));
        assert_eq!(path_xy(&app, 2).len(), left);
    }
    press_and_release(&mut app, 430.0, 220.0);
    assert_eq!(path_xy(&app, 2), clicks[..2], "the path goes on from the node that is left");
    for _ in 0..2 {
        call(&mut app, "ui.key", json!({"key": "Backspace"}));
    }
    assert_eq!(layer(&app).shapes.len(), 2, "the path is gone, the others are untouched");

    // Undone to nothing, the drawing has ended: the next click starts a path.
    press_and_release(&mut app, 420.0, 150.0);
    press_and_release(&mut app, 430.0, 220.0);
    run(&mut app, "edit.undo", json!({}));
    run(&mut app, "edit.undo", json!({}));
    press_and_release(&mut app, 520.0, 240.0);
    assert_eq!(path_xy(&app, 2), [(520.0, 240.0)]);
}

/// A path with curves keeps its own curve type when it is continued, whatever else the glyph has. The path being drawn
/// is not taken for another of the same node count once it is deleted.
#[test]
fn a_continued_path_keeps_its_curve_type_and_a_deleted_one_ends() {
    let mut app = edit_app();
    let quad = json!([{"x": 800, "y": 620}, {"x": 850, "y": 670, "type": "offcurve"}, {"x": 900, "y": 620, "type": "qcurve"}]);
    run(&mut app, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": quad}));
    let cubic = json!([
        {"x": 400, "y": 400}, {"x": 420, "y": 430, "type": "offcurve"}, {"x": 460, "y": 450, "type": "offcurve"}, {"x": 500, "y": 450, "type": "curve"}
    ]);
    run(&mut app, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": cubic, "curve": "cubic"}));
    call(&mut app, "ui.tool.select", json!({"tool": "draw"}));
    press_and_release(&mut app, 500.0, 450.0);
    pointer(
        &mut app,
        json!([
            {"kind": "move", "x": 560, "y": 380}, {"kind": "down", "x": 560, "y": 380}, {"kind": "drag", "x": 560, "y": 320}, {"kind": "up", "x": 560, "y": 320}
        ]),
    );
    let kinds = |app: &GlyphCraftApp, shape: usize| match layer(app).shapes.get(shape) {
        Some(Shape::Path(p)) => p.nodes.iter().map(|n| n.kind).collect::<Vec<_>>(),
        other => panic!("shape {shape} is not a path: {other:?}"),
    };
    let drawn = kinds(&app, 3);
    assert!(drawn.len() > 4 && !drawn.contains(&NodeKind::QCurve), "{drawn:?}");

    let count = drawn.len();
    let other: Vec<_> = (0..count).map(|k| json!({"x": 300 + 20 * k, "y": 650 + 10 * (k % 2)})).collect();
    run(&mut app, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": other}));
    pointer(&mut app, json!([{"kind": "move", "x": 561, "y": 250}]));
    run(&mut app, "edit.delete", json!({"glyph": "A", "shapes": [3]}));
    press_and_release(&mut app, 560.0, 250.0);
    assert_eq!(kinds(&app, 3).len(), count, "the path that took the index is not continued");
    assert_eq!(path_xy(&app, 4), [(560.0, 250.0)], "the click starts a path");
}

/// In a glyph with quadratic curves the Draw tool draws quadratic curves: a circle of four dragged nodes stays within
/// a unit of the true one.
#[test]
fn drawn_curves_take_the_glyphs_curve_type() {
    let mut app = edit_app();
    let quad = json!([{"x": 800, "y": 620}, {"x": 850, "y": 670, "type": "offcurve"}, {"x": 900, "y": 620, "type": "qcurve"}]);
    run(&mut app, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": quad}));
    call(&mut app, "ui.tool.select", json!({"tool": "draw"}));
    let h = 100.0 * (2f64.sqrt() - 1.0);
    let drags = [
        ((550.0, 450.0), (550.0, 450.0 + h)),
        ((450.0, 550.0), (450.0 - h, 550.0)),
        ((350.0, 450.0), (350.0, 450.0 - h)),
        ((450.0, 350.0), (450.0 + h, 350.0)),
    ];
    for ((x, y), (hx, hy)) in drags {
        pointer(
            &mut app,
            json!([{"kind": "move", "x": x, "y": y}, {"kind": "down", "x": x, "y": y}, {"kind": "drag", "x": hx, "y": hy}, {"kind": "up", "x": hx, "y": hy}]),
        );
    }
    press_and_release(&mut app, 550.0, 450.0);
    let layer = layer(&app);
    let Some(Shape::Path(p)) = layer.shapes.get(3) else { panic!("no drawn path: {:?}", layer.shapes) };
    assert!(p.closed);
    assert_eq!(p.nodes.iter().filter(|n| n.kind == NodeKind::QCurve).count(), 4, "{:?}", p.nodes);
    assert_eq!(p.nodes.iter().filter(|n| n.kind == NodeKind::OffCurve).count(), 8, "{:?}", p.nodes);
    for seg in p.segments() {
        for k in 0..=20 {
            let at = seg.eval(f64::from(k) / 20.0).unwrap();
            let r = (at.x - 450.0).hypot(at.y - 450.0);
            assert!((r - 100.0).abs() < 1.0, "{at:?} is {r} from the centre");
        }
    }
}

/// A marquee drag shows its rectangle as an overlay while it runs and selects what it encloses.
#[test]
fn a_marquee_is_drawn_while_dragged_and_selects() {
    let mut app = edit_app();
    pointer(&mut app, json!([{"kind": "down", "x": 50, "y": 50}, {"kind": "drag", "x": 250, "y": 250}]));
    assert!(!app.tools.view.overlays.is_empty(), "the marquee is drawn");
    pointer(&mut app, json!([{"kind": "drag", "x": 350, "y": 350}, {"kind": "up", "x": 350, "y": 350}]));
    assert_eq!(selection(&app), json!({"points": [[0, 0], [0, 1], [0, 2], [0, 3]]}));
    assert!(app.tools.view.overlays.is_empty());
    assert_eq!(app.tools.view.selection, app.view.selected().selection, "the selection layer paints the selection");
}

/// Arrows, Tab and the menu shortcuts reach the tools and the commands; an arrow move the engine refuses leaves its
/// error in the status line.
#[test]
fn keys_run_the_edit_keys_and_refusals_reach_the_status_line() {
    let mut app = edit_app();
    shell(&mut app, "selection.set", json!({"points": [[0, 2]]}));
    call(&mut app, "ui.key", json!({"key": "ArrowRight"}));
    call(&mut app, "ui.key", json!({"key": "ArrowUp", "shift": true}));
    assert_eq!(node(&app, 0, 2), (301.0, 310.0), "arrows move by 1, with Shift by 10");
    call(&mut app, "ui.key", json!({"key": "Tab"}));
    assert_eq!(selection(&app), json!({"points": [[0, 3]]}));
    let r = call(&mut app, "ui.key", json!({"key": "a", "cmd": true}));
    assert_eq!(r["command"], "edit.selectAll", "{r}");
    assert_eq!(app.view.selected().selection.points.len(), 6);

    run(&mut app, "glyph.toggleLocked", json!({"glyphs": ["A"]}));
    shell(&mut app, "selection.set", json!({"points": [[0, 2]]}));
    app.sent.push(Msg::Tool(ToolInput::Key(KeyEvent::press(Key::Right, Modifiers::NONE))));
    app.drain();
    assert!(app.status.starts_with("selection.move"), "{}", app.status);
}

/// Tool letters, Space and the rail choose the toolbox's tool, and the view state follows.
#[test]
fn tool_letters_space_and_the_rail_choose_tools() {
    let mut app = edit_app();
    call(&mut app, "ui.key", json!({"key": "h"}));
    assert_eq!((app.view.tool, app.tools.toolbox.active_id()), ("hand", "hand"));
    call(&mut app, "ui.key", json!({"key": "v", "shift": true}));
    assert_eq!(app.view.tool, "lasso");
    call(&mut app, "ui.key", json!({"key": "Space", "action": "press"}));
    assert_eq!(app.tools.toolbox.active_id(), "hand", "Space holds the Hand tool");
    call(&mut app, "ui.key", json!({"key": "Space", "action": "release"}));
    assert_eq!(app.tools.toolbox.active_id(), "lasso");
    assert_eq!(call(&mut app, "ui.tool.select", json!({"tool": "zoom"})), json!({"tool": "zoom", "previous": "lasso"}));
    assert!(crate::control::dispatch(&mut app, "ui.tool.select", &json!({"tool": "nope"})).is_err());
    app.sent.push(Msg::View(ViewMsg::SelectTool("draw")));
    app.drain();
    assert_eq!(app.tools.toolbox.base_id(), "draw", "a rail pick is the toolbox's tool");
    shell(&mut app, "tool.drawCircle", json!({}));
    assert_eq!(app.view.tool, "ellipse");
}

/// A menu command run without parameters takes its targets from the selection.
#[test]
fn menu_commands_take_their_targets_from_the_selection() {
    let mut app = edit_app();
    shell(&mut app, "selection.set", json!({"points": [[1, 0], [1, 1]]}));
    let master = app.session.font().unwrap().masters[0].id.clone();
    let filled = super::targets::with_targets(&mut app, CommandRef::new("edit.delete"));
    assert_eq!(filled.params, json!({"glyph": "A", "layer": master, "points": [[1, 0], [1, 1]]}));
    let given = CommandRef::with_params("edit.delete", json!({"glyph": "A", "points": [[0, 0]]}));
    assert_eq!(super::targets::with_targets(&mut app, given.clone()), given, "given parameters are kept");
}

/// The bridge posts what the canvas hands it in font units: a click run's second press adds a double click.
#[test]
fn the_bridge_posts_pointer_input_in_font_units() {
    let view = CanvasView::new(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0)), KPoint::new(400.0, 400.0), 2.0);
    let camera = Camera::new(view, 800.0);
    let mut bridge = ToolBridge::default();
    bridge.set_camera(camera);
    let mut cx = ToolContext::new(view.rect, None);
    let at = camera.to_screen(KPoint::new(300.0, 300.0));
    let press = ToolPointer::new(at, PointerButton::Primary, 0.0).mods(Mods::SHIFT).clicks(2);
    bridge.press(&press, &mut cx);
    bridge.release(&press, &mut cx);
    let sent = bridge.take_sent();
    let kinds: Vec<PointerKind> = sent
        .iter()
        .filter_map(|m| match m {
            Msg::Tool(ToolInput::Pointer(PointerEvent { kind, pos, mods })) => {
                assert!((pos.x - 300.0).abs() < 1e-6 && (pos.y - 300.0).abs() < 1e-6, "{pos:?}");
                assert!(mods.shift);
                Some(*kind)
            }
            _ => None,
        })
        .collect();
    assert_eq!(kinds, vec![PointerKind::Down, PointerKind::Up, PointerKind::DoubleClick]);
}

/// A slow pass can have several presses of Delete. Each goes by its own modifiers, not by another's or those held at the end.
#[test]
fn each_delete_of_a_pass_keeps_its_own_modifiers() {
    let (none, alt, shift) = (Modifiers::NONE, Modifiers { alt: true, ..Modifiers::NONE }, Modifiers { shift: true, ..Modifiers::NONE });
    let plain = || ToolKey::delete(true);
    let with_shift = || ToolKey::Kept(Chord::new(Mods::SHIFT, CKey::Delete));
    // The presses, what the canvas hands the tool for them, the modifiers at the end of the pass, and what the tools get.
    let cases = [
        (vec![none], vec![plain()], Mods::SHIFT, vec![none]),
        (vec![none, shift], vec![plain(), with_shift()], Mods::SHIFT, vec![none, shift]),
        (vec![shift, none], vec![plain(), with_shift()], Mods::NONE, vec![none, shift]),
        (vec![alt, none], vec![plain()], Mods::NONE, vec![none]),
        (vec![alt, none], vec![plain(), plain()], Mods::NONE, vec![none, alt]),
        (vec![none, none, alt], vec![plain(), plain()], Mods::NONE, vec![none, alt]),
        (vec![], vec![plain()], Mods::ALT, vec![alt]),
        (vec![], vec![plain()], Mods::SHIFT, vec![none]),
    ];
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0));
    for (n, (pressed, keys, end, expected)) in cases.into_iter().enumerate() {
        let mut bridge = ToolBridge::default();
        bridge.set_presses(pressed.into_iter().map(|mods| (Key::Delete, mods)).collect());
        let mut cx = ToolContext::new(rect, None);
        cx.mods = end;
        for key in &keys {
            assert!(CanvasTool::key(&mut bridge, key, &mut cx), "case {n}");
        }
        let sent = bridge.take_sent();
        let got: Vec<Modifiers> = sent
            .iter()
            .filter_map(|m| if let Msg::Tool(ToolInput::Key(KeyEvent { key: Key::Delete, mods, .. })) = m { Some(*mods) } else { None })
            .collect();
        assert_eq!(got, expected, "case {n}");
    }
}

/// Glyph A's layer `id`.
fn layer_by_id(app: &GlyphCraftApp, id: &str) -> Layer {
    app.session.font().unwrap().glyph("A").unwrap().layers.iter().find(|l| l.id == id).unwrap().clone()
}

fn node_of(layer: &Layer, shape: usize, n: usize) -> (f64, f64) {
    match layer.shapes.get(shape) {
        Some(Shape::Path(p)) => (p.nodes[n].x, p.nodes[n].y),
        other => panic!("shape {shape} is not a path: {other:?}"),
    }
}

/// [`edit_app`] with one more layer of glyph A: a copy of the first master's layer under `id`, its paths 40 units to
/// the right (the square's node 2 at (340, 300)), changed by `make` (which may also change the font) before it is
/// added, all in one edit.
fn with_shifted_layer(id: &str, make: impl FnOnce(&mut glyphcraft_engine::model::Font, &mut Layer)) -> GlyphCraftApp {
    let mut app = edit_app();
    let id = id.to_string();
    app.session
        .edit("setup", |font| {
            let first = font.masters[0].id.clone();
            let mut layer = font.glyph("A").unwrap().layer(&first).unwrap().clone();
            layer.id = id.clone();
            for shape in &mut layer.shapes {
                if let Shape::Path(p) = shape {
                    for n in &mut p.nodes {
                        n.x += 40.0;
                    }
                }
            }
            make(font, &mut layer);
            font.glyph_mut("A")?.layers.push(layer);
            Ok(())
        })
        .unwrap();
    app.drain();
    app
}

/// Drags node 2 of the square from (340, 300) to (390, 330) with the Select tool; asserts that only layer `id`
/// changed, that the drag is one undo step and that undo restores the layer.
fn drag_lands_on(app: &mut GlyphCraftApp, id: &str) {
    let first = app.session.font().unwrap().masters[0].id.clone();
    let (before, master_before) = (layer_by_id(app, id), layer_by_id(app, &first));
    assert_eq!(super::target(&app.session, &app.view).unwrap().layer, id, "the tools edit the picked layer");
    assert_eq!(app.models.canvas.glyph.as_ref().unwrap().layer.shapes, before.shapes, "the canvas draws the picked layer");
    let steps = undo_steps(app);
    pointer(app, json!([{"kind": "move", "x": 340, "y": 300}, {"kind": "down", "x": 340, "y": 300}]));
    assert_eq!(selection(app), json!({"points": [[0, 2]]}), "the press hits the picked layer's node");
    pointer(app, json!([{"kind": "drag", "x": 370, "y": 310}, {"kind": "drag", "x": 390, "y": 330}, {"kind": "up", "x": 390, "y": 330}]));
    assert_eq!(undo_steps(app), steps + 1, "the drag is one undo step");
    assert_eq!(node_of(&layer_by_id(app, id), 0, 2), (390.0, 330.0));
    assert_eq!(layer_by_id(app, &first), master_before, "the first master's layer is untouched");
    let filled = super::targets::with_targets(app, CommandRef::new("edit.delete"));
    assert_eq!(filled.params["layer"], json!(id), "menu commands target the picked layer");
    run(app, "edit.undo", json!({}));
    assert_eq!(layer_by_id(app, id), before, "undo restores the picked layer");
    assert_eq!(layer_by_id(app, &first), master_before);
}

/// A second master's layer picked in the Layers panel is the one the canvas draws and the tools hit and edit;
/// `view.selectMaster` makes that master's layer the edited one too, and picking the first master's row goes back.
#[test]
fn the_tools_edit_the_master_layer_picked_in_the_layers_panel() {
    let mut app = with_shifted_layer("m02", |font, layer| {
        let mut m = font.default_master().unwrap().clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        Arc::make_mut(&mut font.masters).push(m);
        let others: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).filter(|n| n != "A").collect();
        for name in others {
            font.glyph_mut(&name).unwrap().layers.push(Layer::new("m02", 600.0));
        }
        layer.master = "m02".into();
    });
    shell(&mut app, "layers.select", json!({"layer": "m02"}));
    drag_lands_on(&mut app, "m02");
    assert_eq!(app.models.canvas.glyph.as_ref().unwrap().master, "m02", "the metric lines are the picked master's");

    let first = app.session.font().unwrap().masters[0].id.clone();
    shell(&mut app, "layers.select", json!({"layer": first}));
    assert_eq!(super::target(&app.session, &app.view).unwrap().layer, first);
    shell(&mut app, "view.selectMaster", json!({"master": "m02"}));
    drag_lands_on(&mut app, "m02");
}

/// A Color Palette layer picked in the Layers panel is the one the tools edit.
#[test]
fn the_tools_edit_a_colour_layer_picked_in_the_layers_panel() {
    let mut app = with_shifted_layer("c1", |_, layer| layer.info.attrs.color_palette = Some(glyphcraft_engine::model::PaletteEntry::Index(0)));
    shell(&mut app, "layers.select", json!({"layer": "c1"}));
    drag_lands_on(&mut app, "c1");
}

/// While Font View shows, no key reaches the edit view's tools: the arrows, Delete and Return leave the edited
/// glyph's outline and selection as they were, with or without a window to hand them to.
#[test]
fn keys_change_no_outline_while_font_view_shows() {
    let mut app = edit_app();
    shell(&mut app, "selection.set", json!({"points": [[0, 2]]}));
    let before = layer(&app);
    shell(&mut app, "fontView.show", json!({}));
    for key in ["ArrowRight", "ArrowUp", "Delete", "Backspace", "Return", "Home"] {
        let reply = crate::control::dispatch(&mut app, "ui.key", &json!({ "key": key }));
        assert!(reply.is_err(), "{key}: Font View's keys need the window, the tools never take them: {reply:?}");
    }
    let shifted = crate::control::dispatch(&mut app, "ui.key", &json!({"key": "ArrowLeft", "shift": true}));
    assert!(shifted.is_err(), "{shifted:?}");
    assert_eq!(layer(&app), before, "no key moved or removed a node");
    assert_eq!(selection(&app), json!({"points": [[0, 2]]}));

    let mut t = crate::testing::TestApp::with(Session::with_document());
    t.app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
    t.app.drain();
    run(&mut t.app, "path.addRectangle", json!({"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200}));
    shell(&mut t.app, "selection.set", json!({"points": [[0, 2]]}));
    let before = layer(&t.app);
    t.app.fire(CommandRef::new("fontView.show"));
    t.frame();
    assert!(t.app.font_view_shows());
    let reply = t.ok("ui.key", json!({"key": "ArrowRight"}));
    assert_eq!((reply["handled"].as_bool(), reply["fontView"].as_bool()), (Some(true), Some(true)), "{reply}");
    t.ok("ui.key", json!({"key": "Delete"}));
    assert_eq!(layer(&t.app), before, "the arrows and Delete went to Font View, not to the outline");
    assert!(t.app.dialogs.open.is_none(), "nothing in Font View had the keyboard, so nothing asked to remove a glyph");
}

/// Glyph A of [`edit_app`] with `_corner.one` on the square's bottom-left node (hint 0) and bottom-right node (hint 1).
fn corner_app() -> GlyphCraftApp {
    let mut app = edit_app();
    run(&mut app, "glyph.newGlyph", json!({"name": "_corner.one"}));
    let nodes = json!([{"x": 0, "y": 50}, {"x": -50, "y": 50}, {"x": -50, "y": 0}, {"x": 25, "y": 0}]);
    run(&mut app, "path.addPath", json!({"glyph": "_corner.one", "closed": false, "nodes": nodes}));
    run(&mut app, "cornerComponent.add", json!({"glyph": "A", "points": [[0, 0], [0, 1]], "corner": "_corner.one"}));
    app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
    app.drain();
    app.view.canvas = CanvasView::new(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0)), KPoint::new(400.0, 400.0), 1.0);
    app
}

/// The middle of the first segment of corner `hint`'s own fitted outline, in font units.
fn corner_point(app: &GlyphCraftApp, hint: usize) -> (f64, f64) {
    use glyphcraft_geom::ParamCurve as _;
    let font = app.session.font().unwrap();
    let scene = super::scene(font, app.session.glyph_data().ok().as_deref(), &app.view, None).unwrap();
    let mark = scene.attachments.iter().find(|m| m.hint == hint).expect("the corner is fitted");
    let p = mark.outline.segments().next().expect("the corner has an outline").eval(0.5);
    (p.x, p.y)
}

fn click(app: &mut GlyphCraftApp, (x, y): (f64, f64), mods: Value) {
    pointer(app, json!([{"kind": "down", "x": x, "y": y, "mods": mods}, {"kind": "up", "x": x, "y": y, "mods": mods}]));
}

fn corner_names(app: &GlyphCraftApp) -> Vec<String> {
    use glyphcraft_engine::model::corner::corner_hint;
    layer(app).info.hints.iter().filter_map(|h| corner_hint(h).ok().flatten()).map(|c| c.name).collect()
}

/// A click on a corner's fitted outline selects it and Shift-click adds a second; Delete removes both in one undo
/// step, as `edit.delete` with `hints` does (`corner.highlightAndSelection`).
#[test]
fn corners_are_selected_by_click_and_deleted_like_the_command() {
    let mut app = corner_app();
    assert_eq!(corner_names(&app).len(), 2);
    let first = corner_point(&app, 0);
    click(&mut app, first, json!([]));
    assert_eq!(selection(&app), json!({"hints": [0]}));
    let second = corner_point(&app, 1);
    click(&mut app, second, json!(["shift"]));
    assert_eq!(selection(&app), json!({"hints": [0, 1]}));
    // The corners keep their selection through a frame of the tools.
    super::apply::sync(&mut app);
    assert_eq!(selection(&app), json!({"hints": [0, 1]}));

    let steps = undo_steps(&app);
    // The Select tool takes Delete and runs `edit.delete` itself, so the reply names no shortcut command.
    let r = call(&mut app, "ui.key", json!({"key": "Delete"}));
    assert_eq!(r["handled"], true, "{r}");
    assert!(app.status.is_empty(), "{}", app.status);
    assert_eq!(undo_steps(&app), steps + 1, "one undo step");
    assert!(corner_names(&app).is_empty());
    let mut headless = corner_app();
    run(&mut headless, "edit.delete", json!({"glyph": "A", "hints": [0, 1]}));
    assert_eq!(layer(&app), layer(&headless), "the key gives the font the command gives");
}

/// Copy with a corner selected copies the corner; Paste with two other nodes selected puts it on both, as `edit.copy`
/// with `corners` and `edit.paste` with `points` do (`corner.copyPasteOntoNodes`). Mirroring from the menu flips the
/// selected corner (`corner.mirrorViaPalette`).
/// Paste Attributes waits for the clipboard's text and goes onto the canvas selection.
#[test]
fn copied_attributes_paste_onto_the_selection() {
    use crate::app::clipboard::{self, PasteKind};
    let mut app = corner_app();
    let copied = app.session.execute("edit.copyAttributes", &json!({"glyph": "A", "points": [[0, 2]]})).unwrap();
    let text = copied["text"].as_str().unwrap_or_else(|| panic!("{copied}")).to_string();
    let waiting = clipboard::fired(&mut app, craft::ui::runtime::commands::CommandRef::new("edit.pasteAttributes"));
    assert!(waiting.is_none() && app.clipboard.request == Some(PasteKind::Attributes));
    app.clipboard.request = None;
    shell(&mut app, "selection.set", json!({"points": [[0, 2], [0, 3]]}));
    clipboard::paste(&mut app, &text, PasteKind::Attributes);
    match app.sent.last() {
        Some(crate::app::Msg::Run(c)) => {
            assert_eq!((c.id.as_str(), &c.params["points"]), ("edit.pasteAttributes", &json!([[0, 2], [0, 3]])));
        }
        other => panic!("expected edit.pasteAttributes, got {other:?}"),
    }
}

#[test]
fn a_copied_corner_pastes_onto_selected_nodes_and_mirrors_in_place() {
    let mut app = corner_app();
    let first = corner_point(&app, 0);
    click(&mut app, first, json!([]));
    assert_eq!(selection(&app), json!({"hints": [0]}));
    let r = call(&mut app, "ui.key", json!({"key": "c", "cmd": true}));
    assert_eq!(r["command"], "edit.copy", "{r}");
    let text = app.clipboard.out.clone().expect("the copy reached the clipboard");
    assert!(text.contains("glyphcraft-corners"), "{text}");

    shell(&mut app, "selection.set", json!({"points": [[0, 2], [0, 3]]}));
    crate::app::clipboard::paste(&mut app, &text, crate::app::clipboard::PasteKind::Paste);
    app.drain();
    assert!(app.status.is_empty(), "{}", app.status);
    assert_eq!(corner_names(&app).len(), 4, "the two top nodes hold the pasted corner");
    let mut headless = corner_app();
    let copied = headless.session.execute("edit.copy", &json!({"glyph": "A", "corners": [0]})).unwrap()["json"].as_str().unwrap().to_string();
    run(&mut headless, "edit.paste", json!({"glyph": "A", "json": copied, "points": [[0, 2], [0, 3]]}));
    assert_eq!(layer(&app).info.hints, layer(&headless).info.hints, "the paste gives the font the commands give");

    shell(&mut app, "selection.set", json!({"hints": [0]}));
    let filled = super::targets::with_targets(&mut app, CommandRef::new("transform.mirrorHorizontal"));
    let master = app.session.font().unwrap().masters[0].id.clone();
    assert_eq!(filled.params, json!({"glyph": "A", "layer": master, "corners": [0]}));
    run(&mut app, "transform.mirrorHorizontal", filled.params);
    let font = app.session.font().unwrap();
    let hint = font.glyph("A").unwrap().layer(&master).unwrap().info.hints[0].clone();
    let corner = glyphcraft_engine::model::corner::corner_hint(&hint).unwrap().unwrap();
    assert!(corner.scale.x < 0.0, "the corner is mirrored: {:?}", corner.scale);
}

/// Leaving a drawing tool adds what it has drawn, with its stroke, to the layer as it is then, also when an Undo came
/// just before in the same pass.
#[test]
fn a_tool_left_right_after_undo_strokes_the_path_it_adds() {
    let mut app = edit_app();
    app.sent.push(Msg::View(ViewMsg::SelectTool("spiro")));
    app.drain();
    shell(&mut app, "tool.options", json!({"asStroke": true, "stroke": 40}));
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 700, "y": 500, "width": 50, "height": 50}));
    for (x, y) in [(400.0, 500.0), (500.0, 600.0), (600.0, 500.0)] {
        press_and_release(&mut app, x, y);
    }
    app.sent.push(Msg::run("edit.undo", json!({})));
    app.sent.push(Msg::View(ViewMsg::SelectTool("select")));
    app.drain();
    assert!(app.status.is_empty(), "{}", app.status);
    match layer(&app).shapes.as_slice() {
        [_, _, Shape::Path(drawn)] => assert_eq!(drawn.info.attrs.stroke_width, Some(Dimension::Number(40.0))),
        other => panic!("the square, the line and the drawn path: {other:?}"),
    }
}

/// While a glyph is open inside a letter, the pointer and the arrows go by what one sees, and the anchor it hangs by stays.
#[test]
fn a_glyph_open_inside_a_letter_is_worked_on_where_it_stands() {
    let mut app = edit_app();
    run(&mut app, "anchor.add", json!({"glyph": "A", "name": "_top", "x": 500, "y": 500}));
    let by = Affine::new([-1.0, 0.0, 0.0, 1.0, 900.0, 0.0]);
    let plain = super::apply::camera(&app);
    app.view.placed = Some(Placed { root: "Aacute".into(), path: Vec::new(), glyph: "A".into(), by, hangs: vec!["_top".into()] });
    let at = super::apply::camera(&app).to_screen(KPoint::new(300.0, 300.0));
    assert_eq!(at, plain.to_screen(KPoint::new(600.0, 300.0)), "mirrored about x = 450");
    let to = at + vec2(40.0, 0.0);
    pointer(
        &mut app,
        json!([
            {"kind": "down", "x": at.x, "y": at.y, "space": "screen"},
            {"kind": "drag", "x": to.x, "y": to.y, "space": "screen"},
            {"kind": "up", "x": to.x, "y": to.y, "space": "screen"},
        ]),
    );
    assert_eq!(selection(&app), json!({"points": [[0, 2]]}));
    assert_eq!(node(&app, 0, 2), (260.0, 300.0), "right on the screen is left in the glyph");
    call(&mut app, "ui.key", json!({"key": "ArrowLeft"}));
    assert_eq!(node(&app, 0, 2), (261.0, 300.0));
    let press = json!([{"kind": "down", "x": 500, "y": 500}, {"kind": "up", "x": 500, "y": 500}]);
    pointer(&mut app, press.clone());
    assert!(app.view.selected().selection.anchors.is_empty(), "{}", selection(&app));
    app.view.placed = None;
    pointer(&mut app, press);
    assert_eq!(selection(&app), json!({"anchors": ["_top"]}));
}
