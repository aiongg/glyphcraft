//! Behaviour tests: gestures in, actions out.

use glyphcraft_geom::{Affine, BezPath, Point, Vec2};
use glyphcraft_model::{Alignment, Anchor, Component, Font, Glyph, Guide, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

use crate::event::PointerKind::{DoubleClick, Down, Drag, Move, Up};
use crate::hand::HandTool;
use crate::lasso::LassoTool;
use crate::primitives::PrimitiveTool;
use crate::select::SelectTool;
use crate::selection::{in_region, select_all, step, tab_order};
use crate::zoom::{ZOOM_STEP, ZoomTool};
use crate::*;

const NONE: Modifiers = Modifiers::NONE;

fn on(x: f64, y: f64) -> Node {
    Node::new(x, y, NodeKind::Line)
}

fn off(x: f64, y: f64) -> Node {
    Node::new(x, y, NodeKind::OffCurve)
}

fn curve(x: f64, y: f64) -> Node {
    Node::new(x, y, NodeKind::Curve)
}

fn guide(x: f64, y: f64, angle: f64) -> Guide {
    Guide { x, y, angle, ..Default::default() }
}

/// Shape 0: a closed square (0,0) (100,0) (100,100) (0,100). Shape 1: an open curve from (200,0)
/// through the handles (200,50) (250,100) to (300,100). Shape 2: an open line (400,0) to
/// (500,0). An anchor `top` at (50,150); a local guide along y = 300.
fn test_layer() -> Layer {
    let mut layer = Layer::new("m01", 600.0);
    layer.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
    layer.shapes.push(Shape::Path(Path::new(false, vec![on(200.0, 0.0), off(200.0, 50.0), off(250.0, 100.0), curve(300.0, 100.0)])));
    layer.shapes.push(Shape::Path(Path::new(false, vec![on(400.0, 0.0), on(500.0, 0.0)])));
    layer.anchors.push(Anchor::new("top", 50.0, 150.0));
    layer.info.guides.push(guide(0.0, 300.0, 0.0));
    layer
}

fn ev(kind: PointerKind, x: f64, y: f64, mods: Modifiers) -> PointerEvent {
    PointerEvent::new(kind, x, y, mods)
}

fn points(list: &[(usize, usize)]) -> Selection {
    Selection::from_items(list.iter().map(|&(s, n)| Item::Point(s, n)))
}

/// Stands in for the shell: owns the layer, the selection and the view, applies `Select`
/// actions, and records every action.
struct Harness {
    layer: Layer,
    selection: Selection,
    view: View,
    settings: ToolSettings,
    /// The slant of the layer's master.
    slant: f64,
    actions: Vec<Action>,
}

impl Harness {
    fn new(layer: Layer) -> Self {
        Self { layer, selection: Selection::new(), view: View::default(), settings: ToolSettings::default(), slant: 0.0, actions: Vec::new() }
    }

    fn run(&mut self, f: impl FnOnce(&Context<'_>) -> Output) -> Output {
        let mut scene = Scene::new("A", "m01", &self.layer);
        scene.slant = self.slant;
        let cx = Context { scene: &scene, view: self.view, selection: &self.selection, settings: self.settings };
        let out = f(&cx);
        for a in &out.actions {
            if let Action::Select { selection } = a {
                self.selection = selection.clone();
            }
        }
        self.actions.extend(out.actions.iter().cloned());
        out
    }

    fn pointer(&mut self, tool: &mut dyn Tool, kind: PointerKind, x: f64, y: f64, mods: Modifiers) -> Output {
        self.run(|cx| tool.pointer(cx, &ev(kind, x, y, mods)))
    }

    fn click(&mut self, tool: &mut dyn Tool, x: f64, y: f64, mods: Modifiers) {
        self.pointer(tool, Down, x, y, mods);
        self.pointer(tool, Up, x, y, mods);
    }

    fn key(&mut self, tools: &mut Toolbox, key: Key, mods: Modifiers) -> Output {
        self.run(|cx| tools.key(cx, &KeyEvent::press(key, mods)))
    }

    fn previews(&self) -> Vec<&Invocation> {
        self.actions
            .iter()
            .filter_map(|a| match a {
                Action::Preview { invocation } => Some(invocation),
                _ => None,
            })
            .collect()
    }

    fn count(&self, pred: impl Fn(&Action) -> bool) -> usize {
        self.actions.iter().filter(|a| pred(a)).count()
    }
}

fn runs(out: &Output) -> Vec<&Invocation> {
    out.actions
        .iter()
        .filter_map(|a| match a {
            Action::Run { invocation } => Some(invocation),
            _ => None,
        })
        .collect()
}

#[test]
fn click_selects_the_nearest_node_within_tolerance() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.click(&mut t, 97.0, 2.0, NONE);
    assert_eq!(h.selection, points(&[(0, 1)]));

    // The tolerance is in screen points: at 4× zoom the same spot is out of reach.
    let layer = test_layer();
    let scene = Scene::new("A", "m01", &layer);
    assert!(hit_test(&scene, &View::new(1.0, Point::ZERO), Point::new(97.0, 2.0), 6.0).is_some());
    assert!(hit_test(&scene, &View::new(4.0, Point::ZERO), Point::new(97.0, 2.0), 6.0).is_none());

    // A click on empty canvas clears the selection.
    h.click(&mut t, 150.0, 50.0, NONE);
    assert!(h.selection.is_empty());
}

#[test]
fn a_node_beats_a_segment_and_a_segment_click_selects_its_ends() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.click(&mut t, 50.0, 1.0, NONE);
    assert_eq!(h.selection, points(&[(0, 0), (0, 1)]));
    h.click(&mut t, 3.0, 1.0, NONE);
    assert_eq!(h.selection, points(&[(0, 0)]));
}

/// A click with the pen on an outline adds a point there, also beside a handle or an anchor. On a point it opens the
/// path, beside the outline it begins a path, and a path being drawn goes on over the outline of another.
#[test]
fn a_pen_click_on_an_outline_adds_a_point() {
    let mut layer = test_layer();
    layer.anchors.push(Anchor::new("side", 100.0, 50.0));
    let press = |x: f64, y: f64| {
        let mut h = Harness::new(layer.clone());
        h.click(&mut crate::draw::DrawTool::default(), x, y, NONE);
        let run = h.actions.iter().find_map(|a| if let Action::Run { invocation } = a { Some(invocation.clone()) } else { None });
        (run.map(|i| (i.id, i.params["segment"].clone(), i.params["near"].clone())), h.previews().len())
    };
    let added = |segment: Value, near: Value| (Some(("path.insertNode".into(), segment, near)), 0);
    assert_eq!(press(50.0, 1.0), added(json!([0, 1]), json!([50.0, 1.0])), "a straight side");
    assert_eq!(press(1.0, 50.0), added(json!([0, 0]), json!([1.0, 50.0])), "the side that closes the path");
    assert_eq!(press(450.0, 0.0), added(json!([2, 1]), json!([450.0, 0.0])), "an open path");
    assert_eq!(press(100.0, 52.0), added(json!([0, 2]), json!([100.0, 52.0])), "an anchor on it");
    assert_eq!(press(100.0, 100.0).0.unwrap().0, "command.batch", "the path opens at a point");
    let (run, previews) = press(50.0, 50.0);
    assert!(run.is_none() && previews > 0, "inside it a path begins");

    let mut h = Harness::new(layer.clone());
    let mut pen = crate::draw::DrawTool::default();
    h.click(&mut pen, 50.0, 50.0, NONE);
    h.layer.shapes.push(Shape::Path(Path::new(false, vec![on(50.0, 50.0)])));
    h.click(&mut pen, 50.0, 0.0, NONE);
    assert_eq!(h.count(|a| matches!(a, Action::Run { .. })), 0, "a path being drawn goes on");
    assert_eq!(h.count(|a| matches!(a, Action::Commit)), 2);
}

/// The sign beside the pen, and what a click there runs.
#[test]
fn the_sign_beside_the_pen_says_what_a_click_does() {
    let sign =
        |pen: &crate::draw::DrawTool| pen.overlays().into_iter().find_map(|o| if let Overlay::Sign { sign, .. } = o { Some(sign) } else { None });
    let mut h = Harness::new(test_layer());
    let mut pen = crate::draw::DrawTool::default();
    for (x, y, expected) in [(50.0, 1.0, Some(Sign::Plus)), (100.0, 100.0, Some(Sign::Gap)), (400.0, 0.0, Some(Sign::Slash)), (600.0, 300.0, None)] {
        h.pointer(&mut pen, Move, x, y, NONE);
        assert_eq!(sign(&pen), expected, "at ({x}, {y})");
    }
    // A double click adds one node, though the pointer is on that node after the first click.
    h.click(&mut pen, 50.0, 0.0, NONE);
    h.layer = {
        let mut layer = test_layer();
        layer.shapes[0] = Shape::Path(Path::new(true, vec![on(0.0, 0.0), on(50.0, 0.0), on(100.0, 0.0), on(100.0, 100.0), on(0.0, 100.0)]));
        layer
    };
    h.click(&mut pen, 50.0, 0.0, NONE);
    assert_eq!(h.count(|a| matches!(a, Action::Run { .. })), 1);
    h.pointer(&mut pen, Move, 80.0, 60.0, NONE);
    h.pointer(&mut pen, Move, 50.0, 0.0, NONE);
    assert_eq!(sign(&pen), Some(Sign::Gap));

    // The path being drawn: its first node closes it, its inner ones go, its segments get nodes.
    let mut h = Harness::new(test_layer());
    let mut pen = crate::draw::DrawTool::default();
    h.layer.shapes.push(Shape::Path(Path::new(false, vec![on(600.0, 0.0), on(700.0, 0.0), on(700.0, 100.0)])));
    h.click(&mut pen, 700.0, 100.0, NONE);
    for (x, y, expected) in [(600.0, 0.0, Sign::Circle), (700.0, 0.0, Sign::Minus), (650.0, 0.0, Sign::Plus), (400.0, 0.0, Sign::Slash)] {
        h.pointer(&mut pen, Move, x, y, NONE);
        assert_eq!(sign(&pen), Some(expected), "at ({x}, {y})");
    }
    h.pointer(&mut pen, Move, 50.0, 0.0, NONE);
    assert_eq!(sign(&pen), None, "another path's segment");
}

#[test]
fn shift_click_toggles() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.selection = points(&[(0, 0)]);
    h.click(&mut t, 100.0, 0.0, Modifiers::SHIFT);
    assert_eq!(h.selection, points(&[(0, 0), (0, 1)]));
    h.click(&mut t, 0.0, 0.0, Modifiers::SHIFT);
    assert_eq!(h.selection, points(&[(0, 1)]));
}

#[test]
fn clicking_one_node_of_a_selection_selects_only_it() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.selection = points(&[(0, 0), (0, 1), (0, 2)]);
    h.click(&mut t, 100.0, 0.0, NONE);
    assert_eq!(h.selection, points(&[(0, 1)]));
}

#[test]
fn lasso_selects_the_enclosed_nodes() {
    let mut h = Harness::new(test_layer());
    let mut t = LassoTool::default();
    h.pointer(&mut t, Down, -10.0, -10.0, NONE);
    for (x, y) in [(50.0, -10.0), (110.0, -10.0), (110.0, 10.0), (50.0, 10.0), (-10.0, 10.0)] {
        h.pointer(&mut t, Drag, x, y, NONE);
    }
    assert!(!t.overlays().is_empty(), "the lasso outline is drawn while dragging");
    h.pointer(&mut t, Up, -10.0, 0.0, NONE);
    assert_eq!(h.selection, points(&[(0, 0), (0, 1)]));
    assert!(t.overlays().is_empty());

    // Alt: on-curve nodes only.
    let mut h = Harness::new(test_layer());
    h.pointer(&mut t, Down, 190.0, -10.0, Modifiers::ALT);
    for (x, y) in [(260.0, -10.0), (260.0, 110.0), (190.0, 110.0)] {
        h.pointer(&mut t, Drag, x, y, Modifiers::ALT);
    }
    h.pointer(&mut t, Up, 190.0, 0.0, Modifiers::ALT);
    assert_eq!(h.selection, points(&[(1, 0)]));
}

