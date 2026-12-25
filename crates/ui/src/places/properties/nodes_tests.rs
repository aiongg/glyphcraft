//! Nodes and handles, changed in Properties the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::kurbo::{Point, Shape as _};
use craft::ui::runtime::commands::CommandRef;
use egui::{PointerButton, vec2};
use glyphcraft_model::{Layer, PaletteEntry, Path, Shape};
use glyphcraft_tools::{Item, Modifiers, PointerEvent, PointerKind, Selection};
use serde_json::{Value, json};

use crate::app::{Msg, Preview};
use crate::canvas::camera::Camera;
use crate::canvas::tools::ToolInput;
use crate::places::testing::{drag, found, go, masters, reveal, started, steps};
use crate::testing::TestApp;

/// Edit at n, a box from (50, 0) to (450, 500) in both masters, in a window high enough for the whole of Properties, which
/// stands alone in its column.
fn edit() -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t.frames.screen(vec2(1440.0, 2400.0));
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.layers"}}));
    t.frames(6);
    t
}

/// n in a master.
fn layer(t: &TestApp, master: usize) -> &Layer {
    let font = t.app.session.font().unwrap();
    font.glyph("n").unwrap().layer(&font.masters[master].id).unwrap()
}

/// The first path of n in a master.
fn path(t: &TestApp, master: usize) -> &Path {
    let Shape::Path(path) = &layer(t, master).shapes[0] else { panic!("no path") };
    path
}

/// The nodes and handles of the first path of n in a master.
fn drawn(t: &TestApp, master: usize) -> Vec<(f64, f64)> {
    path(t, master).nodes.iter().map(|n| (n.x, n.y)).collect()
}

fn counts(t: &TestApp) -> [usize; 2] {
    [0, 1].map(|master| path(t, master).nodes.len())
}

/// The point of n that stands at (x, y).
fn point(t: &TestApp, x: f64, y: f64) -> Item {
    Item::Point(0, drawn(t, 0).iter().position(|at| *at == (x, y)).unwrap())
}

fn hold(t: &mut TestApp, items: impl IntoIterator<Item = Item>) {
    t.app.select(Selection::from_items(items));
    t.frames(4);
}

fn hold_at(t: &mut TestApp, x: f64, y: f64) {
    let item = point(t, x, y);
    hold(t, [item]);
}

fn selected(t: &TestApp, x: f64, y: f64) -> bool {
    t.app.view.selected().selection == Selection::from_items([point(t, x, y)])
}

/// The highest control named `name` in the panels at the right, scrolled to where it shows; `field` asks for a number.
fn control(t: &mut TestApp, name: &str, field: bool) -> Value {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let at = |e: &Value, side: usize| e["rect"][side].as_f64().unwrap_or(f64::MIN);
    let kind = |e: &Value| if field { e["role"] == "spinButton" } else { !["spinButton", "slider", "label"].iter().any(|role| e["role"] == *role) };
    let fits = |e: &&Value| e["label"] == name && at(e, 0) > 1100.0 && kind(e);
    let found = all["elements"].as_array().unwrap().iter().filter(fits).min_by(|a, b| at(a, 1).total_cmp(&at(b, 1)));
    let id = found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].clone();
    reveal(t, &id);
    id
}

fn tap(t: &mut TestApp, name: &str) {
    let id = control(t, name, false);
    t.ok("ui.click", json!({"element": id}));
    t.frames(6);
}

fn enter(t: &mut TestApp, name: &str, text: &str) {
    let id = control(t, name, true);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(6);
}

fn every_master(t: &mut TestApp, on: bool) {
    t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": on}}));
    t.frames(4);
}

#[test]
fn a_corner_between_lines_gets_both_handles_at_once_and_stays_selected() {
    let mut t = edit();
    hold_at(&mut t, 450.0, 0.0);
    let before = steps(&t);
    tap(&mut t, "Smooth node");
    assert_eq!((counts(&t), steps(&t)), ([8, 8], before + 1));
    assert!(selected(&t, 450.0, 0.0));
    assert!(found(&mut t, "Curvature").is_some(), "the form of a smooth node");
    tap(&mut t, "Corner node");
    assert_eq!(counts(&t), [8, 8], "a corner keeps its handles");
}

