//! Paths and several nodes in Properties, and the panel Transform, used the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::kurbo::Shape as _;
use craft::ui::runtime::commands::CommandRef;
use egui::{Event, Key, Modifiers, PointerButton, pos2, vec2};
use glyphcraft_model::{Path, Shape, node_width};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use crate::app::shortcuts;
use crate::places::testing::{drag, go, masters, rect, reveal, started, steps};
use crate::testing::TestApp;

/// Where Properties begins, from the left, and the panel that the column of icons opens over the canvas.
const PROPERTIES: f64 = 1140.0;
const OPENED: f64 = 800.0;

/// Edit at n, a box from (50, 0) to (450, 500) in both masters, in a window high enough for the whole of Properties.
fn edit() -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t.frames.screen(vec2(1440.0, 2400.0));
    run(&mut t, "infoBox.setReferencePoint", json!({"point": "bottomLeft"}));
    t
}

/// [`edit`] with the tab `tab` of the panel Transform open.
fn panel(tab: &str) -> TestApp {
    let mut t = edit();
    run(&mut t, "window.togglePanel", json!({"panel": "edit.transform"}));
    // Transform is in front, and the tab of the dock has the same name.
    if tab != "Transform" {
        tap(&mut t, tab);
    }
    t
}

fn run(t: &mut TestApp, id: &str, params: Value) {
    t.ok("engine.execute", json!({"command": id, "params": params}));
    t.frames(6);
}

/// Adds a box of 100 to n in both masters.
fn add_box(t: &mut TestApp, x: f64, y: f64) {
    for master in masters(&t.app.session) {
        run(t, "path.addRectangle", json!({"glyph": "n", "layer": master, "x": x, "y": y, "width": 100, "height": 100}));
    }
}

fn paths(t: &TestApp, master: usize) -> Vec<Path> {
    let font = t.app.session.font().unwrap();
    let layer = font.glyph("n").unwrap().layer(&font.masters[master].id).unwrap();
    layer.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path.clone()) } else { None }).collect()
}

/// The box of a path of n, as (left, bottom, width, height).
fn boxed(t: &TestApp, master: usize, nth: usize) -> (f64, f64, f64, f64) {
    let area = paths(t, master)[nth].to_bez().unwrap().bounding_box();
    (area.x0, area.y0, area.width(), area.height())
}

fn hold(t: &mut TestApp, items: impl IntoIterator<Item = Item>) {
    t.app.tools.selection = Selection::from_items(items);
    t.frames(4);
}

/// Whether `words` are painted somewhere, as the head of Properties is.
fn says(t: &TestApp, words: &str) -> bool {
    t.frames.texts().iter().any(|run| run.text == words)
}

/// The highest control called `name` right of `from`, scrolled to where it shows; `field` asks for a number,
/// which Properties and the panel over the canvas can both have.
fn control(t: &mut TestApp, name: &str, field: bool, from: f64) -> Value {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let at = |e: &Value, side: usize| e["rect"][side].as_f64().unwrap_or(f64::MIN);
    let kind = |e: &Value| if field { e["role"] == "spinButton" } else { !["spinButton", "slider", "label"].iter().any(|role| e["role"] == *role) };
    let fits = |e: &&Value| e["label"] == name && at(e, 0) > from && (!field || from >= PROPERTIES || at(e, 0) < PROPERTIES) && kind(e);
    let found = all["elements"].as_array().unwrap().iter().filter(fits).min_by(|a, b| at(a, 1).total_cmp(&at(b, 1)));
    let id = found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].clone();
    reveal(t, &id);
    id
}

/// Presses the control `name` of Properties, or of the panel that is open over the canvas where Properties has none.
fn tap(t: &mut TestApp, name: &str) {
    let open = t.app.places.as_ref().unwrap().dock.is_open(crate::shell::dock::PanelId::Own("edit.transform"));
    let id = control(t, name, false, if open { OPENED } else { PROPERTIES });
    t.ok("ui.click", json!({"element": id}));
    t.frames(6);
}