#[test]
fn marquee_selects_nodes_and_handles_and_alt_takes_nodes_only() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.pointer(&mut t, Down, 190.0, -10.0, NONE);
    h.pointer(&mut t, Drag, 260.0, 110.0, NONE);
    assert!(matches!(t.overlays().first(), Some(Overlay::Polygon { kind: OverlayKind::Marquee, .. })));
    h.pointer(&mut t, Up, 260.0, 110.0, NONE);
    assert_eq!(h.selection, points(&[(1, 0), (1, 1), (1, 2)]));

    let mut h = Harness::new(test_layer());
    h.pointer(&mut t, Down, 190.0, -10.0, Modifiers::ALT);
    h.pointer(&mut t, Up, 260.0, 110.0, Modifiers::ALT);
    assert_eq!(h.selection, points(&[(1, 0)]));
}

#[test]
fn ctrl_turns_the_marquee() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.pointer(&mut t, Down, -20.0, -20.0, NONE);
    h.pointer(&mut t, Drag, 20.0, 20.0, NONE);
    assert_eq!(h.selection, points(&[(0, 0)]));
    // Turning the 40 × 40 marquee by 45° about its start puts its far corner straight up, away
    // from (0, 0).
    let start_angle = (40.0f64).atan2(40.0);
    let r = 60.0;
    h.pointer(
        &mut t,
        Drag,
        -20.0 + r * (start_angle + std::f64::consts::FRAC_PI_4).cos(),
        -20.0 + r * (start_angle + std::f64::consts::FRAC_PI_4).sin(),
        Modifiers::CTRL,
    );
    h.pointer(&mut t, Drag, -20.0, 40.0, Modifiers::CTRL);
    let Some(Overlay::Polygon { points: corners, .. }) = t.overlays().first().cloned() else { panic!("no marquee") };
    let far = corners[2];
    assert!((far.x - -20.0).abs() < 1e-6 && (far.y - (40.0f64 * 2.0f64.sqrt() - 20.0)).abs() < 1e-6, "{far:?}");
}

#[test]
fn a_drag_is_one_interaction_with_one_move_command() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.pointer(&mut t, Down, 100.0, 0.0, NONE);
    h.pointer(&mut t, Drag, 110.0, 20.0, NONE);
    h.pointer(&mut t, Drag, 130.0, 40.0, NONE);
    h.pointer(&mut t, Up, 130.0, 40.0, NONE);
    assert_eq!(h.count(|a| matches!(a, Action::Begin { .. })), 1);
    assert_eq!(h.count(|a| matches!(a, Action::Commit)), 1);
    assert!(matches!(h.actions.last(), Some(Action::Commit)));
    let last = h.previews().last().cloned().cloned().unwrap();
    assert_eq!(last.id, "selection.move");
    assert_eq!(last.params, json!({"glyph": "A", "layer": "m01", "points": [[0, 1]], "dx": 30.0, "dy": 40.0}));
    assert!(!t.busy());
}

#[test]
fn a_press_that_does_not_move_past_the_threshold_is_a_click() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.pointer(&mut t, Down, 100.0, 0.0, NONE);
    h.pointer(&mut t, Drag, 101.0, 1.0, NONE);
    h.pointer(&mut t, Up, 101.0, 1.0, NONE);
    assert_eq!(h.count(|a| matches!(a, Action::Begin { .. } | Action::Preview { .. } | Action::Commit)), 0);
}

#[test]
fn option_drag_moves_a_duplicate() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.selection = points(&[(0, 0), (0, 1), (0, 2), (0, 3)]);
    h.pointer(&mut t, Down, 0.0, 100.0, Modifiers::ALT);
    h.pointer(&mut t, Drag, 50.0, 250.0, Modifiers::ALT);
    h.pointer(&mut t, Up, 50.0, 250.0, Modifiers::ALT);
    assert!(matches!(h.actions.first(), Some(Action::Begin { label }) if label == "Duplicate"));
    let last = h.previews().last().cloned().cloned().unwrap();
    assert_eq!(last.params["duplicate"], json!(true));
    assert_eq!(last.params["points"], json!([[0, 0], [0, 1], [0, 2], [0, 3]]));
    assert_eq!((last.params["dx"].as_f64(), last.params["dy"].as_f64()), (Some(50.0), Some(150.0)));
    assert!(last.params.get("mode").is_none());
}

#[test]
fn alt_pressed_during_a_drag_nudges() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.pointer(&mut t, Down, 100.0, 0.0, NONE);
    h.pointer(&mut t, Drag, 120.0, 30.0, NONE);
    h.pointer(&mut t, Drag, 130.0, 40.0, Modifiers::ALT);
    let last = h.previews().last().cloned().cloned().unwrap();
    assert_eq!(last.params["mode"], json!("nudge"));
    assert!(last.params.get("duplicate").is_none());
}

fn last_offset(h: &Harness) -> (f64, f64) {
    let p = &h.previews().last().unwrap().params;
    (p["dx"].as_f64().unwrap(), p["dy"].as_f64().unwrap())
}

#[test]
fn shift_holds_a_drag_to_the_nearer_axis_and_snaps_along_it_only() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.pointer(&mut t, Down, 100.0, 0.0, NONE);
    h.pointer(&mut t, Drag, 160.0, 37.0, NONE);
    assert_eq!(last_offset(&h), (60.0, 37.0));
    // Shift pressed and released during the drag, without moving the pointer.
    h.run(|cx| t.modifiers(cx, Modifiers::SHIFT));
    assert_eq!(last_offset(&h), (60.0, 0.0));
    h.run(|cx| t.modifiers(cx, NONE));
    assert_eq!(last_offset(&h), (60.0, 37.0));
    // A node on the held line is a target, and so is the guide that crosses it.
    h.pointer(&mut t, Drag, 198.0, 9.0, Modifiers::SHIFT);
    assert_eq!(last_offset(&h), (100.0, 0.0));
    h.pointer(&mut t, Drag, 109.0, 298.0, Modifiers::SHIFT);
    assert_eq!(last_offset(&h), (0.0, 300.0));
    h.pointer(&mut t, Up, 109.0, 298.0, Modifiers::SHIFT);

    // A lone handle goes onto the horizontal or the vertical through its node at (200,0).
    h.pointer(&mut t, Down, 200.0, 50.0, NONE);
    h.pointer(&mut t, Drag, 260.0, 30.0, Modifiers::SHIFT);
    assert_eq!(last_offset(&h), (60.0, -50.0));
    h.pointer(&mut t, Drag, 230.0, 70.0, Modifiers::SHIFT);
    assert_eq!(last_offset(&h), (0.0, 20.0));
    h.pointer(&mut t, Up, 230.0, 70.0, Modifiers::SHIFT);

    // An anchor and a guide, pressed with Shift held.
    h.selection.clear();
    h.pointer(&mut t, Down, 50.0, 150.0, Modifiers::SHIFT);
    h.pointer(&mut t, Drag, 63.0, 190.0, Modifiers::SHIFT);
    assert_eq!(last_offset(&h), (0.0, 40.0));
    h.pointer(&mut t, Up, 63.0, 190.0, Modifiers::SHIFT);
    h.selection.clear();
    h.pointer(&mut t, Down, 0.0, 300.0, Modifiers::SHIFT);
    h.pointer(&mut t, Drag, 40.0, 317.0, Modifiers::SHIFT);
    let guide = h.previews().last().cloned().cloned().unwrap();
    assert_eq!(guide.id, "guide.setProperties");
    assert_eq!((guide.params["x"].as_f64(), guide.params["y"].as_f64()), (Some(40.0), Some(300.0)));
    h.pointer(&mut t, Up, 40.0, 317.0, Modifiers::SHIFT);
}

#[test]
fn beside_rulers_a_guide_moves_by_its_line_and_its_ruler_takes_it() {
    let mut h = Harness::new(test_layer());
    // The view has no origin of its own: y = 400 is 400 points above it.
    h.settings.rulers = Some(Rulers { left: -200.0, top: -400.0 });
    let mut t = SelectTool::default();
    let last = |h: &Harness| h.previews().last().cloned().cloned().unwrap();
    h.pointer(&mut t, Down, 350.0, 300.0, NONE);
    h.pointer(&mut t, Drag, 370.0, 340.0, NONE);
    let moved = last(&h);
    assert_eq!(moved.id, "guide.setProperties");
    assert_eq!((moved.params["x"].as_f64(), moved.params["y"].as_f64(), moved.params.get("angle")), (Some(0.0), Some(340.0), None));
    // The left ruler is not its own, the top one is.
    h.pointer(&mut t, Drag, -250.0, 350.0, NONE);
    assert_eq!(last(&h).id, "guide.setProperties");
    h.pointer(&mut t, Drag, 350.0, 410.0, NONE);
    assert_eq!((last(&h).id.as_str(), &last(&h).params["guides"]), ("guide.remove", &json!([{"scope": "local", "index": 0}])));
    h.selection.clear();
    h.pointer(&mut t, Drag, 350.0, 360.0, NONE);
    assert_eq!((last(&h).id.as_str(), last(&h).params["y"].as_f64()), ("guide.setProperties", Some(360.0)));
    assert_eq!(h.selection.guides.len(), 1, "back from the ruler it is selected again");
    h.pointer(&mut t, Up, 350.0, 420.0, NONE);
    assert_eq!(last(&h).id, "guide.remove");
    assert_eq!((h.count(|a| matches!(a, Action::Begin { .. })), h.count(|a| matches!(a, Action::Commit))), (1, 1));
}

#[test]
fn a_shift_press_adds_to_the_selection_and_drags_it_and_drops_a_selected_object_at_the_release() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.selection = points(&[(0, 0)]);
    h.pointer(&mut t, Down, 100.0, 0.0, Modifiers::SHIFT);
    assert_eq!(h.selection, points(&[(0, 0), (0, 1)]), "added at the press");
    h.pointer(&mut t, Drag, 109.0, 60.0, Modifiers::SHIFT);
    h.pointer(&mut t, Up, 109.0, 60.0, Modifiers::SHIFT);
    let moved = h.previews().last().cloned().cloned().unwrap();
    assert_eq!(moved.params["points"], json!([[0, 0], [0, 1]]));
    assert_eq!(last_offset(&h), (0.0, 60.0));
    assert!(matches!(h.actions.last(), Some(Action::Commit)));
    assert_eq!(h.selection, points(&[(0, 0), (0, 1)]), "a drag keeps the selection");

    // A selected object leaves at the release, and not when the press becomes a drag.
    h.pointer(&mut t, Down, 0.0, 0.0, Modifiers::SHIFT);
    assert_eq!(h.selection, points(&[(0, 0), (0, 1)]));
    h.pointer(&mut t, Drag, 9.0, 60.0, Modifiers::SHIFT);
    h.pointer(&mut t, Up, 9.0, 60.0, Modifiers::SHIFT);
    assert_eq!(h.selection, points(&[(0, 0), (0, 1)]));
    h.click(&mut t, 0.0, 0.0, Modifiers::SHIFT);
    assert_eq!(h.selection, points(&[(0, 1)]));
}