/// With Edit All Masters off the length and the angle are those of one master; the handle itself is in both.
#[test]
fn a_handle_is_added_set_and_deleted_beside_a_node() {
    let mut t = edit();
    hold_at(&mut t, 450.0, 0.0);
    tap(&mut t, "Add Handle");
    assert_eq!(counts(&t), [6, 6], "the segment before the node is a curve");
    assert!(selected(&t, 450.0, 0.0));
    let bold = drawn(&t, 1);
    enter(&mut t, "Length of incoming handle", "100");
    assert!(drawn(&t, 0).contains(&(350.0, 0.0)), "{:?}", drawn(&t, 0));
    enter(&mut t, "Handle angle", "90");
    assert!(drawn(&t, 0).contains(&(450.0, 100.0)), "{:?}", drawn(&t, 0));
    assert_eq!(drawn(&t, 1), bold);
    tap(&mut t, "Delete Handle");
    assert_eq!(counts(&t), [4, 4]);
    assert!(selected(&t, 450.0, 0.0));
}

#[test]
fn a_position_that_is_dragged_is_one_step() {
    let mut t = edit();
    hold_at(&mut t, 450.0, 500.0);
    let before = steps(&t);
    let id = control(&mut t, "Horizontal position", true);
    let at = crate::control::shown_at(&t.app, &id).unwrap();
    drag(&mut t, PointerButton::Primary, at, at + vec2(20.0, 0.0));
    assert!(drawn(&t, 0).contains(&(470.0, 500.0)), "{:?}", drawn(&t, 0));
    assert_eq!(steps(&t), before + 1);
}

/// Another kind goes to both masters and leaves the corner selected; its size goes to the master in use, to both with Edit All
/// Masters; Sharp gives the corner back.
#[test]
fn a_corner_is_cut_and_gets_another_size_later() {
    let mut t = edit();
    let (sharp, before) = (drawn(&t, 0), steps(&t));
    hold_at(&mut t, 450.0, 500.0);
    tap(&mut t, "Round corner");
    assert_eq!((counts(&t), steps(&t), t.app.view.selected().selection.len()), ([7, 7], before + 1, 2), "both masters have it, and it is selected");
    enter(&mut t, "Corner size", "60");
    let (large, other) = (drawn(&t, 0), drawn(&t, 1));

    // Let go of, and taken by one of its two nodes.
    hold(&mut t, []);
    let arc = path(&t, 0).segments().into_iter().find(|seg| !seg.is_line()).unwrap();
    hold(&mut t, [Item::Point(0, arc.start)]);
    enter(&mut t, "Corner size", "30");
    assert_ne!(drawn(&t, 0), large);
    assert_eq!(drawn(&t, 1), other, "the master in use alone");
    every_master(&mut t, true);
    hold(&mut t, [Item::Point(0, arc.end)]);
    enter(&mut t, "Corner size", "60");
    assert_eq!(drawn(&t, 0), large);
    // Half of the shorter side is 200: more gives no more.
    enter(&mut t, "Corner size", "900");
    assert!(drawn(&t, 0).contains(&(250.0, 500.0)) && drawn(&t, 0).contains(&(450.0, 300.0)), "{:?}", drawn(&t, 0));
    tap(&mut t, "Sharp corner");
    assert_eq!((counts(&t), drawn(&t, 0)), ([4, 4], sharp));
    assert!(selected(&t, 450.0, 500.0));
}