fn enter(t: &mut TestApp, name: &str, text: &str) {
    enter_from(t, name, text, PROPERTIES);
}

fn enter_from(t: &mut TestApp, name: &str, text: &str, from: f64) {
    let id = control(t, name, true, from);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(6);
}

#[test]
fn a_path_takes_a_place_and_a_size_and_a_drag_is_one_step() {
    let mut t = edit();
    hold(&mut t, [Item::Shape(0)]);
    assert!(says(&t, "4 nodes"));
    let before = steps(&t);
    enter(&mut t, "Horizontal position", "70");
    assert_eq!(boxed(&t, 0, 0), (70.0, 0.0, 400.0, 500.0));
    assert_eq!(steps(&t), before + 1);

    let id = control(&mut t, "Width", true, PROPERTIES);
    let at = crate::control::shown_at(&t.app, &id).unwrap();
    drag(&mut t, PointerButton::Primary, at, at + vec2(-50.0, 0.0));
    t.frames(4);
    let (left, _, width, height) = boxed(&t, 0, 0);
    assert!(left == 70.0 && width < 400.0 && height == 500.0, "{left} {width} {height}");
    assert_eq!(steps(&t), before + 2, "a drag is one step");
    assert_eq!(boxed(&t, 1, 0), (50.0, 0.0, 400.0, 500.0), "the other master stays while the switch is off");
}

/// An agent lists the fields once. What it sets is taken as typed: a sign makes a change of it.
#[test]
fn an_agent_sets_both_places_of_a_path_one_as_a_change() {
    let mut t = edit();
    hold(&mut t, [Item::Shape(0)]);
    let fields = ["Horizontal position", "Vertical position"].map(|name| control(&mut t, name, true, PROPERTIES));
    for (id, value) in fields.iter().zip(["+10", "20"]) {
        t.ok("ui.set", json!({"element": id, "value": value}));
        t.frames(6);
    }
    assert_eq!(boxed(&t, 0, 0), (60.0, 20.0, 400.0, 500.0));
}

/// Between two weights no drawing is open: Properties shows the glyph there, whether the masters match or not, and not the
/// path that is selected in a weight.
#[test]
fn a_path_of_another_weight_is_not_shown_between_two_weights() {
    for matching in [true, false] {
        let mut t = edit();
        if !matching {
            let removed = t.app.session.edit("a point less", |font| {
                if let Some(Shape::Path(path)) = font.glyph_mut("n")?.layers.get_mut(1).and_then(|layer| layer.shapes.first_mut()) {
                    path.nodes.pop();
                }
                Ok(())
            });
            removed.unwrap();
            t.frames(4);
        }
        for (weight, open) in [(0, true), (1, false), (2, true)] {
            go(&mut t, json!({"place": "edit", "glyph": "n", "weight": weight}));
            t.frames(6);
            hold(&mut t, [Item::Shape(0)]);
            let all = t.ok("ui.elements", json!({"limit": 2000}));
            let form = all["elements"].as_array().unwrap().iter().any(|e| e["label"] == "Subtract from glyph");
            assert_eq!(form, open, "weight {weight}, matching: {matching}");
        }
    }
}

#[test]
fn a_path_is_opened_and_closed_in_every_master() {
    let mut t = edit();
    hold(&mut t, [Item::Shape(0)]);
    let before = steps(&t);
    tap(&mut t, "Closed");
    assert_eq!([0, 1].map(|master| paths(&t, master)[0].closed), [false, false]);
    assert_eq!(steps(&t), before + 1);
    hold(&mut t, [Item::Shape(0)]);
    assert!(says(&t, "Open path"));
    tap(&mut t, "Closed");
    assert_eq!([0, 1].map(|master| (paths(&t, master)[0].closed, paths(&t, master)[0].nodes.len())), [(true, 4), (true, 4)]);
}