#[test]
fn escape_during_a_drag_cancels_it() {
    let mut h = Harness::new(test_layer());
    let mut tools = Toolbox::new();
    h.run(|cx| tools.pointer(cx, &ev(Down, 100.0, 0.0, NONE)));
    h.run(|cx| tools.pointer(cx, &ev(Drag, 140.0, 30.0, NONE)));
    assert!(tools.busy());
    let out = h.key(&mut tools, Key::Escape, NONE);
    assert!(out.handled);
    assert!(matches!(out.actions.as_slice(), [Action::Cancel]));
    assert!(!tools.busy());
    // The release that follows does nothing.
    let out = h.run(|cx| tools.pointer(cx, &ev(Up, 140.0, 30.0, NONE)));
    assert!(out.actions.is_empty());
}

#[test]
fn snapping_prefers_nodes_over_guides() {
    let mut layer = test_layer();
    layer.info.guides.push(guide(0.0, 100.0, 0.0));
    let scene = Scene::new("A", "m01", &layer);
    let view = View::default();
    let none = Moving::default();
    let s = snap(&scene, &view, Point::new(101.0, 102.0), &none, 4.0);
    assert_eq!((s.kind, s.point, s.node), (Some(SnapKind::Node), Point::new(100.0, 100.0), Some((0, 2))));
    let s = snap(&scene, &view, Point::new(150.0, 101.0), &none, 4.0);
    assert_eq!((s.kind, s.point), (Some(SnapKind::Guide), Point::new(150.0, 100.0)));
    let s = snap(&scene, &view, Point::new(201.0, 52.0), &none, 4.0);
    assert_eq!((s.kind, s.point), (Some(SnapKind::Handle), Point::new(200.0, 50.0)));
    // With nothing else near, lining up with a node on one axis.
    let s = snap(&scene, &view, Point::new(398.0, 60.0), &none, 4.0);
    assert_eq!((s.kind, s.point), (Some(SnapKind::Align), Point::new(400.0, 60.0)));
    assert!(!s.lines.is_empty());
    // Points that move with the drag are not targets.
    let moving = Moving::from_selection(&scene, &points(&[(0, 2)]));
    let s = snap(&scene, &view, Point::new(101.0, 102.0), &moving, 4.0);
    assert_eq!(s.kind, Some(SnapKind::Guide));
}

/// A `shoulderHeight` is the snap line of the glyphs it is for, in place of the x-height.
#[test]
fn drags_snap_to_the_shoulder_height_in_place_of_the_x_height() {
    let mut font = Font::new("Test");
    let mut beh = Glyph::new("beh-ar");
    beh.layers.push(Layer::new("m01", 600.0));
    font.glyphs.push(beh);
    let masters = std::sync::Arc::make_mut(&mut font.masters);
    masters[0].params.set("shoulderHeight", glyphcraft_model::plist::Value::String("620".into()));
    let at = |glyph: &str, y: f64| {
        let scene = Scene::from_font(&font, glyph, None).unwrap();
        snap(&scene, &View::default(), Point::new(250.0, y), &Moving::default(), 4.0).point.y
    };
    assert_eq!((at("beh-ar", 622.0), at("beh-ar", 502.0)), (620.0, 502.0));
    assert_eq!((at("a", 622.0), at("a", 502.0)), (622.0, 500.0));
}

#[test]
fn guide_bands_markers_and_magnetism_snap() {
    use glyphcraft_model::guide_data;
    let view = View::default();
    let none = Moving::default();

    // A 20-unit band above the guide along y = 300: its centre line at y = 310 catches a point
    // 3 units away, before the guide and the second edge.
    let mut layer = test_layer();
    guide_data::set_thickness(&mut layer.info.guides[0], Some(20.0)).unwrap();
    let scene = Scene::new("A", "m01", &layer);
    let s = snap(&scene, &view, Point::new(150.0, 313.0), &none, 4.0);
    assert_eq!((s.kind, s.point), (Some(SnapKind::Guide), Point::new(150.0, 310.0)));
    let s = snap(&scene, &view, Point::new(150.0, 322.0), &none, 4.0);
    assert_eq!(s.point, Point::new(150.0, 320.0));

    // A marker 150 units along the guide offers the line across the guide there.
    let mut layer = test_layer();
    guide_data::set_markers(&mut layer.info.guides[0], &[150.0]).unwrap();
    let scene = Scene::new("A", "m01", &layer);
    let s = snap(&scene, &view, Point::new(152.0, 200.0), &none, 4.0);
    assert_eq!((s.kind, s.point), (Some(SnapKind::Guide), Point::new(150.0, 200.0)));
    assert_eq!(s.lines, vec![(Point::new(150.0, 300.0), Point::new(150.0, 200.0))]);
    // Near the guide too, the point lands where the marker line crosses it.
    let s = snap(&scene, &view, Point::new(152.0, 302.0), &none, 4.0);
    assert_eq!(s.point, Point::new(150.0, 300.0));
    // A drag held to the horizontal axis meets the marker line.
    let s = snap_along(&scene, &view, Point::new(153.0, 200.0), HoldAxis::Horizontal, &none, 4.0);
    assert_eq!((s.kind, s.point), (Some(SnapKind::Guide), Point::new(150.0, 200.0)));

    // Magnetism 2 replaces the snap distance of 8: a point 5 screen points away stays free.
    let mut layer = test_layer();
    let scene = Scene::new("A", "m01", &layer);
    assert_eq!(snap(&scene, &view, Point::new(150.0, 305.0), &none, 8.0).kind, Some(SnapKind::Guide));
    guide_data::set_magnetism(&mut layer.info.guides[0], Some(2.0)).unwrap();
    let scene = Scene::new("A", "m01", &layer);
    let s = snap(&scene, &view, Point::new(150.0, 305.0), &none, 8.0);
    assert_eq!((s.kind, s.point), (None, Point::new(150.0, 305.0)));
    assert_eq!(snap(&scene, &view, Point::new(150.0, 301.0), &none, 8.0).point, Point::new(150.0, 300.0));
    // A stronger magnetism reaches farther than the snap distance; it is in screen points.
    guide_data::set_magnetism(&mut layer.info.guides[0], Some(10.0)).unwrap();
    let scene = Scene::new("A", "m01", &layer);
    assert_eq!(snap(&scene, &view, Point::new(150.0, 309.0), &none, 4.0).point, Point::new(150.0, 300.0));
    let zoomed = View::new(2.0, Point::ZERO);
    assert_eq!(snap(&scene, &zoomed, Point::new(150.0, 309.0), &none, 4.0).kind, None);
}

#[test]
fn ctrl_suspends_snapping_during_a_drag() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.pointer(&mut t, Down, 0.0, 0.0, NONE);
    h.pointer(&mut t, Drag, 99.0, 98.0, NONE);
    let snapped = h.previews().last().cloned().cloned().unwrap();
    assert_eq!((snapped.params["dx"].as_f64(), snapped.params["dy"].as_f64()), (Some(100.0), Some(100.0)));
    h.pointer(&mut t, Drag, 99.0, 98.0, Modifiers::CTRL);
    let free = h.previews().last().cloned().cloned().unwrap();
    assert_eq!((free.params["dx"].as_f64(), free.params["dy"].as_f64()), (Some(99.0), Some(98.0)));
}

#[test]
fn dropping_an_open_end_on_another_joins_them_in_one_step() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.pointer(&mut t, Down, 400.0, 0.0, NONE);
    h.pointer(&mut t, Drag, 350.0, 50.0, NONE);
    h.pointer(&mut t, Drag, 301.0, 101.0, NONE);
    h.pointer(&mut t, Up, 301.0, 101.0, NONE);
    assert_eq!(h.count(|a| matches!(a, Action::Begin { .. })), 1);
    assert!(matches!(h.actions.last(), Some(Action::Commit)));
    let last = h.previews().last().cloned().cloned().unwrap();
    assert_eq!(last.id, "command.batch");
    let steps = last.params["steps"].as_array().unwrap();
    assert_eq!(steps[0]["command"], json!("selection.move"));
    assert_eq!((steps[0]["params"]["dx"].as_f64(), steps[0]["params"]["dy"].as_f64()), (Some(-100.0), Some(100.0)));
    assert_eq!(steps[1]["command"], json!("path.connectNodes"));
    assert_eq!(steps[1]["params"]["points"], json!([[2, 0], [1, 3]]));
}

#[test]
fn alt_click_on_a_line_segment_makes_it_a_curve() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.click(&mut t, 50.0, 1.0, Modifiers::ALT);
    let run: Vec<&Invocation> = h
        .actions
        .iter()
        .filter_map(|a| match a {
            Action::Run { invocation } => Some(invocation),
            _ => None,
        })
        .collect();
    assert_eq!(run.len(), 1);
    assert_eq!(run[0].id, "path.convertSegmentToCurve");
    assert_eq!(run[0].params["segments"], json!([[0, 1]]));
    assert!(run[0].params.get("orthogonal").is_none());
    h.actions.clear();
    h.click(&mut t, 50.0, 1.0, Modifiers::SHIFT.with_alt());
    let Some(Action::Run { invocation }) = h.actions.last() else { panic!("{:?}", h.actions) };
    assert_eq!((invocation.id.as_str(), &invocation.params["orthogonal"]), ("path.convertSegmentToCurve", &json!(true)));
}

#[test]
fn double_clicks_toggle_a_node_or_select_a_path() {
    let mut h = Harness::new(test_layer());
    let mut t = SelectTool::default();
    h.pointer(&mut t, DoubleClick, 50.0, 1.0, NONE);
    assert_eq!(h.selection, points(&[(0, 0), (0, 1), (0, 2), (0, 3)]));
    let out = h.pointer(&mut t, DoubleClick, 0.0, 0.0, NONE);
    let run = runs(&out);
    assert_eq!(run.len(), 1);
    assert_eq!(run[0].id, "path.convertNodes", "both handles at once between straight segments");
    assert_eq!((&run[0].params["points"], &run[0].params["to"]), (&json!([[0, 0]]), &json!("smooth")));
    let mut beside_a_curve = Harness::new(smooth_layer());
    let out = beside_a_curve.pointer(&mut t, DoubleClick, 200.0, 200.0, NONE);
    assert_eq!(runs(&out)[0].id, "path.toggleNodeType");
    let out = h.pointer(&mut t, DoubleClick, 0.0, 0.0, Modifiers::ALT);
    assert_eq!(runs(&out)[0].id, "path.toggleNodeTypeKeepingOutline");
    let out = beside_a_curve.pointer(&mut t, DoubleClick, 200.0, 200.0, Modifiers::SHIFT);
    assert_eq!(runs(&out)[0].id, "path.toggleSuperSmooth");
}

#[test]
fn a_press_goes_through_a_locked_path_which_shows_that_it_is_locked() {
    let mut layer = test_layer();
    if let Some(Shape::Path(p)) = layer.shapes.get_mut(0) {
        p.info.locked = true;
    }
    let mut h = Harness::new(layer);
    let mut t = SelectTool::default();
    h.pointer(&mut t, Move, 100.0, 0.0, NONE);
    assert!(matches!(t.overlays().first(), Some(Overlay::Marker { kind: OverlayKind::HoverLocked, .. })));
    h.pointer(&mut t, Down, 100.0, 0.0, NONE);
    h.pointer(&mut t, Drag, 150.0, 50.0, NONE);
    h.pointer(&mut t, Up, 150.0, 50.0, NONE);
    assert!(h.selection.is_empty());
    assert_eq!(h.count(|a| matches!(a, Action::Begin { .. } | Action::Preview { .. })), 0);
    h.pointer(&mut t, DoubleClick, 50.0, 0.0, NONE);
    assert!(h.selection.is_empty(), "a double click near a segment selects no locked path");
}

