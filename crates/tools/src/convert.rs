//! The Convert Node tool.
//!
//! | Gesture | Result |
//! |---|---|
//! | click a corner | smooth, with both handles at once (`path.convertNodes`) |
//! | click a smooth node, or any node while Corner is chosen | a corner without handles |
//! | click with Keep Curve Shape | `path.toggleNodeTypeKeepingOutline`: the handles stay where they are |
//! | drag from a node | both handles, opposite and of equal length; `Shift` keeps to steps of 45°, in an italic also to the italic angle |
//! | drag a handle | its node becomes a corner and the handle moves alone |
//!
//! Which of the two handles follows the pointer is settled when the drag begins, by the side it goes to: the outline does
//! not cross itself at the node.

use glyphcraft_geom::Point;
use serde_json::{Value, json};

use crate::draw::constrain;
use crate::event::{Key, KeyEvent, Modifiers, PointerEvent, PointerKind};
use crate::geometry::{dist, finite};
use crate::hit::{Hit, HitResult, hit_test, pick_test};
use crate::node_facts::owner;
use crate::options::Convert;
use crate::output::{Action, Invocation, Output, Overlay, OverlayKind};
use crate::scene::Scene;
use crate::selection::Selection;
use crate::tool::{Context, Tool};

/// Handles shorter than this, in font units, count as none.
const MIN_HANDLE: f64 = 1e-6;

/// What the press is on. Addresses are those before the drag: its previews start from there.
#[derive(Clone, Copy, Debug)]
enum Grip {
    /// A node, whether it is smooth, and the ways its path comes from and goes to.
    Node { smooth: bool, from: Option<Point>, to: Option<Point> },
    /// A handle, and its node when that is smooth.
    Handle { smooth: Option<usize> },
}

#[derive(Clone, Copy, Debug)]
struct Press {
    shape: usize,
    node: usize,
    at: Point,
    grip: Grip,
    last: Point,
    /// While dragged: 1 when the pointer has the handle towards the next node, -1 when it has the other one.
    side: Option<f64>,
}

impl Press {
    fn of(scene: &Scene, hit: &HitResult) -> Option<Self> {
        let (shape, node, grip) = match hit.hit {
            Hit::Node { shape, node } => {
                let path = scene.path(shape)?;
                let segments = path.segments();
                let at = |i: usize| path.nodes.get(i).map(|n| n.point());
                let from = segments.iter().find(|g| g.end == node).and_then(|g| at(g.start));
                let to = segments.iter().find(|g| g.start == node).and_then(|g| at(g.end));
                (shape, node, Grip::Node { smooth: path.nodes.get(node)?.smooth, from, to })
            }
            Hit::Handle { shape, node } => {
                let path = scene.path(shape)?;
                let smooth = owner(path, node).filter(|&n| path.nodes.get(n).is_some_and(|n| n.smooth));
                (shape, node, Grip::Handle { smooth })
            }
            _ => return None,
        };
        Some(Self { shape, node, at: hit.at, grip, last: hit.at, side: None })
    }

    /// The side the pointer pulls to.
    fn side(&self, pos: Point) -> f64 {
        match self.grip {
            Grip::Node { from: Some(from), to: Some(to), .. } if (pos - self.at).dot(to - from) < 0.0 => -1.0,
            Grip::Node { from: Some(_), to: None, .. } => -1.0,
            _ => 1.0,
        }
    }

    fn preview(&self, scene: &Scene, mods: Modifiers) -> Option<Invocation> {
        let pos = if mods.shift { constrain(self.at, self.last, scene.slant) } else { self.last };
        let pull = (pos - self.at) * self.side.unwrap_or(1.0);
        if !(pull.hypot().is_finite() && pull.hypot() > MIN_HANDLE) {
            return None;
        }
        let params = |extra: Value| crate::draw::params(&scene.target(), extra);
        Some(match self.grip {
            Grip::Node { .. } => {
                let extra = json!({"points": [[self.shape, self.node]], "to": "smooth", "handle": [pull.x, pull.y]});
                Invocation::new("path.convertNodes", params(extra))
            }
            Grip::Handle { smooth } => {
                let mut steps = Vec::new();
                if let Some(node) = smooth {
                    let corner = to_corner(scene, self.shape, node);
                    steps.push(json!({"command": corner.id, "params": corner.params}));
                }
                let moved = json!({"points": [[self.shape, self.node]], "dx": pull.x, "dy": pull.y});
                steps.push(json!({"command": "selection.move", "params": params(moved)}));
                Invocation::new("command.batch", json!({"label": "Convert Node", "steps": steps}))
            }
        })
    }