#[test]
fn a_path_turns_round_and_is_cut_out() {
    let mut t = edit();
    let area = |t: &TestApp| [0, 1].map(|master| paths(t, master)[0].to_bez().unwrap().area());
    let was = area(&t);
    hold(&mut t, [Item::Shape(0)]);
    tap(&mut t, if was[0] > 0.0 { "Clockwise" } else { "Counterclockwise" });
    assert_eq!(area(&t), was.map(|area| -area), "masters that run differently don't blend");
    hold(&mut t, [Item::Shape(0)]);
    tap(&mut t, "Subtract from glyph");
    assert!(paths(&t, 0)[0].info.attrs.mask.is_some());
}

#[test]
fn a_path_becomes_a_stroke_and_loses_it_again() {
    let mut t = edit();
    let stroke = |t: &TestApp, master: usize| node_width::path_stroke(&paths(t, master)[0]).map(|(width, _)| width);
    hold(&mut t, [Item::Shape(0)]);
    assert_eq!(stroke(&t, 0), None);
    tap(&mut t, "Draw as Stroke");
    assert_eq!(stroke(&t, 0), Some(40.0));
    enter(&mut t, "Thickness", "84");
    assert_eq!(stroke(&t, 0), Some(84.0));
    tap(&mut t, "Remove Stroke");
    assert_eq!(stroke(&t, 0), None);
    assert_eq!(boxed(&t, 0, 0), (50.0, 0.0, 400.0, 500.0));

    // As an outline, the line round a closed path is the two edges of the stroke.
    tap(&mut t, "Draw as Stroke");
    let before = steps(&t);
    tap(&mut t, "Convert to Outline");
    assert_eq!((paths(&t, 0).len(), stroke(&t, 0), steps(&t)), (2, None, before + 1));
}

#[test]
fn the_side_between_two_nodes_becomes_a_curve_in_every_master() {
    let mut t = edit();
    let nodes = [(50.0, 0.0), (450.0, 0.0)].map(|at| Item::Point(0, paths(&t, 0)[0].nodes.iter().position(|n| (n.x, n.y) == at).unwrap()));
    hold(&mut t, nodes);
    assert!(says(&t, "2 nodes"));
    tap(&mut t, "Curve segment");
    assert_eq!([0, 1].map(|master| paths(&t, master)[0].nodes.len()), [6, 6], "one side has handles");
}

#[test]
fn several_paths_are_aligned_and_joined() {
    let mut t = edit();
    add_box(&mut t, 400.0, 450.0);
    hold(&mut t, [Item::Shape(0), Item::Shape(1)]);
    assert!(says(&t, "2 paths"));
    tap(&mut t, "Align Bottom");
    assert_eq!(boxed(&t, 0, 1).1, 0.0);
    hold(&mut t, [Item::Shape(0), Item::Shape(1)]);
    tap(&mut t, "Unite");
    assert_eq!(paths(&t, 0).len(), 1);
    assert_eq!(boxed(&t, 0, 0), (50.0, 0.0, 450.0, 500.0));
}

/// Finding 43: with an anchor selected the paths are united all the same.
#[test]
fn a_selected_anchor_does_not_stand_in_the_way() {
    let mut t = panel("Pathfinder");
    add_box(&mut t, 400.0, 450.0);
    let master = masters(&t.app.session)[0].clone();
    run(&mut t, "anchor.add", json!({"glyph": "n", "layer": master, "name": "top", "x": 100, "y": 500}));
    hold(&mut t, [Item::Anchor("top".into())]);
    tap(&mut t, "Unite");
    assert_eq!(paths(&t, 0).len(), 1);
}

#[test]
fn a_turn_without_a_selection_goes_to_the_whole_glyph_and_down_takes_back_up() {
    let mut t = panel("Transform");
    let before = steps(&t);
    tap(&mut t, "Scale Up");
    assert_eq!(boxed(&t, 0, 0), (30.0, -25.0, 440.0, 550.0), "10 % from the center, whatever the point in Properties is");
    assert_eq!(steps(&t), before + 1);
    tap(&mut t, "Scale Down");
    assert_eq!(boxed(&t, 0, 0), (50.0, 0.0, 400.0, 500.0));
}