/// Cmd+A in the field of the size selects what stands in it, and what is typed goes into the field.
#[test]
fn a_size_is_selected_and_typed_over() {
    let mut t = edit();
    hold_at(&mut t, 450.0, 500.0);
    tap(&mut t, "Round corner");
    enter(&mut t, "Corner size", "30");
    let wanted = drawn(&t, 0);
    enter(&mut t, "Corner size", "60");
    let id = control(&mut t, "Corner size", true);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
    t.ok("ui.key", json!({"key": "A", "cmd": true}));
    t.frames(2);
    t.ok("ui.text", json!({"text": "30"}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(6);
    assert_eq!(drawn(&t, 0), wanted);
}

/// A change a panel has open stays open while a modifier key is pressed for a field and the pointer goes over the canvas; a
/// press on the canvas makes it.
#[test]
fn what_only_passes_by_leaves_an_open_change_open() {
    let mut t = edit();
    let master = t.app.session.font().unwrap().masters[0].id.clone();
    let before = steps(&t);
    let move_node = CommandRef::with_params("selection.setPosition", json!({"glyph": "n", "layer": master, "points": [[0, 0]], "x": 40}));
    t.app.sent.push(Msg::Change(Preview::Begin("Move".into())));
    t.app.sent.push(Msg::Change(Preview::Update(move_node)));
    t.frames(2);
    let event = |kind| ToolInput::Pointer(PointerEvent { kind, pos: Point::new(900.0, 900.0), mods: Modifiers::NONE });
    for input in [ToolInput::Modifiers(Modifiers { cmd: true, ..Modifiers::NONE }), event(PointerKind::Move)] {
        t.app.sent.push(Msg::Tool(input));
        t.frames(2);
        assert!(t.app.session.interaction().is_some() && steps(&t) == before, "{input:?}");
    }
    t.app.sent.push(Msg::Tool(event(PointerKind::Down)));
    t.frames(2);
    assert_eq!(steps(&t), before + 1);
}

/// The shapes to begin with come into the font in the step that hangs them.
#[test]
fn a_corner_gets_a_shape_that_is_flipped_and_removed() {
    let mut t = edit();
    hold_at(&mut t, 50.0, 0.0);
    let before = steps(&t);
    tap(&mut t, "Add Corner Shape");
    tap(&mut t, "Slab serif");
    assert_eq!(steps(&t), before + 1);
    let hints = |t: &TestApp| [0, 1].map(|master| layer(t, master).info.hints.len());
    assert_eq!(hints(&t), [1, 1]);
    let font = t.app.session.font().unwrap();
    let serif = font.glyph("_corner.slabSerif").unwrap();
    assert!(font.masters.iter().all(|m| serif.layer(&m.id).unwrap().shapes.len() == 1), "drawn in every master");
    assert!(selected(&t, 50.0, 0.0));

    tap(&mut t, "Flip Horizontal");
    let scale = |t: &TestApp, master: usize| {
        let hint = glyphcraft_model::corner::corner_hint(&layer(t, master).info.hints[0]).unwrap().unwrap();
        (hint.scale.x, hint.scale.y)
    };
    assert_eq!((scale(&t, 0), scale(&t, 1)), ((-1.0, 1.0), (-1.0, 1.0)));
    assert!(selected(&t, 50.0, 0.0));
    tap(&mut t, "Remove Corner Shape");
    assert_eq!(hints(&t), [0, 0]);
}

/// Decompose Corner Shape makes nodes of the shape in every master, in one step.
#[test]
fn a_corner_shape_becomes_nodes_in_every_master() {
    let mut t = edit();
    hold_at(&mut t, 50.0, 0.0);
    tap(&mut t, "Add Corner Shape");
    tap(&mut t, "Slab serif");
    let before = steps(&t);
    let nodes = [drawn(&t, 0).len(), drawn(&t, 1).len()];
    tap(&mut t, "Decompose Corner Shape");
    assert_eq!(steps(&t), before + 1);
    for master in [0, 1] {
        assert!(layer(&t, master).info.hints.is_empty() && drawn(&t, master).len() > nodes[master], "master {master}");
    }
}

/// The right foot gets the same shape as the left one, mirrored and turned with the foot, in both masters.
#[test]
fn a_shape_on_the_right_foot_is_mirrored_by_itself() {
    let mut t = edit();
    let right = drawn(&t, 0).into_iter().filter(|at| at.1 == 0.0).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    hold_at(&mut t, right.0, right.1);
    tap(&mut t, "Add Corner Shape");
    tap(&mut t, "Slab serif");
    for master in [0, 1] {
        let hint = glyphcraft_model::corner::corner_hint(&layer(&t, master).info.hints[0]).unwrap().unwrap();
        assert_eq!((hint.scale.x, hint.scale.y), (-1.0, 1.0), "master {master}");
        assert_eq!(hint.alignment, glyphcraft_model::corner::CornerAlignment::Right, "master {master}");
    }
}

/// A round shape beside the box in both masters, with its first node selected.
fn round(t: &mut TestApp) {
    for master in masters(&t.app.session) {
        let params = json!({"glyph": "n", "layer": master, "x": 500, "y": 0, "width": 300, "height": 300});
        t.ok("engine.execute", json!({"command": "path.addEllipse", "params": params}));
    }
    t.frames(4);
    let node = curve(t, 0).iter().position(|(_, on)| *on).unwrap();
    hold(t, [Item::Point(1, node)]);
}

/// The points of the round shape in a master, and whether each is a node.
fn curve(t: &TestApp, master: usize) -> Vec<((f64, f64), bool)> {
    layer(t, master).path(1).unwrap().nodes.iter().map(|n| ((n.x, n.y), n.on_curve())).collect()
}

#[test]
fn a_curvature_goes_to_the_curves_at_the_node_in_one_master_or_in_all() {
    let mut t = edit();
    round(&mut t);
    let was = [curve(&t, 0), curve(&t, 1)];
    let before = steps(&t);
    enter(&mut t, "Curvature", "80");
    let differ = curve(&t, 0).iter().zip(&was[0]).filter(|(now, was)| now != was).count();
    assert_eq!(differ, 4, "both handles of the two curves");
    assert_eq!((&curve(&t, 1), steps(&t)), (&was[1], before + 1));

    // One handle has the curve it lies on.
    every_master(&mut t, true);
    let handle = curve(&t, 0).iter().position(|(_, on)| !on).unwrap();
    hold(&mut t, [Item::Point(1, handle)]);
    enter(&mut t, "Curvature", "40");
    assert_eq!([0, 1].map(|master| curve(&t, master)[handle].0), [curve(&t, 0)[handle].0; 2]);
    assert_ne!(curve(&t, 1), was[1]);
}

/// Beside a line the handle of a smooth node keeps to the line until the lock is opened.
#[test]
fn a_locked_handle_takes_a_length_and_an_unlocked_one_an_angle() {
    let mut t = edit();
    hold_at(&mut t, 450.0, 0.0);
    tap(&mut t, "Add Handle");
    tap(&mut t, "Smooth node");
    let node = path(&t, 0).nodes.iter().position(|n| (n.x, n.y) == (450.0, 0.0)).unwrap();
    let handle = path(&t, 0).segments().iter().find(|seg| seg.end == node).unwrap().handles[1];
    hold(&mut t, [Item::Point(0, handle)]);
    enter(&mut t, "Handle length", "100");
    assert_eq!(drawn(&t, 0)[handle], (450.0, -100.0));

    tap(&mut t, "Lock handle angle");
    assert!(!path(&t, 0).nodes[node].smooth);
    assert_eq!(t.app.view.selected().selection, Selection::from_items([Item::Point(0, handle)]));
    enter(&mut t, "Handle angle", "180");
    assert_eq!(drawn(&t, 0)[handle], (350.0, 0.0));
}

/// Only the masters that are checked take what is changed, and the head says how many they are.
#[test]
fn a_node_in_all_masters_goes_to_the_ones_that_are_checked() {
    let mut t = edit();
    every_master(&mut t, true);
    hold_at(&mut t, 450.0, 0.0);
    let Item::Point(_, node) = point(&t, 450.0, 0.0) else { panic!() };
    let says = |t: &TestApp, words: &str| t.frames.texts().iter().any(|run| run.text == words);
    assert!(says(&t, "All masters"));
    let was = drawn(&t, 1);
    tap(&mut t, "Bold");
    assert!(says(&t, "1 of 2 masters"));
    enter(&mut t, "Horizontal position", "430");
    assert_eq!((drawn(&t, 0)[node].0, &drawn(&t, 1)), (430.0, &was));

    // Values that differ show a dash, and a number that is typed goes to all.
    tap(&mut t, "Bold");
    let before = steps(&t);
    enter(&mut t, "Horizontal position", "440");
    assert_eq!([0, 1].map(|master| drawn(&t, master)[node].0), [440.0; 2]);
    assert_eq!(steps(&t), before + 1);
}

#[test]
fn an_unchecked_master_keeps_its_nodes_in_a_drag_on_the_canvas() {
    let mut t = edit();
    every_master(&mut t, true);
    hold_at(&mut t, 450.0, 0.0);
    let Item::Point(_, node) = point(&t, 450.0, 0.0) else { panic!() };
    tap(&mut t, "Bold");
    let (was, before) = (drawn(&t, 1), steps(&t));
    let top = t.app.models.canvas.glyph.as_ref().unwrap().ascender;
    let at = Camera::new(t.app.view.canvas, top).to_screen(Point::new(450.0, 0.0));
    drag(&mut t, PointerButton::Primary, at, at + vec2(30.0, 0.0));
    assert!(drawn(&t, 0)[node].0 > 450.0);
    assert_eq!((&drawn(&t, 1), steps(&t)), (&was, before + 1));
}

/// A master whose drawing is left out between masters has no row, and keeps its nodes, also where several move.
#[test]
fn edit_all_masters_leaves_alone_a_drawing_that_is_not_used_between_them() {
    let mut t = edit();
    let leave = json!({"glyph": "n", "source": "m02", "active": false});
    t.ok("engine.execute", json!({"command": "glyph.setSourceActive", "params": leave}));
    every_master(&mut t, true);
    hold_at(&mut t, 450.0, 0.0);
    let was = drawn(&t, 1);
    assert!(t.frames.texts().iter().any(|run| run.text == "1 of 2 masters"));
    enter(&mut t, "Horizontal position", "430");
    assert!(drawn(&t, 0).contains(&(430.0, 0.0)), "{:?}", drawn(&t, 0));
    hold(&mut t, [Item::Point(0, 0), Item::Point(0, 1)]);
    let first = drawn(&t, 0);
    t.ok("ui.key", json!({"key": "ArrowRight"}));
    t.frames(4);
    assert_ne!(drawn(&t, 0), first);
    assert_eq!(drawn(&t, 1), was);

    // Corners are cut there too, so that it still matches, but keep their size.
    tap(&mut t, "Round corner");
    assert_eq!(counts(&t)[0], counts(&t)[1]);
    let (first, was) = (drawn(&t, 0), drawn(&t, 1));
    enter(&mut t, "Corner size", "25");
    assert_ne!(drawn(&t, 0), first);
    assert_eq!(drawn(&t, 1), was);
}

/// n with the same drawing on a layer between the masters, on a version and on a color layer.
fn with_other_drawings() -> TestApp {
    let mut t = edit();
    t.app
        .session
        .edit("other drawings", |font| {
            let mut n = font.glyph_mut("n")?;
            let first = n.layers[0].clone();
            for id in ["between", "version", "color"] {
                let mut layer = first.clone();
                layer.id = id.into();
                match id {
                    "between" => layer.info.attrs.coordinates = glyphcraft_model::PerAxis::as_read(vec![Some(500.0)]),
                    "color" => layer.info.attrs.color_palette = Some(PaletteEntry::Index(0)),
                    _ => {}
                }
                n.layers.push(layer);
            }
            Ok(())
        })
        .unwrap();
    t.frames(4);
    t
}

/// The other direction for the first path of n.
fn turn(t: &mut TestApp) {
    let area = path(t, 0).to_bez().unwrap().area();
    tap(t, if area > 0.0 { "Clockwise" } else { "Counterclockwise" });
}

/// A change in Properties: its name, whether it is for a whole path, whether it goes to all that blend with the switch off
/// too, and how it is made.
type Change = (&'static str, bool, bool, fn(&mut TestApp));

/// What is changed on a version or a color layer goes to that drawing and no other, whatever Edit All Masters says. On a
/// master's it goes to every drawing the font blends when the switch is on, or when they would no longer blend, and from an
/// intermediate layer only then.
#[test]
fn a_change_stays_on_a_drawing_that_is_no_masters() {
    let changes: [Change; 4] = [
        ("X", false, false, |t| enter(t, "Horizontal position", "430")),
        ("smooth between two lines", false, true, |t| tap(t, "Smooth node")),
        ("subtract", true, false, |t| tap(t, "Subtract from glyph")),
        ("direction", true, true, turn),
    ];
    let shapes = |t: &TestApp| -> Vec<(String, Vec<Shape>)> {
        let n = t.app.session.font().unwrap().glyph("n").unwrap();
        n.layers.iter().map(|layer| (layer.id.clone(), layer.shapes.clone())).collect()
    };
    for held in ["master", "between", "version", "color"] {
        for on in [false, true] {
            let mut t = with_other_drawings();
            let all = masters(&t.app.session);
            let own = if held == "master" { all[0].as_str() } else { held };
            go(&mut t, json!({"place": "edit", "glyph": "n", "layer": own}));
            every_master(&mut t, on);
            for (name, whole, always, change) in changes {
                let item = if whole { Item::Shape(0) } else { point(&t, 450.0, 0.0) };
                hold(&mut t, [item]);
                let before = shapes(&t);
                change(&mut t);
                let after = shapes(&t);
                let changed: Vec<&str> = before.iter().zip(&after).filter(|(was, now)| was != now).map(|(was, _)| was.0.as_str()).collect();
                let blends = always && matches!(held, "master" | "between") || on && held == "master";
                let expected = if blends { vec![all[0].as_str(), all[1].as_str(), "between"] } else { vec![own] };
                assert_eq!(changed, expected, "{name} on {held}, the switch {on}");
                t.ok("engine.execute", json!({"command": "edit.undo"}));
                t.frames(4);
                assert_eq!(shapes(&t), before, "{name} on {held}: one step");
            }
        }
    }
}

/// A double click on the arc of a round corner selects the corner, on another segment the whole path.
#[test]
fn a_double_click_on_a_cut_corner_selects_both_its_nodes() {
    let mut t = edit();
    hold_at(&mut t, 450.0, 500.0);
    tap(&mut t, "Round corner");
    enter(&mut t, "Corner size", "100");
    let corner = t.app.view.selected().selection.clone();
    hold(&mut t, []);
    let mut twice = |x: f64, y: f64| {
        for kind in [PointerKind::Down, PointerKind::Up, PointerKind::DoubleClick] {
            let event = PointerEvent { kind, pos: Point::new(x, y), mods: Modifiers::NONE };
            crate::canvas::tools::apply::input(&mut t.app, ToolInput::Pointer(event));
        }
        t.app.view.selected().selection.clone()
    };
    // The middle of an arc of 100 about (350, 400).
    let half = 100.0 * std::f64::consts::FRAC_1_SQRT_2;
    assert_eq!(twice(350.0 + half, 400.0 + half), corner);
    assert_eq!(corner.points.len(), 2);
    assert!(twice(50.0, 250.0).points.len() > 2);
}

/// The switch "Super-smooth" changes the nodes that are selected in every master, and is off beside a line.
#[test]
fn super_smooth_is_a_switch_beside_the_kind_of_a_node() {
    let mut t = edit();
    every_master(&mut t, true);
    round(&mut t);
    let marked = |t: &TestApp| [0, 1].map(|m| layer(t, m).path(1).unwrap().nodes.iter().filter(|n| n.is_super_smooth()).count());
    let before = (steps(&t), curve(&t, 0), t.app.view.selected().selection.clone());
    tap(&mut t, "Super-smooth");
    assert_eq!((marked(&t), steps(&t)), ([1, 1], before.0 + 1));
    assert_eq!((curve(&t, 0), t.app.view.selected().selection.clone()), (before.1, before.2), "no point moves and the node stays selected");

    let nodes: Vec<Item> = curve(&t, 0).iter().enumerate().filter(|(_, (_, on))| *on).map(|(n, _)| Item::Point(1, n)).collect();
    hold(&mut t, nodes[..2].iter().cloned());
    tap(&mut t, "Super-smooth");
    assert_eq!(marked(&t), [2, 2], "of two that differ the other one changes");
    assert_eq!(t.app.view.selected().selection, Selection::from_items(nodes[..2].iter().cloned()), "both stay selected");
    tap(&mut t, "Super-smooth");
    assert_eq!(marked(&t), [0, 0]);

    let enabled = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Super-smooth").unwrap()["enabled"].clone()
    };
    assert_eq!(enabled(&mut t), true);
    hold_at(&mut t, 450.0, 0.0);
    assert_eq!(enabled(&mut t), false, "a corner of the box is between two lines");
}

/// Enter goes by the modifiers it was pressed with, also when the keys are up again before the window draws: with Alt and
/// Shift it switches super-smooth, by itself the kind of the node.
#[test]
fn enter_keeps_the_modifiers_of_a_quick_press() {
    let mut t = edit();
    round(&mut t);
    let node = |t: &TestApp| {
        let nodes = &layer(t, 0).path(1).unwrap().nodes;
        let smooth = nodes.iter().filter(|n| n.smooth).count();
        (nodes.iter().filter(|n| n.is_super_smooth()).count(), smooth)
    };
    let (none, smooth) = node(&t);
    assert_eq!(none, 0);
    let quick = |t: &mut TestApp, modifiers: egui::Modifiers| {
        let enter = |pressed, modifiers| egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers };
        // The window's own modifiers stay as they are at the end of the pass: none.
        t.frame_with(vec![enter(true, modifiers), enter(false, egui::Modifiers::NONE)]);
        t.frames(3);
    };
    quick(&mut t, egui::Modifiers::ALT | egui::Modifiers::SHIFT);
    assert_eq!(node(&t), (1, smooth), "{}", t.app.status);
    quick(&mut t, egui::Modifiers::ALT | egui::Modifiers::SHIFT);
    assert_eq!(node(&t), (0, smooth), "{}", t.app.status);
    quick(&mut t, egui::Modifiers::NONE);
    assert_eq!(node(&t), (0, smooth - 1), "{}", t.app.status);
}

/// A super-smooth node whose handle has no length is drawn as an ordinary one, and Properties says why.
#[test]
fn a_super_smooth_node_without_a_place_says_why() {
    let mut t = edit();
    round(&mut t);
    tap(&mut t, "Super-smooth");
    let says = "1 node drawn as an ordinary one: a handle of the node has no length";
    assert!(found(&mut t, says).is_none());
    let node = curve(&t, 0).iter().position(|(_, on)| *on).unwrap();
    let master = masters(&t.app.session)[0].clone();
    t.app
        .session
        .edit("a handle", |font| {
            let mut glyph = font.glyph_mut("n")?;
            let layer = glyph.layers.iter_mut().find(|layer| layer.id == master).unwrap();
            let Shape::Path(path) = &mut layer.shapes[1] else { panic!("no path") };
            let (at, next) = (path.nodes[node].point(), (node + 1) % path.nodes.len());
            (path.nodes[next].x, path.nodes[next].y) = (at.x, at.y);
            Ok(())
        })
        .unwrap();
    t.frames(6);
    assert!(found(&mut t, says).is_some());
}