    fn click(&self, cx: &Context<'_>) -> Option<Invocation> {
        let Grip::Node { smooth, .. } = self.grip else { return None };
        let options = cx.settings.options;
        let to = if smooth || options.convert == Convert::Corner { "corner" } else { "smooth" };
        let id = if options.keep_shape { "path.toggleNodeTypeKeepingOutline" } else { "path.convertNodes" };
        let extra = json!({"points": [[self.shape, self.node]], "to": to});
        Some(Invocation::new(id, crate::draw::params(&cx.scene.target(), extra)))
    }
}

/// Makes `node` a corner and leaves its handles where they are.
pub(crate) fn to_corner(scene: &Scene, shape: usize, node: usize) -> Invocation {
    let extra = json!({"points": [[shape, node]], "to": "corner"});
    Invocation::new("path.toggleNodeTypeKeepingOutline", crate::draw::params(&scene.target(), extra))
}

/// The Convert Node tool.
#[derive(Clone, Debug, Default)]
pub struct ConvertTool {
    press: Option<Press>,
    hover: Option<HitResult>,
}

fn is_point(hit: &HitResult) -> bool {
    matches!(hit.hit, Hit::Node { .. } | Hit::Handle { .. })
}

impl ConvertTool {
    fn hit(cx: &Context<'_>, pos: Point) -> Option<HitResult> {
        pick_test(cx.scene, &cx.view, pos, cx.settings.hit_tolerance, false).filter(is_point)
    }
}