/// The nine points of Transform are the origin of its buttons and of the menu, and X is of them there. Those of Properties are a
/// setting of their own. A point placed with a tool leaves none marked, and a press on one goes back to the box.
#[test]
fn the_nine_points_of_transform_are_the_origin() {
    let nine = |nth: usize| format!("Center for Rotate, Scale, Slant and Reflect {nth}");
    let mut t = panel("Transform");
    let origin = |t: &TestApp| t.app.view.palette.transform.at_box_point().map(str::to_string);
    hold(&mut t, [Item::Shape(0)]);
    enter_from(&mut t, "Horizontal position", "300", OPENED);
    assert_eq!(boxed(&t, 0, 0), (100.0, 0.0, 400.0, 500.0), "the center is at 300");
    enter_from(&mut t, "Horizontal position", "250", OPENED);

    tap(&mut t, &nine(7));
    assert_eq!(origin(&t).as_deref(), Some("bottomLeft"));
    tap(&mut t, "Scale Up");
    assert_eq!(boxed(&t, 0, 0), (50.0, 0.0, 440.0, 550.0));
    tap(&mut t, "Scale Down");
    tap(&mut t, "Slant Right");
    assert_eq!(boxed(&t, 0, 0), (50.0, 0.0, 488.0, 500.0));
    tap(&mut t, "Slant Left");
    t.ok("ui.menu.invoke", json!({"command": "transform.rotateClockwise", "params": {"angle": 180}}));
    t.frames(6);
    assert_eq!(boxed(&t, 0, 0), (-350.0, -500.0, 400.0, 500.0));
    t.ok("ui.menu.invoke", json!({"command": "transform.rotateClockwise", "params": {"angle": 180}}));
    t.frames(6);

    run(&mut t, "infoBox.setReferencePoint", json!({"point": "topRight"}));
    assert_eq!(origin(&t).as_deref(), Some("bottomLeft"));

    run(&mut t, "transform.setOrigin", json!({"mode": "reference", "point": [0, 0]}));
    assert_eq!(origin(&t), None);
    let before = boxed(&t, 0, 0);
    tap(&mut t, "Scale Up");
    let (left, low, ..) = boxed(&t, 0, 0);
    assert_eq!((left, low), ((before.0 * 1.1).round(), (before.1 * 1.1).round()));
    tap(&mut t, &nine(5));
    assert_eq!((origin(&t).as_deref(), t.app.view.palette.transform.point), (Some("center"), None));
    assert_eq!(t.app.view.palette.reference_point, "topRight");
}

/// Drags on the canvas with the tool in use, from one point of the glyph to another.
fn pull(t: &mut TestApp, from: (i32, i32), to: (i32, i32)) {
    let event = |kind: &str, (x, y): (i32, i32)| json!({"kind": kind, "x": x, "y": y});
    let done = t.ok("ui.pointer", json!({"events": [event("down", from), event("drag", to), event("up", to)]}));
    assert_eq!(done["errors"], json!([]), "{done}");
    t.frames(4);
}