#[test]
fn arrow_keys_move_the_selection_by_the_increments() {
    let mut h = Harness::new(test_layer());
    let mut tools = Toolbox::new();
    assert!(!h.key(&mut tools, Key::Right, NONE).handled, "nothing selected");
    h.selection = points(&[(0, 0)]);
    let cases = [
        (Key::Right, NONE, json!(1.0), json!(0.0), None),
        (Key::Left, Modifiers::SHIFT, json!(-10.0), json!(0.0), None),
        (Key::Up, Modifiers::CMD, json!(0.0), json!(100.0), None),
        (Key::Down, Modifiers::ALT, json!(0.0), json!(-1.0), Some("pointsOnly")),
        (Key::Down, Modifiers::ALT.with_ctrl(), json!(0.0), json!(-1.0), Some("nudge")),
    ];
    for (key, mods, dx, dy, mode) in cases {
        let out = h.key(&mut tools, key, mods);
        let run = runs(&out);
        assert_eq!(run.len(), 1, "{key:?} {mods:?}");
        assert_eq!(run[0].id, "selection.move");
        assert_eq!((&run[0].params["dx"], &run[0].params["dy"]), (&dx, &dy), "{key:?} {mods:?}");
        assert_eq!(run[0].params.get("mode").and_then(Value::as_str), mode);
    }
}

#[test]
fn up_and_down_follow_the_slant_while_the_switch_is_on() {
    let mut h = Harness::new(test_layer());
    let mut tools = Toolbox::new();
    h.selection = points(&[(0, 0)]);
    for (on, slant, key, along) in [
        (true, 0.2, Key::Up, true),
        (true, 0.2, Key::Down, true),
        (true, 0.2, Key::Right, false),
        (true, 0.0, Key::Up, false),
        (false, 0.2, Key::Up, false),
    ] {
        h.settings.along_slant = on;
        h.slant = slant;
        let out = h.key(&mut tools, key, Modifiers::SHIFT);
        let params = &runs(&out)[0].params;
        assert_eq!(params.get("alongSlant").is_some(), along, "{key:?}, switch {on}, slant {slant}");
        assert_eq!(params["dx"], if key == Key::Right { json!(10.0) } else { json!(0.0) });
    }
}

/// The slant is a way of its own beside level and upright, whatever the switch says. Only heights snap along it.
#[test]
fn shift_holds_a_drag_to_the_slant_when_that_is_nearest() {
    let mut h = Harness::new(test_layer());
    h.slant = 0.25;
    let mut t = SelectTool::default();
    let along = |h: &Harness| h.previews().last().unwrap().params.get("alongSlant").is_some();
    h.pointer(&mut t, Down, 200.0, 0.0, NONE);
    h.pointer(&mut t, Drag, 211.0, 40.0, Modifiers::SHIFT);
    assert_eq!((last_offset(&h), along(&h)), ((0.0, 40.0), true));
    h.pointer(&mut t, Drag, 223.0, 97.0, Modifiers::SHIFT);
    assert_eq!((last_offset(&h), along(&h)), ((0.0, 100.0), true), "as high as the nodes at 100");
    h.pointer(&mut t, Drag, 201.0, 40.0, Modifiers::SHIFT);
    assert!(!along(&h), "upright is nearer");
    h.pointer(&mut t, Drag, 260.0, 9.0, Modifiers::SHIFT);
    assert_eq!((last_offset(&h).1, along(&h)), (0.0, false), "level is nearer");
    h.pointer(&mut t, Drag, 211.0, 40.0, NONE);
    assert!(!along(&h), "without Shift the drag is free");
    h.pointer(&mut t, Up, 211.0, 40.0, NONE);

    // A lone handle keeps to the axes through its node.
    h.pointer(&mut t, Down, 200.0, 50.0, NONE);
    let before = h.previews().len();
    h.pointer(&mut t, Drag, 224.0, 97.0, Modifiers::SHIFT);
    assert!(h.previews().len() > before && !along(&h));
}

#[test]
fn edit_view_keys_run_their_commands() {
    let mut h = Harness::new(test_layer());
    let mut tools = Toolbox::new();
    h.selection = points(&[(1, 0), (1, 1)]);
    let out = h.key(&mut tools, Key::Return, NONE);
    assert_eq!(runs(&out)[0].id, "path.toggleNodeType");
    assert_eq!(runs(&out)[0].params["points"], json!([[1, 0]]), "only on-curve nodes");
    let out = h.key(&mut tools, Key::Delete, NONE);
    assert_eq!(runs(&out)[0].id, "edit.delete");
    assert_eq!(runs(&out)[0].params["points"], json!([[1, 0], [1, 1]]));
    let out = h.key(&mut tools, Key::Delete, Modifiers::SHIFT);
    assert_eq!(runs(&out)[0].id, "path.deleteAndBreak");
    let out = h.key(&mut tools, Key::Delete, Modifiers { shift: true, ..Modifiers::ALT });
    assert_eq!(runs(&out)[0].id, "path.deleteAndBreakInAllMasters");
    let out = h.key(&mut tools, Key::Tab, NONE);
    assert_eq!(runs(&out)[0].id, "selection.selectNext");
    let out = h.key(&mut tools, Key::Tab, Modifiers::SHIFT);
    assert_eq!(runs(&out)[0].id, "selection.selectPrevious");
    assert!(!h.key(&mut tools, Key::Char('a'), Modifiers::CMD).handled, "global shortcuts pass through");
}

#[test]
fn tool_letters_and_space_choose_tools() {
    let mut h = Harness::new(test_layer());
    let mut tools = Toolbox::new();
    let out = h.key(&mut tools, Key::Char('h'), NONE);
    assert_eq!(runs(&out)[0].params, json!({"tool": "hand"}));
    let out = h.key(&mut tools, Key::Char('v'), Modifiers::SHIFT);
    assert_eq!(runs(&out)[0].params, json!({"tool": "lasso"}));
    let out = h.key(&mut tools, Key::Char('e'), NONE);
    assert_eq!(runs(&out)[0].params, json!({"tool": "erase"}), "every tool's letter comes from the tool list");
    tools.select("erase").unwrap();
    let out = h.key(&mut tools, Key::Char('e'), Modifiers::SHIFT);
    assert_eq!(runs(&out)[0].params, json!({"tool": "knife"}));
    tools.select("knife").unwrap();
    let out = h.key(&mut tools, Key::Char('e'), Modifiers::SHIFT);
    assert_eq!(runs(&out)[0].params, json!({"tool": "erase"}), "Shift+E goes round");
    let out = h.key(&mut tools, Key::Char('e'), NONE);
    assert_eq!(runs(&out)[0].params, json!({"tool": "knife"}), "E keeps the active tool of the button");
    tools.select("select").unwrap();

    let switch = tools.select("lasso").unwrap();
    assert_eq!((switch.tool, switch.previous), ("lasso", "select"));
    assert_eq!(tools.select("zoom").unwrap().previous, "lasso");
    let out = h.key(&mut tools, Key::Char('v'), NONE);
    assert_eq!(runs(&out)[0].params, json!({"tool": "lasso"}), "V returns to the group's last tool");
    assert_eq!(tools.last_in_group("select"), Some("lasso"), "the toolbar's shared button shows it too");
    assert_eq!(tools.last_in_group("annotation"), None, "no annotation tool chosen yet");
    assert!(tools.select("no such tool").is_err());
    assert_eq!(tools.base_id(), "zoom");

    tools.select("select").unwrap();
    assert!(h.key(&mut tools, Key::Space, NONE).handled);
    assert_eq!(tools.active_id(), "hand");
    h.run(|cx| tools.key(cx, &KeyEvent::release(Key::Space, NONE)));
    assert_eq!(tools.active_id(), "select");
    h.key(&mut tools, Key::Space, Modifiers::CMD);
    assert_eq!(tools.active_id(), "zoom");

    let list = tools.list();
    assert_eq!(list["active"], json!("zoom"));
    assert_eq!(list["tools"].as_array().map(Vec::len), Some(TOOLS.len()));
}

#[test]
fn a_drag_in_progress_is_cancelled_by_a_tool_switch() {
    let mut h = Harness::new(test_layer());
    let mut tools = Toolbox::new();
    h.run(|cx| tools.pointer(cx, &ev(Down, 100.0, 0.0, NONE)));
    h.run(|cx| tools.pointer(cx, &ev(Drag, 140.0, 30.0, NONE)));
    let switch = tools.select("select").unwrap();
    assert!(matches!(switch.output.actions.as_slice(), [Action::Cancel]), "choosing the same tool again cancels it too");
    assert!(!tools.busy());
    h.run(|cx| tools.pointer(cx, &ev(Down, 100.0, 0.0, NONE)));
    h.run(|cx| tools.pointer(cx, &ev(Drag, 140.0, 30.0, NONE)));
    let switch = tools.select("hand").unwrap();
    assert!(matches!(switch.output.actions.as_slice(), [Action::Cancel]));
}

/// The point a copy hangs by stands still, and the lines are where the letter around the glyph has them.
#[test]
fn a_placed_scene_leaves_out_the_anchors_it_hangs_by_and_what_is_the_letters() {
    let mut layer = test_layer();
    layer.anchors.push(Anchor::new("_top", 50.0, 500.0));
    let guides = [guide(0.0, 700.0, 0.0)];
    let scene = |by: Option<Affine>| {
        let mut scene = Scene::new("A", "m01", &layer);
        scene.global_guides = &guides;
        scene.metric_lines = vec![0.0, 500.0];
        match by {
            Some(by) => scene.placed_by(by, &["_top".to_string()]),
            None => scene,
        }
    };
    let hit = |scene: &Scene<'_>, x: f64, y: f64| hit_test(scene, &View::default(), Point::new(x, y), 6.0).map(|h| h.hit);
    let anchor = |name: &str| Some(Hit::Anchor { name: name.into() });
    let plain = scene(None);
    assert_eq!(hit(&plain, 50.0, 500.0), anchor("_top"));
    assert!(hit(&plain, 560.0, 700.0).is_some(), "a global guide");
    let moved = scene(Some(Affine::translate((120.0, 100.0))));
    assert_eq!(hit(&moved, 50.0, 500.0), None);
    assert_eq!(hit(&moved, 50.0, 150.0), anchor("top"), "an anchor the place does not come from");
    assert_eq!(hit(&moved, 560.0, 700.0), None);
    assert_eq!(moved.metric_lines, [-100.0, 400.0]);
    assert_eq!(scene(Some(Affine::new([-1.0, 0.0, 0.0, 2.0, 0.0, 0.0]))).metric_lines, [0.0, 250.0], "mirrored and stretched");
    assert!(scene(Some(Affine::rotate(0.5))).metric_lines.is_empty(), "turned");
    assert_eq!(layer.anchors.len(), 2, "the layer keeps them all");
}

#[test]
fn hand_pans_and_zoom_zooms() {
    let mut h = Harness::new(test_layer());
    h.view = View::new(2.0, Point::new(10.0, 500.0));
    let mut hand = HandTool::default();
    h.pointer(&mut hand, Down, 0.0, 0.0, NONE);
    let out = h.pointer(&mut hand, Drag, 10.0, 5.0, NONE);
    assert_eq!(out.actions, vec![Action::View { change: ViewChange::Pan { dx: 20.0, dy: -10.0 } }]);
    h.pointer(&mut hand, Up, 10.0, 5.0, NONE);
    assert!(!hand.busy());

    let mut zoom = ZoomTool::default();
    h.pointer(&mut zoom, Down, 10.0, 10.0, NONE);
    let out = h.pointer(&mut zoom, Up, 10.0, 10.0, NONE);
    assert_eq!(out.actions, vec![Action::View { change: ViewChange::Zoom { factor: ZOOM_STEP, at: Point::new(10.0, 10.0) } }]);
    h.pointer(&mut zoom, Down, 10.0, 10.0, Modifiers::ALT);
    let out = h.pointer(&mut zoom, Up, 10.0, 10.0, Modifiers::ALT);
    assert_eq!(out.actions, vec![Action::View { change: ViewChange::Zoom { factor: 1.0 / ZOOM_STEP, at: Point::new(10.0, 10.0) } }]);
    h.pointer(&mut zoom, Down, 100.0, 50.0, NONE);
    h.pointer(&mut zoom, Drag, 0.0, 0.0, NONE);
    let out = h.pointer(&mut zoom, Up, 0.0, 0.0, NONE);
    assert_eq!(out.actions, vec![Action::View { change: ViewChange::ZoomToRect { x: 0.0, y: 0.0, width: 100.0, height: 50.0 } }]);
}