impl Tool for ConvertTool {
    fn id(&self) -> &'static str {
        "convert"
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        match ev.kind {
            PointerKind::Move => {
                let locked = || hit_test(cx.scene, &cx.view, ev.pos, cx.settings.hit_tolerance).filter(is_point);
                self.hover = Self::hit(cx, ev.pos).or_else(locked);
                Output::default()
            }
            PointerKind::Down => {
                let mut out = self.cancel();
                out.handled = true;
                match Self::hit(cx, ev.pos) {
                    Some(hit) => {
                        out.push(Action::Select { selection: Selection::from_items(hit.items()) });
                        self.press = if hit.locked { None } else { Press::of(cx.scene, &hit) };
                    }
                    None if !cx.selection.is_empty() => out.push(Action::Select { selection: Selection::new() }),
                    None => {}
                }
                out
            }
            PointerKind::Drag => {
                let Some(press) = &mut self.press else { return Output::default() };
                let mut out = Output::handled();
                press.last = ev.pos;
                if press.side.is_none() {
                    if dist(cx.view.to_screen(press.at), cx.view.to_screen(ev.pos)) < cx.settings.drag_threshold {
                        return out;
                    }
                    press.side = Some(press.side(ev.pos));
                    out.push(Action::Begin { label: "Convert Node".into() });
                }
                out.actions.extend(press.preview(cx.scene, ev.mods).map(|invocation| Action::Preview { invocation }));
                out
            }
            PointerKind::Up => {
                let Some(mut press) = self.press.take() else { return Output::default() };
                let mut out = Output::handled();
                if press.side.is_some() {
                    press.last = ev.pos;
                    out.actions.extend(press.preview(cx.scene, ev.mods).map(|invocation| Action::Preview { invocation }));
                    out.push(Action::Commit);
                } else if let Some(invocation) = press.click(cx) {
                    out.push(Action::Run { invocation });
                }
                out
            }
            // Its two clicks did their work.
            PointerKind::DoubleClick => Output::handled(),
        }
    }

    fn key(&mut self, _: &Context<'_>, ev: &KeyEvent) -> Output {
        if ev.pressed && ev.key == Key::Escape && self.busy() {
            let mut out = self.cancel();
            out.handled = true;
            return out;
        }
        Output::default()
    }

    fn modifiers(&mut self, cx: &Context<'_>, mods: Modifiers) -> Output {
        let mut out = Output::default();
        if let Some(press) = self.press.filter(|p| p.side.is_some())
            && let Some(invocation) = press.preview(cx.scene, mods)
        {
            out.push(Action::Preview { invocation });
        }
        out
    }

    fn cancel(&mut self) -> Output {
        self.hover = None;
        match self.press.take() {
            Some(press) if press.side.is_some() => Output::with(Action::Cancel),
            _ => Output::default(),
        }
    }

    fn busy(&self) -> bool {
        self.press.is_some()
    }

    fn overlays(&self) -> Vec<Overlay> {
        let hover = self.hover.as_ref().filter(|_| self.press.is_none());
        hover.map(|h| Overlay::Marker { kind: if h.locked { OverlayKind::HoverLocked } else { OverlayKind::Hover }, at: h.at }).into_iter().collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use glyphcraft_model::{Layer, Node, NodeKind, Path, Shape};

    use super::*;
    use crate::{ToolOptions, ToolSettings, View};

    const NONE: Modifiers = Modifiers::NONE;

    /// A square of 100, and an open curve whose last node is smooth.
    fn layer() -> Layer {
        let mut layer = Layer::new("m01", 600.0);
        layer.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        let at = |x: f64, y: f64, kind: NodeKind| Node::new(x, y, kind);
        let mut smooth = at(300.0, 100.0, NodeKind::Curve);
        smooth.smooth = true;
        let nodes = vec![
            at(200.0, 0.0, NodeKind::Line),
            at(200.0, 50.0, NodeKind::OffCurve),
            at(250.0, 100.0, NodeKind::OffCurve),
            smooth,
            at(400.0, 100.0, NodeKind::Line),
        ];
        layer.shapes.push(Shape::Path(Path::new(false, nodes)));
        layer
    }

    fn gesture(options: ToolOptions, steps: &[(PointerKind, f64, f64)], mods: Modifiers) -> Vec<Action> {
        let layer = layer();
        let scene = Scene::new("A", "m01", &layer);
        let selection = Selection::new();
        let cx =
            Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings { options, ..ToolSettings::default() } };
        let mut tool = ConvertTool::default();
        let mut out = Output::default();
        for &(kind, x, y) in steps {
            out.extend(tool.pointer(&cx, &PointerEvent::new(kind, x, y, mods)));
        }
        assert!(!tool.busy());
        out.actions
    }

    use PointerKind::{Down, Drag, Up};

    #[test]
    fn a_click_changes_the_type_as_the_bar_says() {
        let click = |options: ToolOptions, x: f64, y: f64| {
            let done = gesture(options, &[(Down, x, y), (Up, x, y)], NONE);
            let Some(Action::Run { invocation }) = done.last() else { panic!("{done:?}") };
            (invocation.id.clone(), invocation.params["to"].clone())
        };
        let plain = ToolOptions::default();
        assert_eq!(click(plain, 100.0, 0.0), ("path.convertNodes".into(), json!("smooth")));
        assert_eq!(click(plain, 300.0, 100.0), ("path.convertNodes".into(), json!("corner")));
        assert_eq!(click(ToolOptions { convert: Convert::Corner, ..plain }, 100.0, 0.0).1, json!("corner"));
        assert_eq!(click(ToolOptions { keep_shape: true, ..plain }, 100.0, 0.0).0, "path.toggleNodeTypeKeepingOutline");
    }

    #[test]
    fn a_drag_pulls_the_handle_on_its_side_and_a_handle_leaves_its_node() {
        let last = |steps: &[(PointerKind, f64, f64)], mods: Modifiers| {
            let done = gesture(ToolOptions::default(), steps, mods);
            assert!(matches!(done.last(), Some(Action::Commit)), "{done:?}");
            let shown = done.iter().rev().find_map(|a| if let Action::Preview { invocation } = a { Some(invocation.clone()) } else { None });
            shown.unwrap()
        };
        // At (100, 0) the outline comes from (0, 0) and goes to (100, 100).
        let on = last(&[(Down, 100.0, 0.0), (Drag, 130.0, 20.0), (Up, 130.0, 20.0)], NONE);
        assert_eq!((on.id.as_str(), &on.params["handle"]), ("path.convertNodes", &json!([30.0, 20.0])));
        let back = last(&[(Down, 100.0, 0.0), (Drag, 70.0, -20.0), (Up, 70.0, -20.0)], NONE);
        assert_eq!(back.params["handle"], json!([30.0, 20.0]), "the pointer has the other handle");
        let level = last(&[(Down, 100.0, 0.0), (Drag, 130.0, 5.0), (Up, 130.0, 5.0)], Modifiers::SHIFT);
        assert!(level.params["handle"][1].as_f64().unwrap().abs() < 1e-6, "{level:?}");

        let alone = last(&[(Down, 250.0, 100.0), (Drag, 250.0, 130.0), (Up, 250.0, 130.0)], NONE);
        let steps = alone.params["steps"].as_array().unwrap();
        assert_eq!((&steps[0]["params"]["points"], &steps[0]["params"]["to"]), (&json!([[1, 3]]), &json!("corner")));
        assert_eq!((&steps[1]["params"]["points"], &steps[1]["params"]["dy"]), (&json!([[1, 2]]), &json!(30.0)));
    }
}