/// The ring of the Rotate and Scale tools, a drag with them and the buttons of the panel go about one point: a point of the box, a
/// placed point, and a point of the box again.
#[test]
fn the_ring_a_drag_and_the_buttons_share_the_origin() {
    let nine = |nth: usize| format!("Center for Rotate, Scale, Slant and Reflect {nth}");
    let ring = |t: &TestApp| t.app.tools.view.marks.origin.map(|o| (o.at.x, o.at.y, o.active));
    let mut t = panel("Transform");
    t.ok("ui.tool.select", json!({"tool": "scale"}));
    hold(&mut t, [Item::Shape(0)]);
    assert_eq!(ring(&t), Some((250.0, 250.0, true)), "the center at first");

    tap(&mut t, &nine(7));
    assert_eq!(ring(&t), Some((50.0, 0.0, true)));
    pull(&mut t, (150, 100), (250, 200));
    assert_eq!(boxed(&t, 0, 0), (50.0, 0.0, 800.0, 1000.0));
    pull(&mut t, (250, 200), (150, 100));
    tap(&mut t, "Scale Up");
    assert_eq!(boxed(&t, 0, 0), (50.0, 0.0, 440.0, 550.0));
    tap(&mut t, "Scale Down");

    pull(&mut t, (450, 500), (450, 500));
    assert_eq!(ring(&t), Some((450.0, 500.0, true)), "a click places the point");
    pull(&mut t, (350, 400), (250, 300));
    assert_eq!(boxed(&t, 0, 0), (-350.0, -500.0, 800.0, 1000.0));
    pull(&mut t, (250, 300), (350, 400));
    tap(&mut t, "Scale Up");
    assert_eq!(boxed(&t, 0, 0), (10.0, -50.0, 440.0, 550.0));
    tap(&mut t, "Scale Down");

    tap(&mut t, &nine(9));
    t.ok("ui.tool.select", json!({"tool": "rotate"}));
    hold(&mut t, [Item::Shape(0)]);
    assert_eq!(ring(&t), Some((450.0, 0.0, true)));
    pull(&mut t, (350, 0), (450, -100));
    let turned = (-50.0, -400.0, 500.0, 400.0);
    assert_eq!(boxed(&t, 0, 0), turned);
    assert_eq!(ring(&t), Some((450.0, -400.0, true)), "the bottom right of the turned box");
    run(&mut t, "edit.undo", json!({}));
    hold(&mut t, [Item::Shape(0)]);
    tap(&mut t, "Rotate Counterclockwise");
    assert_eq!(boxed(&t, 0, 0), turned);
}

#[test]
fn one_path_aligns_to_the_glyph_and_three_are_distributed() {
    let mut t = panel("Align");
    add_box(&mut t, 0.0, 600.0);
    hold(&mut t, [Item::Shape(1)]);
    tap(&mut t, "Glyph");
    tap(&mut t, "Align Right");
    // The advance width of n in the light master is 480.
    assert_eq!(boxed(&t, 0, 1), (380.0, 600.0, 100.0, 100.0));

    add_box(&mut t, 900.0, 0.0);
    hold(&mut t, []);
    let before = steps(&t);
    tap(&mut t, "Distribute Horizontally");
    assert_eq!(steps(&t), before + 1);
    let mut sides: Vec<(f64, f64)> = (0..3).map(|nth| boxed(&t, 0, nth)).map(|(left, _, width, _)| (left, left + width)).collect();
    sides.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(sides[1].0 - sides[0].1, sides[2].0 - sides[1].1, "{sides:?}");
}

/// 0 as the width of two nodes brings them onto one line, in one step.
#[test]
fn a_width_of_zero_brings_nodes_onto_one_line() {
    let mut t = edit();
    let at = |t: &TestApp, x: f64, y: f64| paths(t, 0)[0].nodes.iter().position(|n| (n.x, n.y) == (x, y)).unwrap();
    let nodes = [at(&t, 50.0, 0.0), at(&t, 450.0, 500.0)];
    hold(&mut t, nodes.map(|node| Item::Point(0, node)));
    let before = steps(&t);
    enter(&mut t, "Width", "0");
    let across = nodes.map(|node| paths(&t, 0)[0].nodes[node].x);
    assert_eq!((across[0], steps(&t)), (across[1], before + 1));
}

/// An oval has four nodes, whatever its handles.
#[test]
fn handles_are_not_counted_as_nodes() {
    let mut t = edit();
    for master in masters(&t.app.session) {
        run(&mut t, "path.addEllipse", json!({"glyph": "n", "layer": master, "x": 150, "y": 100, "width": 200, "height": 300}));
    }
    assert_eq!(paths(&t, 0)[1].nodes.len(), 12);
    hold(&mut t, (0..12).map(|node| Item::Point(1, node)));
    assert!(says(&t, "4 nodes") && !says(&t, "12 nodes"));
}