#[test]
fn components_are_hit_inside_their_outline_and_move_as_shapes() {
    let mut font = Font::new("Test");
    font.glyph_mut("B").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
    let mut c = Component::new("B", 200.0, 0.0);
    // Alone on the layer, the component would be aligned automatically and could not be dragged.
    c.info.alignment = Alignment::Disabled;
    font.glyph_mut("A").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Component(c));
    let scene = Scene::from_font(&font, "A", None).unwrap();
    assert_eq!(scene.components().len(), 1);
    let view = View::default();
    let hit = hit_test(&scene, &view, Point::new(250.0, 50.0), 6.0).unwrap();
    assert_eq!(hit.hit, Hit::Component { shape: 0 });
    assert!(hit_test(&scene, &view, Point::new(150.0, 50.0), 6.0).is_none());
    // The master's metric lines come with the scene: x-height is 500.
    let s = snap(&scene, &view, Point::new(50.0, 498.0), &Moving::default(), 4.0);
    assert_eq!((s.kind, s.point), (Some(SnapKind::Metric), Point::new(50.0, 500.0)));
    // A component's corners are node targets.
    let s = snap(&scene, &view, Point::new(302.0, 101.0), &Moving::default(), 4.0);
    assert_eq!((s.kind, s.point), (Some(SnapKind::Node), Point::new(300.0, 100.0)));

    let selection = Selection::from_items([Item::Shape(0)]);
    let cx = Context { scene: &scene, view, selection: &selection, settings: ToolSettings::default() };
    let mut t = SelectTool::default();
    let mut actions = Vec::new();
    for e in [ev(Down, 250.0, 50.0, NONE), ev(Drag, 260.0, 70.0, Modifiers::CTRL), ev(Up, 260.0, 70.0, Modifiers::CTRL)] {
        actions.extend(t.pointer(&cx, &e).actions);
    }
    let last = actions
        .iter()
        .rev()
        .find_map(|a| match a {
            Action::Preview { invocation } => Some(invocation),
            _ => None,
        })
        .unwrap();
    assert_eq!(last.params, json!({"glyph": "A", "layer": "m01", "shapes": [0], "dx": 10.0, "dy": 20.0}));
}

/// While a path node is dragged near a component, the component's nearby nodes show as small markers; far from it,
/// or with snapping suspended, none do.
#[test]
fn a_drag_near_a_component_shows_its_nodes_as_markers() {
    let mut font = Font::new("Test");
    font.glyph_mut("B").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
    let mut c = Component::new("B", 200.0, 0.0);
    c.info.alignment = Alignment::Disabled;
    {
        let mut glyph = font.glyph_mut("A").unwrap();
        let layer = glyph.layer_mut("m01").unwrap();
        layer.shapes.push(Shape::Component(c));
        layer.shapes.push(Shape::Path(Path::rect(-300.0, 0.0, -200.0, 100.0)));
    }
    let scene = Scene::from_font(&font, "A", None).unwrap();
    let selection = points(&[(1, 2)]);
    let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
    let markers = |t: &SelectTool| t.overlays().into_iter().filter(|o| matches!(o, Overlay::Marker { kind: OverlayKind::ComponentNode, .. })).count();
    let corner = match scene.node(1, 2) {
        Some(n) => n.point(),
        None => Point::new(-200.0, 100.0),
    };
    let mut t = SelectTool::default();
    let _ = t.pointer(&cx, &ev(Down, corner.x, corner.y, NONE));
    // From (-200, 100) to 10 units off the component's corner at (200, 100).
    let _ = t.pointer(&cx, &ev(Drag, 190.0, 100.0, NONE));
    assert!(markers(&t) >= 1, "the corner near the dragged node shows: {:?}", t.overlays());
    let _ = t.pointer(&cx, &ev(Drag, 190.0, 100.0, Modifiers::CTRL));
    assert_eq!(markers(&t), 0, "Ctrl suspends snapping and the markers");
    let _ = t.pointer(&cx, &ev(Drag, -100.0, 400.0, NONE));
    assert_eq!(markers(&t), 0, "far from the component, none show");
    let _ = t.pointer(&cx, &ev(Up, -100.0, 400.0, NONE));
    assert!(component_markers(&scene, &View::default(), Point::new(1.0e9, f64::NAN), &Moving::default(), 4.0).is_empty());
}

/// Drags a component of glyph `A` from inside its outline and returns the actions.
fn drag_component(scene: &Scene) -> Vec<Action> {
    let selection = Selection::from_items([Item::Shape(0)]);
    let cx = Context { scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
    let mut t = SelectTool::default();
    let mut actions = Vec::new();
    for e in [ev(Down, 250.0, 50.0, NONE), ev(Drag, 260.0, 70.0, Modifiers::CTRL), ev(Up, 260.0, 70.0, Modifiers::CTRL)] {
        actions.extend(t.pointer(&cx, &e).actions);
    }
    actions
}

#[test]
fn locked_and_fully_aligned_components_are_not_dragged() {
    // A font whose glyph `A` holds one component of `B` (a 100-unit square) at x 200.
    let font_with = |alignment: Alignment, locked: bool| {
        let mut font = Font::new("Test");
        font.glyph_mut("B").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        let mut c = Component::new("B", 200.0, 0.0);
        c.info.alignment = alignment;
        c.info.locked = locked;
        font.glyph_mut("A").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Component(c));
        font
    };
    let moves = |a: &Action| matches!(a, Action::Begin { .. } | Action::Preview { .. } | Action::Run { .. });

    // Held by an anchor of the letter before it: aligned in both directions.
    let mut font = font_with(Alignment::Default, false);
    font.glyph_mut("B").unwrap().layer_mut("m01").unwrap().anchors.push(Anchor::new("_top", 50.0, 0.0));
    if let Some(letter) = font.glyph_mut("E").unwrap().layer_mut("m01") {
        letter.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        letter.anchors.push(Anchor::new("top", 250.0, 0.0));
    }
    font.glyph_mut("A").unwrap().layer_mut("m01").unwrap().shapes.insert(0, Shape::Component(Component::new("E", 0.0, 0.0)));
    let scene = Scene::from_font(&font, "A", None).unwrap();
    assert!(hit_test(&scene, &View::default(), Point::new(250.0, 50.0), 6.0).unwrap().locked);
    assert!(!drag_component(&scene).iter().any(moves), "an aligned component stays put");

    let font = font_with(Alignment::Disabled, true);
    let scene = Scene::from_font(&font, "A", None).unwrap();
    assert!(!drag_component(&scene).iter().any(moves), "a locked component stays put");

    // Aligned horizontally only, as the default has a component alone on its layer: the drag goes ahead, and
    // `selection.move` keeps its x.
    for alignment in [Alignment::Horizontal, Alignment::Default] {
        let font = font_with(alignment, false);
        let scene = Scene::from_font(&font, "A", None).unwrap();
        assert!(drag_component(&scene).iter().any(|a| matches!(a, Action::Preview { invocation } if invocation.id == "selection.move")));
    }
}

/// What a drag of the component in front at (250, 50) asks for, as (command, its components or shapes) of the last preview.
fn asked_by_drag(font: &Font, tool: &mut SelectTool, selected: &[usize], to: (f64, f64)) -> (Vec<Value>, Option<Action>) {
    let scene = Scene::from_font(font, "A", None).unwrap();
    let selection = Selection::from_items(selected.iter().map(|i| Item::Shape(*i)));
    let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
    let mut actions = Vec::new();
    for e in [ev(Down, 250.0, 50.0, NONE), ev(Drag, 280.0, 90.0, Modifiers::CTRL), ev(Up, to.0, to.1, Modifiers::CTRL)] {
        actions.extend(tool.pointer(&cx, &e).actions);
    }
    let steps = actions.iter().rev().find_map(|a| match a {
        Action::Preview { invocation } => Some(invocation.params["steps"].as_array().unwrap().clone()),
        _ => None,
    });
    (steps.unwrap_or_default(), actions.pop())
}

/// `components.autoAlignedCannotMove`: a drag frees what only stands beside the others and moves it; a mark goes on
/// following its anchor.
#[test]
fn a_component_beside_others_is_freed_by_a_drag() {
    let mut font = Font::new("Test");
    let square = |font: &mut Font, name: &str, width: f64, anchor: (&str, f64, f64)| {
        let mut glyph = font.glyph_mut(name).unwrap();
        let layer = glyph.layer_mut("m01").unwrap();
        layer.width = width;
        layer.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        layer.anchors.push(Anchor::new(anchor.0, anchor.1, anchor.2));
    };
    square(&mut font, "B", 200.0, ("top", 50.0, 100.0));
    square(&mut font, "C", 0.0, ("_top", 50.0, 0.0));
    for (name, x, y) in [("B", 0.0, 0.0), ("B", 200.0, 0.0), ("C", 200.0, 100.0)] {
        font.glyph_mut("A").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Component(Component::new(name, x, y)));
    }

    let (steps, last) = asked_by_drag(&font, &mut SelectTool::default(), &[], (260.0, 70.0));
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_eq!(steps[0]["command"], "component.disableAutomaticAlignment");
    assert_eq!((&steps[0]["params"]["layer"], &steps[0]["params"]["components"]), (&json!("m01"), &json!([1])));
    assert_eq!(steps[1]["command"], "selection.move");
    assert_eq!((steps[1]["params"]["dx"].as_f64(), steps[1]["params"]["dy"].as_f64()), (Some(10.0), Some(20.0)));
    assert!(matches!(last, Some(Action::Commit)));

    // With its mark held too the mark is left out: it follows.
    let (steps, _) = asked_by_drag(&font, &mut SelectTool::default(), &[1, 2], (260.0, 70.0));
    assert_eq!((&steps[0]["params"]["components"], &steps[1]["params"]["shapes"]), (&json!([1]), &json!([1])));

    // Back where it began nothing is freed.
    let (_, last) = asked_by_drag(&font, &mut SelectTool::default(), &[], (250.0, 50.0));
    assert!(matches!(last, Some(Action::Cancel)));

    // An arrow does the same in one press, and the mark follows.
    let pressed = |font: &Font, tool: &str, selected: &[usize]| {
        let scene = Scene::from_font(font, "A", None).unwrap();
        let selection = Selection::from_items(selected.iter().map(|i| Item::Shape(*i)));
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        let mut tools = Toolbox::new();
        tools.select(tool).unwrap();
        runs(&tools.key(&cx, &KeyEvent::press(Key::Right, Modifiers::SHIFT)))[0].clone()
    };
    let run = pressed(&font, "select", &[1, 2]);
    assert_eq!(run.id, "command.batch");
    let steps = run.params["steps"].as_array().unwrap();
    assert_eq!((&steps[0]["command"], &steps[0]["params"]["components"]), (&json!("component.disableAutomaticAlignment"), &json!([1])));
    assert_eq!((&steps[1]["params"]["shapes"], steps[1]["params"]["dx"].as_f64(), steps.len()), (&json!([1]), Some(10.0), 2));
    assert_eq!(pressed(&font, "select", &[2]).id, "selection.move", "a mark alone is not freed");

    // The mark itself stays.
    let scene = Scene::from_font(&font, "A", None).unwrap();
    let selection = Selection::new();
    let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
    let mut tool = SelectTool::default();
    for e in [ev(Down, 250.0, 150.0, NONE), ev(Drag, 280.0, 190.0, Modifiers::CTRL), ev(Up, 280.0, 190.0, Modifiers::CTRL)] {
        assert!(tool.pointer(&cx, &e).actions.iter().all(|a| matches!(a, Action::Select { .. })));
    }

    // The tool for every weight frees it in every weight.
    let mut other = font.glyph("A").unwrap().layers[0].clone();
    (other.id, other.master) = ("m02".into(), "m02".into());
    font.glyph_mut("A").unwrap().layers.push(other);
    let (steps, _) = asked_by_drag(&font, &mut SelectTool::all_layers(), &[], (260.0, 70.0));
    let layers: Vec<&Value> = steps.iter().map(|s| &s["params"]["layer"]).collect();
    assert_eq!(layers, ["m01", "m02", "m01"]);
    assert_eq!(steps[2]["params"]["matchLayers"], json!(true));
    let run = pressed(&font, crate::all_layers::ID, &[1]);
    let layers: Vec<&Value> = run.params["steps"].as_array().unwrap().iter().map(|s| &s["params"]["layer"]).collect();
    assert_eq!(layers, ["m01", "m02", "m01"]);
}