/// With Edit All Masters on the place and the size of a path change in every master, each as one step.
#[test]
fn the_place_and_the_size_go_to_every_master_with_the_switch_on() {
    let mut t = edit();
    run(&mut t, "edit.toggleMatchWhenEditing", json!({"on": true}));
    hold(&mut t, [Item::Shape(0)]);
    let before = steps(&t);
    enter(&mut t, "Horizontal position", "70");
    enter(&mut t, "Width", "300");
    assert_eq!([0, 1].map(|master| boxed(&t, master, 0)).map(|(left, _, width, _)| (left, width)), [(70.0, 300.0); 2]);
    assert_eq!(steps(&t), before + 2);
}

/// The rows of Path > Transform and the buttons of the panel flip and turn a path where it stands, in every master, whatever the
/// reference point is. Transform Again has Cmd+D while one edits.
#[test]
fn a_flip_and_a_turn_leave_a_path_where_it_stands() {
    let mut t = panel("Transform");
    run(&mut t, "edit.toggleMatchWhenEditing", json!({"on": true}));
    for (nth, master) in masters(&t.app.session).into_iter().enumerate() {
        let wide = 100 + 100 * nth;
        run(&mut t, "path.addRectangle", json!({"glyph": "n", "layer": master, "x": 500, "y": 100, "width": wide, "height": 300}));
    }
    let both = |t: &TestApp| [boxed(t, 0, 1), boxed(t, 1, 1)];
    let (upright, lying) =
        ([(500.0, 100.0, 100.0, 300.0), (500.0, 100.0, 200.0, 300.0)], [(400.0, 200.0, 300.0, 100.0), (450.0, 150.0, 300.0, 200.0)]);
    hold(&mut t, [Item::Shape(1)]);
    for (id, params) in
        [("transform.rotateClockwise", json!({"angle": 180})), ("transform.mirrorHorizontal", json!({})), ("transform.mirrorVertical", json!({}))]
    {
        t.ok("ui.menu.invoke", json!({"command": id, "params": params}));
        t.frames(6);
        assert_eq!(both(&t), upright, "{id}");
    }
    t.ok("ui.menu.invoke", json!({"command": "transform.rotateClockwise", "params": {"angle": 90}}));
    t.frames(6);
    assert_eq!(both(&t), lying);
    t.ok("ui.key", json!({"key": "d", "cmd": true}));
    t.frames(6);
    assert_eq!(both(&t), upright);
    assert!(t.app.session.font().unwrap().glyph("n.001").is_none(), "Cmd+D copies glyphs in Glyphs alone");
    // The angle of the panel is a quarter at first.
    hold(&mut t, [Item::Shape(1)]);
    tap(&mut t, "Rotate Counterclockwise");
    assert_eq!(both(&t), lying);
    // A drag with the tool turns the path of each master about the center of its own box as well.
    t.ok("ui.tool.select", json!({"tool": "rotate"}));
    hold(&mut t, [Item::Shape(1)]);
    pull(&mut t, (650, 250), (550, 350));
    assert_eq!(both(&t), upright);
}

/// Transform Again and Duplicate Glyph have one key. It stands with the row it runs in the place that shows, in the menus and
/// in Search.
#[test]
fn a_key_two_rows_have_stands_with_the_one_it_runs() {
    let mut t = edit();
    for (place, with, without) in [
        (json!({"place": "edit", "glyph": "n"}), "transform.again", "glyph.duplicateGlyph"),
        (json!({"place": "glyphs", "glyph": "n"}), "glyph.duplicateGlyph", "transform.again"),
        (json!({"place": "edit", "glyph": "n"}), "transform.again", "glyph.duplicateGlyph"),
    ] {
        go(&mut t, place.clone());
        t.frames(3);
        let key = |id: &str| craft::ui::runtime::commands::chord(&t.frames.ctx, &CommandRef::new(id));
        assert_eq!(key(with), craft::keymap::Chord::parse("Cmd+D").ok(), "{with} in {place}");
        assert_eq!(key(without), None, "{without} in {place}");
        assert!(!shortcuts::taken(&t.app, with), "{with} in {place}");
        assert!(shortcuts::taken(&t.app, without), "{without} in {place}");
    }
}