#[test]
fn selection_helpers_follow_the_rows() {
    let layer = test_layer();
    let scene = Scene::new("A", "m01", &layer);
    // Select All: points first, then anchors and components too.
    let first = select_all(&scene, &Selection::new());
    assert_eq!(first.points.len(), 10);
    assert!(first.anchors.is_empty());
    let second = select_all(&scene, &first);
    assert!(second.anchors.contains("top"));
    // Tab walks points in path order, then anchors, then guides, and wraps.
    let order = tab_order(&scene);
    assert_eq!(order.len(), 12);
    assert_eq!(step(&scene, &points(&[(0, 3)]), true), Some(points(&[(1, 0)])));
    let last = Selection::from_items([Item::Guide(GuideRef { scope: GuideScope::Local, index: 0 })]);
    assert_eq!(step(&scene, &last, true), Some(points(&[(0, 0)])));
    assert_eq!(step(&scene, &points(&[(0, 0)]), false), Some(last));
    assert_eq!(step(&scene, &points(&[(0, 0), (0, 1)]), true), None);
    // The target object round-trips through JSON.
    let mut s = points(&[(0, 1)]);
    s.anchors.insert("top".into());
    s.guides.insert(GuideRef { scope: GuideScope::Local, index: 0 });
    let t = Value::Object(s.targets(&scene));
    assert_eq!(t["guides"], json!([{"scope": "local", "index": 0}]));
    assert_eq!(Selection::from_value(&t).unwrap(), s);
}

#[test]
fn hostile_input_never_panics() {
    let nan = f64::NAN;
    let huge = 1e300;
    let mut bad = Layer::new("m01", nan);
    bad.shapes.push(Shape::Path(Path::new(true, vec![on(nan, 0.0), on(huge, -huge), curve(5.0, 5.0)])));
    bad.shapes.push(Shape::Path(Path::new(false, vec![off(1.0, 1.0), on(2.0, 2.0), Node::new(3.0, 3.0, NodeKind::QCurve)])));
    bad.shapes.push(Shape::Path(Path::new(true, vec![off(0.0, 0.0), off(10.0, 0.0), off(10.0, 10.0)])));
    bad.shapes.push(Shape::Path(Path::new(true, Vec::new())));
    let mut q = vec![on(0.0, 0.0)];
    q.extend((0..12_000).map(|i| off(f64::from(i), 1.0)));
    q.push(Node::new(0.0, 2.0, NodeKind::QCurve));
    bad.shapes.push(Shape::Path(Path::new(true, q)));
    bad.shapes.push(Shape::Component(Component::new("missing", nan, 0.0)));
    bad.anchors.push(Anchor::new("x", nan, huge));
    bad.info.guides.push(guide(nan, 0.0, nan));
    bad.info.guides.push(guide(0.0, 0.0, huge));
    let empty = Layer::new("m01", 0.0);

    for layer in [bad, empty, test_layer()] {
        let views = [
            View::default(),
            View::new(nan, Point::new(nan, huge)),
            View::new(0.0, Point::ZERO),
            View::new(-3.0, Point::ZERO),
            View::new(f64::INFINITY, Point::ZERO),
        ];
        for view in views {
            let mut h = Harness::new(layer.clone());
            h.view = view;
            h.selection = points(&[(99, 99), (0, 0), (4, 7)]);
            h.selection.anchors.insert("gone".into());
            h.selection.guides.insert(GuideRef { scope: GuideScope::Global, index: 9 });
            {
                let mut scene = Scene::new("A", "m01", &h.layer);
                let mut outline = BezPath::new();
                outline.move_to((nan, 0.0));
                outline.line_to((huge, huge));
                outline.close_path();
                scene.add_component(5, &outline, false);
                for p in [Point::new(nan, nan), Point::new(huge, -huge), Point::new(0.0, 0.0), Point::new(5.0, 1.0)] {
                    let _ = hit_test(&scene, &view, p, 6.0);
                    let _ = hit_test(&scene, &view, p, nan);
                    let _ = snap(&scene, &view, p, &Moving::from_selection(&scene, &h.selection), 4.0);
                    let _ = snap(&scene, &view, p, &Moving::default(), huge);
                }
                let _ = in_region(&scene, &[Point::new(nan, 0.0), Point::new(huge, huge), Point::new(-huge, 0.0)], false, true);
                let _ = select_all(&scene, &h.selection);
                let _ = step(&scene, &h.selection, true);
                let _ = h.selection.targets(&scene);
                let mut s = h.selection.clone();
                s.retain_valid(&scene);
                assert!(s.points.iter().all(|&(sh, n)| scene.node(sh, n).is_some()));
            }
            let mut tools: Vec<Box<dyn Tool>> = TOOLS.iter().filter_map(|t| make_tool(t.id)).collect();
            for tool in &mut tools {
                for mods in [NONE, Modifiers::ALT.with_ctrl()] {
                    for (x, y) in [(nan, nan), (huge, -huge), (0.0, 0.0), (-huge, huge)] {
                        for kind in [Move, Down, Drag, Drag, Up, DoubleClick, Up] {
                            h.pointer(tool.as_mut(), kind, x, y, mods);
                        }
                    }
                }
                let _ = h.run(|cx| tool.key(cx, &KeyEvent::press(Key::Escape, NONE)));
                let _ = tool.cancel();
            }
            let mut toolbox = Toolbox::new();
            for key in [Key::Left, Key::Up, Key::Return, Key::Delete, Key::Backspace, Key::Tab, Key::Space, Key::Char('v'), Key::Escape] {
                for mods in [NONE, Modifiers::SHIFT, Modifiers::ALT, Modifiers::CMD, Modifiers::ALT.with_ctrl()] {
                    h.key(&mut toolbox, key, mods);
                }
            }
            h.settings = ToolSettings {
                hit_tolerance: nan,
                snap_distance: huge,
                drag_threshold: -1.0,
                increments: [nan, huge, 0.0],
                ..ToolSettings::default()
            };
            let mut t = SelectTool::default();
            for kind in [Down, Drag, Drag, Up] {
                h.pointer(&mut t, kind, 1.0, 1.0, NONE);
            }
        }
    }

    // A lasso drawn with very many points keeps at most the cap.
    let mut h = Harness::new(test_layer());
    let mut lasso = LassoTool::default();
    h.pointer(&mut lasso, Down, 0.0, 0.0, NONE);
    for i in 0..(MAX_LASSO_POINTS + 5_000) {
        let a = i as f64 * 0.01;
        h.pointer(&mut lasso, Drag, 1000.0 * a.cos(), 1000.0 * a.sin() + i as f64, NONE);
    }
    match lasso.overlays().first() {
        Some(Overlay::Polygon { points, .. }) => assert!(points.len() <= MAX_LASSO_POINTS),
        other => panic!("expected the lasso outline, got {other:?}"),
    }
    h.pointer(&mut lasso, Up, 0.0, 0.0, NONE);

    // A selection read from outside is capped and checked.
    let list: Vec<Value> = (0..=MAX_SELECTION_LIST).map(|_| json!([0, 0])).collect();
    let too_many = json!({ "points": Value::Array(list) });
    assert!(Selection::from_value(&too_many).is_err());
    assert!(Selection::from_value(&json!({"points": [["x", -1]]})).is_err());
    assert!(Selection::from_value(&json!({"guides": [{"scope": "sideways", "index": 0}]})).is_err());
    assert_eq!(Selection::from_value(&json!({})).unwrap(), Selection::new());
}

#[test]
fn key_names_and_modifier_names_parse() {
    assert_eq!(Key::parse("ArrowLeft"), Some(Key::Left));
    assert_eq!(Key::parse("Enter"), Some(Key::Return));
    assert_eq!(Key::parse("V"), Some(Key::Char('v')));
    assert_eq!(Key::parse(" "), Some(Key::Space));
    assert_eq!(Key::parse("Hyper"), None);
    assert_eq!(Modifiers::from_names(["shift", "Option"]), Ok(Modifiers::SHIFT.with_alt()));
    assert!(Modifiers::from_names(["fn"]).is_err());
}

#[test]
fn the_font_sets_the_arrow_increments() {
    let mut font = Font::new("Test");
    std::sync::Arc::make_mut(&mut font.info).settings.keyboard_increment_big = Some(20.0);
    std::sync::Arc::make_mut(&mut font.info).settings.keyboard_increment_huge = Some(f64::NAN);
    let s = ToolSettings::default().with_font(&font);
    assert_eq!(s.increments, [1.0, 20.0, 100.0]);
}

/// One open path: a corner (0,0), handles (0,100) (100,200), a smooth node (200,200), handles
/// (300,200) (400,100), and a corner (400,0).
fn smooth_layer() -> Layer {
    let mut layer = Layer::new("m01", 600.0);
    let mut node = curve(200.0, 200.0);
    node.smooth = true;
    let nodes = vec![on(0.0, 0.0), off(0.0, 100.0), off(100.0, 200.0), node, off(300.0, 200.0), off(400.0, 100.0), curve(400.0, 0.0)];
    layer.shapes.push(Shape::Path(Path::new(false, nodes)));
    layer
}