#[test]
fn transform_in_the_menu_shows_the_panel() {
    let mut t = edit();
    t.ok("ui.menu.invoke", json!({"command": "transform.show"}));
    t.frames(6);
    assert!(t.app.places.as_ref().unwrap().dock.is_open(crate::shell::dock::PanelId::Own("edit.transform")));
}

/// A thickness that is dragged stays with the path it began on, also when a script selects another one: the release keeps
/// what was dragged, Escape gives it up.
#[test]
fn a_dragged_thickness_stays_with_its_path() {
    for give_up in [false, true] {
        let mut t = edit();
        let layer = masters(&t.app.session)[0].clone();
        let nodes = json!([{"x": 600, "y": 0}, {"x": 700, "y": 300}]);
        run(&mut t, "path.addPath", json!({"glyph": "n", "layer": layer, "closed": false, "nodes": nodes}));
        let other = paths(&t, 0).len() - 1;
        run(&mut t, "path.setStroke", json!({"glyph": "n", "layer": layer, "shapes": [0, other], "width": 30}));
        go(&mut t, json!({"place": "edit", "tool": "pencil"}));
        let stroke = |t: &TestApp, nth: usize| node_width::path_stroke(&paths(t, 0)[nth]).map(|(width, _)| width);
        hold(&mut t, [Item::Shape(0)]);
        let before = steps(&t);

        let from = rect(&mut t, "Stroke thickness").center();
        let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        t.frame_with(vec![Event::PointerMoved(from)]);
        t.frame_with(vec![press(from, true)]);
        for part in 1..=4u8 {
            t.frame_with(vec![Event::PointerMoved(from + vec2(10.0 * f32::from(part), 0.0))]);
        }
        // A value reaches the font in the frame after the one that gave it.
        t.frame();
        let dragged = stroke(&t, 0);
        assert_ne!(dragged, Some(30.0), "the drag is under way");
        hold(&mut t, [Item::Shape(other)]);
        let to = from + vec2(40.0, 0.0);
        if give_up {
            t.frame_with(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
            t.frames(2);
        }
        t.frame_with(vec![press(to, false)]);
        t.frames(4);

        assert!(t.app.session.interaction().is_none(), "give up: {give_up}");
        let (first, more) = if give_up { (Some(30.0), 0) } else { (dragged, 1) };
        assert_eq!((stroke(&t, 0), stroke(&t, other), steps(&t)), (first, Some(30.0), before + more), "give up: {give_up}");
    }
}

/// Escape gives the drag of a slider up while the canvas of a tool that draws has the keyboard, and the release after it sets nothing.
#[test]
fn escape_gives_up_a_slider_beside_the_canvas_of_a_tool() {
    let mut t = edit();
    go(&mut t, json!({"place": "edit", "tool": "pencil"}));
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let track = all["elements"].as_array().unwrap().iter().find(|e| e["role"] == "slider" && e["label"] == "Smoothing").unwrap()["rect"].clone();
    let side = |i: usize| track[i].as_f64().unwrap() as f32;
    let from = pos2((side(0) + side(2)) / 2.0, (side(1) + side(3)) / 2.0);
    let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let before = t.app.tools.options.smoothing;

    t.frame_with(vec![Event::PointerMoved(from)]);
    t.frame_with(vec![press(from, true)]);
    for part in 1..=3u8 {
        t.frame_with(vec![Event::PointerMoved(from + vec2(8.0 * f32::from(part), 0.0))]);
    }
    assert_ne!(t.app.tools.options.smoothing, before, "the drag is under way");
    t.frame_with(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    t.frames(2);
    t.frame_with(vec![press(from + vec2(24.0, 0.0), false)]);
    t.frames(4);
    assert_eq!(t.app.tools.options.smoothing, before);
}