/// Press at `from` and drag to `to` with `mods`, then release; the last preview.
fn modifier_drag(h: &mut Harness, from: (f64, f64), to: (f64, f64), mods: Modifiers) -> Invocation {
    let mut t = SelectTool::default();
    h.actions.clear();
    h.pointer(&mut t, Down, from.0, from.1, mods);
    h.pointer(&mut t, Drag, (from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0, mods);
    h.pointer(&mut t, Drag, to.0, to.1, mods);
    h.pointer(&mut t, Up, to.0, to.1, mods);
    assert_eq!(h.count(|a| matches!(a, Action::Commit)), 1, "one interaction");
    h.previews().last().cloned().cloned().unwrap()
}

#[test]
fn alt_on_a_handle_changes_its_length_and_ctrl_alt_mirrors_it() {
    let mut h = Harness::new(smooth_layer());
    let (node, handle) = {
        let Shape::Path(path) = &h.layer.shapes[0] else { panic!("a path") };
        (path.nodes[3].point(), path.nodes[4].point())
    };
    let stretched = |inv: &Invocation| {
        assert_eq!((inv.id.as_str(), &inv.params["points"]), ("selection.move", &json!([[0, 4]])));
        assert!(inv.params.get("mode").is_none() && inv.params.get("duplicate").is_none());
        let to = handle + Vec2::new(inv.params["dx"].as_f64().unwrap(), inv.params["dy"].as_f64().unwrap());
        assert!((handle - node).cross(to - node).abs() < 1e-6 && to != handle, "on its own line: {to:?}");
    };
    stretched(&modifier_drag(&mut h, (300.0, 200.0), (337.0, 261.0), Modifiers::ALT));
    assert!(matches!(h.actions.iter().find(|a| matches!(a, Action::Begin { .. })), Some(Action::Begin { label }) if label == "Move"));

    let mirrored = modifier_drag(&mut h, (300.0, 200.0), (337.0, 261.0), Modifiers::ALT.with_ctrl());
    assert_eq!(mirrored.params["mode"], json!("mirror"));
    assert_eq!((mirrored.params["dx"].as_f64(), mirrored.params["dy"].as_f64()), (Some(37.0), Some(61.0)), "Ctrl suspends snapping");

    // Alt added during the drag does the same; it does not nudge.
    let mut t = SelectTool::default();
    h.actions.clear();
    h.pointer(&mut t, Down, 300.0, 200.0, NONE);
    h.pointer(&mut t, Drag, 320.0, 230.0, NONE);
    h.pointer(&mut t, Drag, 337.0, 261.0, Modifiers::ALT);
    stretched(h.previews().last().unwrap());
}

/// A handle opposite a straight segment has a lock beside it. A click on it makes the node a corner; the handle stays
/// selected.
#[test]
fn a_click_on_the_lock_frees_the_handle() {
    let mut layer = Layer::new("m01", 600.0);
    let mut node = on(100.0, 0.0);
    node.smooth = true;
    layer.shapes.push(Shape::Path(Path::new(false, vec![on(0.0, 0.0), node, off(150.0, 0.0), off(200.0, 50.0), curve(200.0, 100.0)])));
    let mut h = Harness::new(layer);
    h.selection = points(&[(0, 2)]);
    // The sign is 9 right and 22 above the handle, 20 by 18.
    let out = h.pointer(&mut SelectTool::default(), Down, 169.0, 13.0, NONE);
    let run = runs(&out);
    assert_eq!((run[0].id.as_str(), &run[0].params["points"]), ("path.toggleNodeTypeKeepingOutline", &json!([[0, 1]])));
    assert_eq!(h.selection, points(&[(0, 2)]));

    for other in [vec![(0, 3)], vec![(0, 1)], vec![(0, 2), (0, 3)]] {
        assert_eq!(node_facts::locked_handle(&h.layer, &points(&other)), None, "{other:?}");
    }
}

#[test]
fn alt_on_lone_nodes_moves_only_them_and_a_selected_segment_still_duplicates() {
    let mut h = Harness::new(test_layer());
    let lone = modifier_drag(&mut h, (300.0, 100.0), (337.0, 161.0), Modifiers::ALT);
    assert_eq!(lone.params["points"], json!([[1, 3]]));
    assert_eq!(lone.params["mode"], json!("pointsOnly"));
    assert!(lone.params.get("duplicate").is_none());
    assert!(matches!(h.actions.iter().find(|a| matches!(a, Action::Begin { .. })), Some(Action::Begin { label }) if label == "Move"));

    // The two ends of the line: a whole segment to copy.
    h.selection = points(&[(2, 0), (2, 1)]);
    let copy = modifier_drag(&mut h, (400.0, 0.0), (437.0, 61.0), Modifiers::ALT);
    assert_eq!(copy.params["duplicate"], json!(true));
    assert!(copy.params.get("mode").is_none());
}

/// An implied node of a quadratic segment is grabbed with its two handles; Alt on the segment elsewhere reshapes it.
#[test]
fn an_implied_node_drags_its_two_handles() {
    let mut layer = Layer::new("m01", 600.0);
    let mut end = on(200.0, 0.0);
    end.kind = NodeKind::QCurve;
    layer.shapes.push(Shape::Path(Path::new(false, vec![on(0.0, 0.0), off(0.0, 100.0), off(200.0, 100.0), end])));
    let mut h = Harness::new(layer);
    let inv = modifier_drag(&mut h, (100.0, 100.0), (120.0, 130.0), NONE);
    assert_eq!(h.selection, points(&[(0, 1), (0, 2)]));
    assert_eq!((inv.id.as_str(), &inv.params["points"]), ("selection.move", &json!([[0, 1], [0, 2]])));
    h.selection = Selection::new();
    let inv = modifier_drag(&mut h, (25.0, 75.0), (20.0, 90.0), Modifiers::ALT);
    assert_eq!((inv.id.as_str(), &inv.params["segment"]), ("path.reshapeSegment", &json!([0, 3])));
}

#[test]
fn alt_on_a_curve_segment_reshapes_it() {
    let mut h = Harness::new(test_layer());
    // (231.25, 68.75) is the curve's point at t = 0.5.
    let inv = modifier_drag(&mut h, (231.25, 68.75), (241.25, 88.75), Modifiers::ALT);
    assert!(matches!(h.actions.iter().find(|a| matches!(a, Action::Begin { .. })), Some(Action::Begin { label }) if label == "Reshape Segment"));
    assert_eq!(inv.id, "path.reshapeSegment");
    assert_eq!(inv.params["segment"], json!([1, 3]));
    let t = inv.params["t"].as_f64().unwrap();
    assert!((t - 0.5).abs() < 0.01, "t = {t}");
    let to = (inv.params["to"][0].as_f64().unwrap(), inv.params["to"][1].as_f64().unwrap());
    assert!((to.0 - 241.25).abs() < 0.5 && (to.1 - 88.75).abs() < 0.5, "to = {to:?}");
    assert!(h.previews().iter().all(|i| i.id == "path.reshapeSegment"), "no move is sent");
    assert_eq!(h.selection, points(&[(1, 0), (1, 3)]), "the press selects the segment's ends");

    assert!(inv.params.get("turn").is_none(), "Alt keeps the directions");
    h.selection = Selection::new();
    let bent = modifier_drag(&mut h, (231.25, 68.75), (241.25, 88.75), NONE);
    assert_eq!((bent.id.as_str(), &bent.params["turn"]), ("path.reshapeSegment", &json!(true)));

    // A line segment has no handles: Alt-dragging it copies it.
    h.selection = Selection::new();
    let line = modifier_drag(&mut h, (450.0, 0.0), (487.0, 61.0), Modifiers::ALT);
    assert_eq!(line.id, "selection.move");
    assert_eq!(line.params["duplicate"], json!(true));
}

/// Shape 0: the two nodes the tests drag, (10,10) and (60,80). Shape 1: two nodes that stay,
/// (300,183) and (63,600).
fn magnetic_layer() -> Layer {
    let mut layer = Layer::new("m01", 1000.0);
    layer.shapes.push(Shape::Path(Path::new(false, vec![on(10.0, 10.0), on(60.0, 80.0)])));
    layer.shapes.push(Shape::Path(Path::new(false, vec![on(300.0, 183.0), on(63.0, 600.0)])));
    layer
}

/// Drags the two nodes of shape 0 by its first one to `to`: the offset and the overlays.
fn magnetic_drag(scene: &Scene, to: (f64, f64), mods: Modifiers) -> ((f64, f64), Vec<Overlay>) {
    let selection = points(&[(0, 0), (0, 1)]);
    let cx = Context { scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
    let mut t = SelectTool::default();
    let _ = t.pointer(&cx, &ev(Down, 10.0, 10.0, NONE));
    let _ = t.pointer(&cx, &ev(Drag, 40.0, 40.0, mods));
    let out = t.pointer(&cx, &ev(Drag, to.0, to.1, mods));
    let p = out
        .actions
        .iter()
        .find_map(|a| match a {
            Action::Preview { invocation } => Some(invocation.params.clone()),
            _ => None,
        })
        .unwrap();
    ((p["dx"].as_f64().unwrap(), p["dy"].as_f64().unwrap()), t.overlays())
}

fn snap_line(from: (f64, f64), to: (f64, f64)) -> Overlay {
    Overlay::Line { kind: OverlayKind::SnapLine, from: Point::new(from.0, from.1), to: Point::new(to.0, to.1) }
}

#[test]
fn another_dragged_node_lines_up_and_each_axis_takes_its_own() {
    let mut layer = magnetic_layer();
    // Only (300,183) stays: the second node, at (61,181), pulls y.
    layer.shapes[1] = Shape::Path(Path::new(false, vec![on(300.0, 183.0)]));
    let (offset, overlays) = magnetic_drag(&Scene::new("A", "m01", &layer), (11.0, 111.0), NONE);
    assert_eq!(offset, (1.0, 103.0));
    assert!(overlays.contains(&snap_line((11.0, 183.0), (300.0, 183.0))), "{overlays:?}");

    // With (63,600) too, x comes from it and y still from (300,183), and both show.
    let layer = magnetic_layer();
    let (offset, overlays) = magnetic_drag(&Scene::new("A", "m01", &layer), (11.0, 111.0), NONE);
    assert_eq!(offset, (3.0, 103.0));
    assert!(overlays.contains(&snap_line((13.0, 183.0), (300.0, 183.0))), "{overlays:?}");
    assert!(overlays.contains(&snap_line((63.0, 113.0), (63.0, 600.0))), "{overlays:?}");

    // Ctrl turns it off.
    let (offset, overlays) = magnetic_drag(&Scene::new("A", "m01", &layer), (11.0, 111.0), Modifiers::CTRL);
    assert_eq!(offset, (1.0, 101.0));
    assert!(!overlays.iter().any(|o| matches!(o, Overlay::Line { .. })));

    // The dragged nodes' own places pull nothing.
    let mut alone = magnetic_layer();
    alone.shapes[1] = Shape::Path(Path::new(false, vec![on(300.0, 183.0)]));
    let (offset, _) = magnetic_drag(&Scene::new("A", "m01", &alone), (12.0, 11.0), NONE);
    assert_eq!(offset, (2.0, 1.0));

    // Held horizontal by Shift, x alone is filled: the second node, at x 298, goes to 300.
    let (offset, _) = magnetic_drag(&Scene::new("A", "m01", &layer), (248.0, 14.0), Modifiers::SHIFT);
    assert_eq!(offset, (240.0, 0.0));
}

fn triangle(at: (f64, f64)) -> BezPath {
    let mut path = BezPath::new();
    path.move_to(at);
    path.line_to((at.0 + 100.0, at.1 + 30.0));
    path.line_to((at.0 + 40.0, at.1 + 90.0));
    path.close_path();
    path
}

#[test]
fn a_dragged_node_lines_up_with_a_components_node() {
    let mut layer = magnetic_layer();
    layer.shapes.truncate(1);
    let mut scene = Scene::new("A", "m01", &layer);
    scene.add_component(1, &triangle((400.0, 183.0)), false);
    let (offset, _) = magnetic_drag(&scene, (11.0, 111.0), NONE);
    assert_eq!(offset, (1.0, 103.0));
}

#[test]
fn background_components_and_anchors_are_targets_while_the_background_shows() {
    let mut font = Font::new("Test");
    font.glyph_mut("B").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
    {
        let mut glyph = font.glyph_mut("A").unwrap();
        let layer = glyph.layer_mut("m01").unwrap();
        let mut background = layer.info.background.take().unwrap_or_default();
        background.shapes.push(Shape::Component(Component::new("B", 207.0, 13.0)));
        background.anchors.push(Anchor::new("top", 41.0, 233.0));
        layer.info.background = Some(background);
    }
    let mut scene = Scene::from_font(&font, "A", None).unwrap();
    let view = View::default();
    for (near, on_it) in [((208.0, 112.0), (207.0, 113.0)), ((42.0, 232.0), (41.0, 233.0))] {
        let near = Point::new(near.0, near.1);
        let on_it = Point::new(on_it.0, on_it.1);
        scene.background_shown = true;
        let s = snap(&scene, &view, near, &Moving::default(), 4.0);
        assert_eq!((s.kind, s.point), (Some(SnapKind::Node), on_it));
        scene.background_shown = false;
        assert_ne!(snap(&scene, &view, near, &Moving::default(), 4.0).point, on_it);
    }
}

#[test]
fn two_thousand_dragged_nodes_find_the_one_match_among_ten_thousand() {
    let mut layer = Layer::new("m01", 600.0);
    let line = |from: f64, count: u32| (0..count).map(|i| on(from + 20.0 * f64::from(i), from + 20.0 * f64::from(i))).collect::<Vec<_>>();
    layer.shapes.push(Shape::Path(Path::new(false, line(0.0, 2000))));
    let mut stay = line(1_000_000.0, 10_000);
    // 3 units above the last dragged node.
    stay.push(on(-5000.0, 39_983.0));
    layer.shapes.push(Shape::Path(Path::new(false, stay)));
    let scene = Scene::new("A", "m01", &layer);
    let selection = Selection::from_items([Item::Shape(0)]);
    let moving = Moving::from_selection(&scene, &selection);
    let magnetic = crate::magnetic::Magnetic::new(&scene, &selection, &moving, Point::ZERO, false);
    let mut s = crate::snap::Snap::none(Point::ZERO);
    magnetic.apply(&mut s, Point::ZERO, None, 4.0);
    assert_eq!(s.point, Point::new(0.0, 3.0));
    assert!(s.lines.len() <= crate::magnetic::MAX_MAGNETIC_LINES);
}

#[test]
fn a_press_after_a_lost_release_cancels_the_drag_before_it() {
    let mut h = Harness::new(test_layer());
    h.settings.bounding_box = true;
    h.selection = points(&[(0, 0), (0, 1), (0, 2), (0, 3)]);
    let mut t = SelectTool::default();
    h.pointer(&mut t, Down, 0.0, 0.0, NONE);
    h.pointer(&mut t, Drag, 40.0, 30.0, NONE);
    // The next press lands on the box's top right knob, which another part of the tool takes.
    let out = h.pointer(&mut t, Down, 106.0, 106.0, NONE);
    assert_eq!(out.actions.first(), Some(&Action::Cancel));
    let out = h.pointer(&mut t, Drag, 146.0, 146.0, NONE);
    assert!(
        matches!(out.actions.as_slice(), [Action::Begin { .. }, Action::Preview { invocation }] if invocation.id == "transform.scale"),
        "{out:?}"
    );
    assert_eq!(h.pointer(&mut t, Up, 146.0, 146.0, NONE).actions, [Action::Commit]);
    assert!(!t.busy());
}

#[test]
fn joining_an_open_end_keeps_what_followed_the_drag() {
    let mut layer = Layer::new("m01", 600.0);
    let mut middle = on(50.0, 50.0);
    middle.smooth = true;
    layer.shapes.push(Shape::Path(Path::new(false, vec![on(0.0, 0.0), middle, on(100.0, 100.0)])));
    layer.shapes.push(Shape::Path(Path::new(false, vec![on(200.0, 20.0), on(300.0, 20.0)])));
    let mut h = Harness::new(layer);
    h.settings.power_nudge = true;
    let mut t = SelectTool::default();
    h.pointer(&mut t, Down, 100.0, 100.0, NONE);
    h.pointer(&mut t, Drag, 201.0, 21.0, NONE);
    h.pointer(&mut t, Up, 201.0, 21.0, NONE);
    let last = h.previews().last().cloned().cloned().unwrap();
    let steps = last.params["steps"].as_array().unwrap();
    let ids: Vec<&str> = steps.iter().map(|s| s["command"].as_str().unwrap()).collect();
    assert_eq!(ids, ["selection.move", "selection.move", "path.connectNodes"]);
    let follower = &steps[0]["params"];
    assert_eq!((&follower["points"], follower["dx"].as_f64(), follower["dy"].as_f64()), (&json!([[0, 1]]), Some(50.0), Some(-40.0)));
    assert_eq!((steps[1]["params"]["dx"].as_f64(), steps[1]["params"]["dy"].as_f64()), (Some(100.0), Some(-80.0)));
}

#[test]
fn hidden_guides_are_neither_hit_nor_stepped_through() {
    let layer = test_layer();
    let mut scene = Scene::new("A", "m01", &layer);
    let at = |scene: &Scene| hit_test(scene, &View::default(), Point::new(10.0, 300.0), 6.0).map(|h| h.hit);
    assert!(matches!(at(&scene), Some(Hit::Guide { .. })));
    assert!(tab_order(&scene).iter().any(|i| matches!(i, Item::Guide(_))));
    scene.guides_shown = false;
    assert_eq!(at(&scene), None);
    assert!(!tab_order(&scene).iter().any(|i| matches!(i, Item::Guide(_))));
}

#[test]
fn a_box_dragged_back_to_nothing_adds_no_shape() {
    let mut h = Harness::new(test_layer());
    let mut t = PrimitiveTool::rectangle();
    h.pointer(&mut t, Down, 320.0, 420.0, NONE);
    h.pointer(&mut t, Drag, 380.0, 480.0, NONE);
    let out = h.pointer(&mut t, Up, 320.0, 480.0, NONE);
    assert_eq!(out.actions, [Action::Cancel], "no width, no rectangle");
    assert!(!t.busy());
}

/// Locks the path or component at `at`.
fn lock_shape(layer: &mut Layer, at: usize) {
    match layer.shapes.get_mut(at) {
        Some(Shape::Path(p)) => p.info.locked = true,
        Some(Shape::Component(c)) => c.info.locked = true,
        _ => {}
    }
}

/// What is locked is not picked, not taken by a selection box, Select All, Invert or Tab, and leaves a selection made
/// before it was locked.
#[test]
fn what_is_locked_cannot_be_selected() {
    type Lock = fn(&mut Layer, &mut [Guide]);
    let guide_item = |scope| Item::Guide(GuideRef { scope, index: 0 });
    let kinds: [(&str, Lock, Point, Item); 5] = [
        ("path", |l, _| lock_shape(l, 2), Point::new(400.0, 0.0), Item::Point(2, 0)),
        ("component", |l, _| lock_shape(l, 3), Point::new(650.0, 50.0), Item::Shape(3)),
        ("anchor", |l, _| l.anchors[0].info.locked = true, Point::new(50.0, 150.0), Item::Anchor("top".into())),
        ("local guide", |l, _| l.info.guides[0].locked = true, Point::new(750.0, 300.0), guide_item(GuideScope::Local)),
        ("global guide", |_, g| g[0].locked = true, Point::new(750.0, 400.0), guide_item(GuideScope::Global)),
    ];
    let view = View::default();
    let everything = [Point::new(-10.0, -10.0), Point::new(800.0, -10.0), Point::new(800.0, 800.0), Point::new(-10.0, 800.0)];
    for (name, lock, at, item) in kinds {
        for locked in [false, true] {
            let mut layer = test_layer();
            layer.shapes.push(Shape::Component(Component::new("B", 600.0, 0.0)));
            let mut global = [guide(0.0, 400.0, 0.0)];
            if locked {
                lock(&mut layer, &mut global);
            }
            let mut scene = Scene::new("A", "m01", &layer);
            scene.global_guides = &global;
            scene.add_component(3, &Path::rect(600.0, 0.0, 700.0, 100.0).to_bez().unwrap(), false);
            let mut kept = Selection::from_items([item.clone(), Item::Point(0, 0)]);
            kept.retain_shown(&scene);
            assert!(kept.contains(&Item::Point(0, 0)), "{name}: the rest stays selected");
            let all = select_all(&scene, &select_all(&scene, &Selection::new()));
            let boxed = in_region(&scene, &everything, false, true);
            let picked = pick_test(&scene, &view, at, 4.0, true).is_some_and(|h| h.items().contains(&item));
            let ways = [picked, kept.contains(&item), tab_order(&scene).contains(&item)];
            assert_eq!(ways, [!locked; 3], "{name}: pressed, kept, Tab; locked: {locked}");
            // Neither takes a guide.
            let takes = !locked && !matches!(item, Item::Guide(_));
            assert_eq!([all.contains(&item), boxed.contains(&item)], [takes; 2], "{name}: Select All, box; locked: {locked}");
            assert!(hit_test_with_corners(&scene, &view, at, 4.0).is_some_and(|h| h.items().contains(&item)), "{name}: the menu finds it");
        }
    }
}

/// A kind of thing on the canvas: how it is hidden, where it lies and its item.
type Hidden = (&'static str, fn(&mut Scene<'_>), Point, Item);

/// What the canvas does not draw is not hit, not taken by a selection box, Select All or Tab, and leaves the selection.
#[test]
fn what_is_not_drawn_is_neither_hit_nor_selected() {
    let mut layer = test_layer();
    let note = glyphcraft_model::Annotation {
        id: Default::default(),
        kind: "Plus".into(),
        x: 700.0,
        y: 500.0,
        angle: 0.0,
        text: None,
        width: 0.0,
        extra: Default::default(),
    };
    layer.info.annotations.push(note);
    let global = [guide(0.0, 400.0, 0.0), guide(0.0, 450.0, 0.0)];
    let guide_item = |scope, index| Item::Guide(GuideRef { scope, index });
    let kinds: [Hidden; 6] = [
        ("node", |s| s.nodes_shown = false, Point::new(400.0, 0.0), Item::Point(2, 0)),
        ("handle", |s| s.nodes_shown = false, Point::new(200.0, 50.0), Item::Point(1, 1)),
        ("anchor", |s| s.anchors_shown = false, Point::new(50.0, 150.0), Item::Anchor("top".into())),
        ("local guide", |s| s.guides_shown = false, Point::new(650.0, 300.0), guide_item(GuideScope::Local, 0)),
        ("global guide", |s| s.guides_shown = false, Point::new(650.0, 400.0), guide_item(GuideScope::Global, 0)),
        ("filtered guide", |s| s.hidden_global_guides = vec![1], Point::new(650.0, 450.0), guide_item(GuideScope::Global, 1)),
    ];
    let view = View::default();
    let everything = [Point::new(-10.0, -10.0), Point::new(800.0, -10.0), Point::new(800.0, 800.0), Point::new(-10.0, 800.0)];
    for (name, hide, at, item) in kinds {
        let mut scene = Scene::new("A", "m01", &layer);
        scene.global_guides = &global;
        let hit = |scene: &Scene<'_>| hit_test_with_corners(scene, &view, at, 4.0).is_some_and(|h| h.items() == [item.clone()]);
        let one = Selection::from_items([item.clone()]);
        let kept = |scene: &Scene<'_>| {
            let mut s = one.clone();
            s.retain_shown(scene);
            s == one
        };
        assert!(hit(&scene) && kept(&scene) && tab_order(&scene).contains(&item), "{name} while it shows");
        hide(&mut scene);
        assert!(hit_test_with_corners(&scene, &view, at, 4.0).is_none(), "{name}: hit");
        assert!(!kept(&scene), "{name}: stays selected");
        assert!(!tab_order(&scene).contains(&item), "{name}: reached by Tab");
        assert!(!in_region(&scene, &everything, false, true).contains(&item), "{name}: in a selection box");
        let all = select_all(&scene, &select_all(&scene, &Selection::new()));
        assert!(!all.contains(&item) && !crate::selection::invert(&scene, &Selection::new()).contains(&item), "{name}: in Select All");
    }

    let mut scene = Scene::new("A", "m01", &layer);
    let mut notes = Selection::from_items([Item::Annotation(0)]);
    notes.retain_shown(&scene);
    assert_eq!(notes.len(), 1);
    scene.annotations_shown = false;
    notes.retain_shown(&scene);
    assert!(notes.is_empty() && scene.shown_annotations().is_empty(), "a hidden note");

    let mut scene = Scene::new("A", "m01", &layer);
    scene.nodes_shown = false;
    assert!(crate::hit::segment_test(&scene, &view, Point::new(450.0, 0.0), 4.0).is_none(), "a segment stands for its two nodes");
    let mut scene = Scene::new("A", "m01", &layer);
    scene.focus = Some(vec![0]);
    let mut held = points(&[(0, 0), (2, 0)]);
    held.retain_shown(&scene);
    assert_eq!(held, points(&[(0, 0)]), "a path outside the focus shows no nodes");
}
