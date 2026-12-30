//! The Draw tool (`P`): paths built node by node (`[[tool]] draw`, `docs/spec/03a` § 5, § 12,
//! § 15).
//!
//! | Gesture | Result |
//! |---|---|
//! | click | a node; the next clicks add nodes to the same path, joined by straight segments |
//! | drag | a node with two handles; the segment before it is a curve |
//! | `Alt` during the drag | only the outgoing handle follows the pointer; the incoming one stays (a corner with handles) |
//! | `Cmd` during the drag | only the outgoing handle's length changes; both handles keep their angle |
//! | `Alt`+drag from a node that is no end to go on from | a handle is pulled out of it ([`crate::pull`]); without a drag the press is a click |
//! | `Space` during the drag | the node moves, with its handles |
//! | `Shift` | the new node keeps to 45° steps from the previous one, a dragged handle to 45° steps from its node |
//! | click the last node of the path being drawn | its handle towards the next node goes: a straight segment follows; a drag pulls out a new one |
//! | click the other end of the path being drawn | close the path |
//! | click an open end of another path | while drawing: join the two paths; otherwise: continue that path from that end |
//! | click a node, not drawing | the path opens there ([`open_steps`]): two ends on the same spot |
//! | click an inner node of the path being drawn | `edit.delete`: the node goes, the shape stays as far as it can |
//! | click a segment, not drawing, or one of the path being drawn | `path.insertNode` at the clicked place: the path gets a node there and keeps its shape; with `Alt` in all masters |
//! | click a segment or a node of another path while drawing | the next node of the path being drawn, there (the clicked path is left alone) |
//! | `Shift`+click a segment that gets a node | `path.insertNode` at the extremum or inflection nearest to the click; with `Alt` in all masters; a segment without one takes a plain click |
//! | `Backspace` (the end node selected, or nothing) | `edit.delete` of the last node; the drawing goes on from the one before |
//! | `Escape`, another tool | end the path |
//!
//! Each node placed is one interaction, so one undo step, of existing commands: `path.addPath`
//! for a path's first node; for the others a `command.batch` that adds the new segment as a path
//! of its own and joins it on with `path.connectNodes` (then `path.closeOpenPaths` to close). The
//! handle that leaves the last node, from the drag that placed it, stays with the tool until the
//! next node uses it. A segment with a handle at one end only keeps the other one in its node.
//!
//! In a glyph (else a font) with quadratic curves the drawn curves are quadratic: the dragged
//! handles are the segment's off-curve points, two of them or the only one there is.
//!
//! A sign beside the pointer says what a click does before one clicks ([`Sign`]); both go by `DrawTool::aim`.
//!
//! Undo and redo keep the drawing: the tool follows its path by its end nodes, and goes on from
//! the end the path has. It ends when the path is gone or closed.

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_4;

use glyphcraft_geom::{CubicBez, ParamCurve, Point, QuadBez, Vec2};
use glyphcraft_model::{Node, NodeKind, Path};
use serde_json::{Map, Value, json};

use crate::event::{Key, KeyEvent, Modifiers, PointerEvent, PointerKind};
use crate::geometry::{dist, finite};
use crate::hit::{Hit, HitResult, hit_test, segment_test};
use crate::output::{Action, Invocation, Output, Overlay, OverlayKind, Sign};
use crate::pull::Pull;
use crate::scene::Scene;
use crate::segment::segments;
use crate::selection::{Item, Selection};
use crate::snap::{Moving, snap};
use crate::stroked::{self, stroked};
use crate::tool::{Context, Tool};
use crate::view::View;

/// Straight pieces the preview of a curved segment is drawn with.
const PREVIEW_STEPS: usize = 16;
/// Handles shorter than this, in font units, count as none.
const MIN_HANDLE: f64 = 1e-6;
/// How far, in font units, an end node may be from where the tool put it: placed nodes are rounded.
const SAME_PLACE: f64 = 1.0;
/// Segment parameters this close to an end are the end node, not a place to insert.
const END_T: f64 = 1e-6;

/// `p` moved onto the nearest 45° direction from `origin`, or along the italic angle or at right angles to it.
pub(crate) fn constrain(origin: Point, p: Point, slant: f64) -> Point {
    let v = p - origin;
    let len = v.hypot();
    if !len.is_finite() || len < MIN_HANDLE {
        return p;
    }
    let a = (v.y.atan2(v.x) / FRAC_PI_4).round() * FRAC_PI_4;
    let u = Vec2::new(a.cos(), a.sin());
    crate::geometry::slanted(origin, p, origin + u * v.dot(u), slant).1
}

fn unit(v: Vec2) -> Option<Vec2> {
    let len = v.hypot();
    (len.is_finite() && len >= MIN_HANDLE).then(|| v / len)
}

/// `h` when it is a usable handle of `node`.
fn handle(node: Point, h: Point) -> Option<Point> {
    (finite(h) && dist(h, node) >= MIN_HANDLE).then_some(h)
}

/// The two handles of the segment from `a` to `b`, given the one at each end that is known. The other one stays in its
/// node, so that a straight edge beside a corner stays straight.
fn handles_between(a: Point, ha: Option<Point>, hb: Option<Point>, b: Point) -> Option<(Point, Point)> {
    (ha.is_some() || hb.is_some()).then(|| (ha.unwrap_or(a), hb.unwrap_or(b)))
}

fn kind_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Line => "line",
        NodeKind::Curve => "curve",
        NodeKind::QCurve => "qcurve",
        NodeKind::OffCurve => "offcurve",
    }
}

fn off(p: Point) -> Value {
    json!({"x": p.x, "y": p.y, "type": "offcurve"})
}

/// The off-curve points of the segment from `a` to `b`, given the handle at each end that is
/// known; none for a straight segment. A quadratic segment takes the handles there are.
fn off_curves(a: Point, ha: Option<Point>, hb: Option<Point>, b: Point, quadratic: bool) -> Vec<Point> {
    if quadratic {
        return [ha, hb].into_iter().flatten().collect();
    }
    handles_between(a, ha, hb, b).map_or_else(Vec::new, |(h1, h2)| vec![h1, h2])
}

/// The nodes of a path from `a` to `b` (`path.addPath`), and how many there are.
fn piece(a: Point, hs: &[Point], b: Point, b_smooth: bool, quadratic: bool) -> (Value, usize) {
    let mut nodes = vec![json!({"x": a.x, "y": a.y})];
    nodes.extend(hs.iter().map(|&h| off(h)));
    nodes.push(if hs.is_empty() {
        json!({"x": b.x, "y": b.y, "smooth": b_smooth})
    } else {
        json!({"x": b.x, "y": b.y, "type": if quadratic { "qcurve" } else { "curve" }, "smooth": b_smooth})
    });
    let len = nodes.len();
    (Value::Array(nodes), len)
}

/// Points along the segment from `a` to `b` with the off-curve points `hs`, without `a`.
fn samples(a: Point, hs: &[Point], b: Point, quadratic: bool) -> Vec<Point> {
    let at = |k: usize| k as f64 / PREVIEW_STEPS as f64;
    match hs {
        [] => vec![b],
        &[h1, h2] if !quadratic => {
            let c = CubicBez::new(a, h1, h2, b);
            (1..=PREVIEW_STEPS).map(|k| c.eval(at(k))).collect()
        }
        _ => {
            let mut out = Vec::new();
            let mut from = a;
            for (i, &h) in hs.iter().enumerate() {
                let to = hs.get(i + 1).map_or(b, |next| h.midpoint(*next));
                let q = QuadBez::new(from, h, to);
                out.extend((1..=PREVIEW_STEPS).map(|k| q.eval(at(k))));
                from = to;
            }
            out
        }
    }
}

/// `base` (glyph and layer) with the entries of `extra`.
pub(crate) fn params(base: &Map<String, Value>, extra: Value) -> Value {
    let mut m = base.clone();
    if let Value::Object(e) = extra {
        m.extend(e);
    }
    Value::Object(m)
}

fn step(command: &str, base: &Map<String, Value>, extra: Value) -> Value {
    json!({"command": command, "params": params(base, extra)})
}

fn batch(label: &str, steps: Vec<Value>) -> Invocation {
    Invocation::new("command.batch", json!({"label": label, "steps": steps}))
}

fn select_point(shape: usize, node: usize) -> Action {
    Action::Select { selection: Selection::from_items([Item::Point(shape, node)]) }
}

/// The open path being drawn: new nodes go after its last node, or before its first.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawing {
    shape: usize,
    /// New nodes go before the first node (the path was continued at its start).
    at_start: bool,
    /// The path's node count when the tool last saw it.
    count: usize,
    /// The handle leaving the end node towards the next node, from the drag that placed it.
    pending: Option<Point>,
}

impl Drawing {
    fn end_index(&self) -> usize {
        if self.at_start { 0 } else { self.count.saturating_sub(1) }
    }

    fn other_index(&self) -> usize {
        if self.at_start { self.count.saturating_sub(1) } else { 0 }
    }

    /// The path `shape` as one this drawing could go on with: its node count, where its end node
    /// is, and where the node at its other end is. `None` for a closed path.
    fn ends(&self, scene: &Scene, shape: usize) -> Option<(usize, Point, Point)> {
        let path = scene.path(shape)?;
        if path.closed || !scene.shape_editable(shape) {
            return None;
        }
        let (first, last) = (path.nodes.first()?, path.nodes.last()?);
        let (end, other) = if self.at_start { (first, last) } else { (last, first) };
        (end.on_curve() && other.on_curve()).then(|| (path.nodes.len(), end.point(), other.point()))
    }
}

/// The node a drag places and the handles it pulls out of it.
#[derive(Clone, Copy, Debug)]
struct Handles {
    node: Point,
    down: Point,
    last: Point,
    mods: Modifiers,
    /// The pointer has moved past the drag threshold.
    dragging: bool,
    /// The handle towards the next segment.
    out: Option<Point>,
    /// The handle of the segment that ends at the node.
    inn: Option<Point>,
    smooth: bool,
    /// While `Alt` is held: the incoming handle as it was when `Alt` went down.
    alt_in: Option<Option<Point>>,
    /// While `Cmd` is held: the direction both handles keep.
    cmd_dir: Option<Vec2>,
    /// While `Space` is held: the pointer, the node and its handles when `Space` went down.
    space: Option<(Point, Point, Option<Point>, Option<Point>)>,
}

impl Handles {
    fn new(node: Point, down: Point, mods: Modifiers, inn: Option<Point>) -> Self {
        Self { node, down, last: down, mods, dragging: false, out: None, inn, smooth: false, alt_in: None, cmd_dir: None, space: None }
    }

    fn update(&mut self, view: &View, slant: f64, threshold: f64, pos: Point, mods: Modifiers, space: bool) {
        if !finite(pos) {
            return;
        }
        self.last = pos;
        self.mods = mods;
        if space {
            let (from, node, out, inn) = *self.space.get_or_insert((pos, self.node, self.out, self.inn));
            let d = pos - from;
            self.node = node + d;
            self.out = out.map(|p| p + d);
            self.inn = inn.map(|p| p + d);
            return;
        }
        self.space = None;
        if !self.dragging {
            if dist(view.to_screen(self.down), view.to_screen(pos)) < threshold {
                return;
            }
            self.dragging = true;
        }
        let node = self.node;
        let d = if mods.shift { constrain(node, pos, slant) } else { pos };
        if mods.alt {
            let kept = *self.alt_in.get_or_insert(self.inn);
            self.cmd_dir = None;
            self.out = handle(node, d);
            self.inn = kept;
            self.smooth = false;
            return;
        }
        self.alt_in = None;
        if mods.cmd {
            let dir = self.cmd_dir.or_else(|| self.out.and_then(|o| unit(o - node))).or_else(|| unit(d - node));
            if let Some(u) = dir {
                self.cmd_dir = Some(u);
                self.out = handle(node, node + u * (d - node).dot(u).max(0.0));
                return;
            }
        }
        self.cmd_dir = None;
        self.out = handle(node, d);
        self.inn = self.out.map(|o| node + (node - o));
        self.smooth = self.out.is_some();
    }

    fn overlays(&self, both: bool) -> Vec<Overlay> {
        if !self.dragging {
            return Vec::new();
        }
        let mut v = Vec::new();
        for h in [self.out, if both { self.inn } else { None }].into_iter().flatten() {
            v.push(Overlay::Line { kind: OverlayKind::DrawHandle, from: self.node, to: h });
            v.push(Overlay::Marker { kind: OverlayKind::DrawHandle, at: h });
        }
        v
    }
}

/// An open end a gesture finishes on: its address, position and type, and the handle next to
/// it in its path, if there is one.
#[derive(Clone, Copy, Debug)]
struct End {
    shape: usize,
    node: usize,
    at: Point,
    smooth: bool,
    adjacent: Option<(usize, Point)>,
}

impl End {
    fn of(scene: &Scene, shape: usize, node: usize) -> Option<Self> {
        let path = scene.path(shape)?;
        let n = path.nodes.get(node)?;
        let next = if node == 0 { 1 } else { node.checked_sub(1)? };
        let adjacent = path.nodes.get(next).filter(|h| h.kind == NodeKind::OffCurve).map(|h| (next, h.point()));
        Some(Self { shape, node, at: n.point(), smooth: n.smooth, adjacent })
    }

    /// The handle on the far side of the end, mirrored through it, for a smooth end.
    fn mirrored(&self) -> Option<Point> {
        let (_, h) = self.adjacent.filter(|_| self.smooth)?;
        handle(self.at, self.at + (self.at - h))
    }
}

/// What a press does at a place.
#[derive(Clone, Debug)]
enum Aim {
    /// The end of the path being drawn, or an open end to go on from: a drag pulls its handle out.
    Pull { d: Drawing, at: Point },
    /// The other end of the path being drawn.
    Close { d: Drawing, end: Point, other: End },
    /// An open end of another path.
    Join { d: Drawing, end: Point, other: End },
    /// A segment gets a node at `at`.
    Add { shape: usize, node: usize, at: Point },
    /// A node goes.
    Delete { shape: usize, node: usize },
    /// A path opens at a node, with these steps; `ends` is the node its last end is then.
    Open { shape: usize, node: usize, end: usize, steps: Vec<Value> },
    /// A new node, on what is under the pointer.
    Place(Option<HitResult>),
}

#[derive(Clone, Debug)]
enum Kind {
    /// The first node of a new path, at shape index `shape`.
    Start { shape: usize },
    /// A node added at the end of the path being drawn.
    Append { d: Drawing, end: Point },
    /// The other end of the path being drawn: close it.
    Close { d: Drawing, end: Point, other: End },
    /// An open end of another path: join the paths.
    Join { d: Drawing, end: Point, other: End },
}

/// A press that edits through an interaction.
#[derive(Clone, Debug)]
struct Placing {
    kind: Kind,
    h: Handles,
    /// Glyph and layer, for every command's parameters.
    base: Map<String, Value>,
    /// The layer's shape count at the press: the index a path added now gets.
    shapes: usize,
    /// The drawn curves are quadratic.
    quadratic: bool,
    /// The thickness of the stroke a new path gets.
    stroke: Option<f64>,
    sent: Option<Value>,
}

/// The `curve` of path.addPath for a piece the tool built: its node kinds already follow the path being drawn.
fn curve_name(quadratic: bool) -> &'static str {
    if quadratic { "quadratic" } else { "cubic" }
}

impl Placing {
    fn invocation(&self) -> Invocation {
        let h = &self.h;
        let m = self.shapes;
        let quadratic = self.quadratic;
        match &self.kind {
            Kind::Start { .. } => {
                let node = json!({"x": h.node.x, "y": h.node.y, "smooth": h.smooth});
                let add = Invocation::new("path.addPath", params(&self.base, json!({"closed": false, "nodes": [node]})));
                // The nodes that follow join this path, and take its stroke.
                stroked(add, &self.base, m, self.stroke)
            }
            Kind::Append { d, end } => {
                let hs = off_curves(*end, d.pending, h.inn, h.node, quadratic);
                let (nodes, _) = piece(*end, &hs, h.node, h.smooth, quadratic);
                let mut steps = vec![
                    step("path.addPath", &self.base, json!({"closed": false, "nodes": nodes, "curve": curve_name(quadratic)})),
                    step("path.connectNodes", &self.base, json!({"points": [[d.shape, d.end_index()], [m, 0]]})),
                ];
                if d.at_start {
                    // Joining at the first node turns the path round; this turns it back.
                    steps.push(step("path.reverseContours", &self.base, json!({"shapes": [d.shape]})));
                }
                batch("Draw", steps)
            }
            Kind::Close { d, end, other } => {
                // The closing segment runs from the last node to the first.
                let (a, ha, b, hb) = if d.at_start { (other.at, h.inn, *end, d.pending) } else { (*end, d.pending, other.at, h.inn) };
                let (nodes, _) = piece(a, &off_curves(a, ha, hb, b, quadratic), b, false, quadratic);
                let mut steps = self.far_handle(other);
                steps.push(step("path.addPath", &self.base, json!({"closed": false, "nodes": nodes, "curve": curve_name(quadratic)})));
                steps.push(step("path.connectNodes", &self.base, json!({"points": [[d.shape, d.count.saturating_sub(1)], [m, 0]]})));
                steps.push(step("path.closeOpenPaths", &self.base, json!({"shapes": [d.shape]})));
                steps.push(step("path.reverseContours", &self.base, json!({"shapes": [d.shape], "holes": true})));
                batch("Close Path", steps)
            }
            Kind::Join { d, end, other } => {
                let smooth = if self.shapes_far_handle(other) { h.smooth } else { other.smooth };
                let hs = off_curves(*end, d.pending, h.inn, other.at, quadratic);
                let (nodes, len) = piece(*end, &hs, other.at, smooth, quadratic);
                let mut steps = self.far_handle(other);
                steps.push(step("path.addPath", &self.base, json!({"closed": false, "nodes": nodes, "curve": curve_name(quadratic)})));
                steps.push(step("path.connectNodes", &self.base, json!({"points": [[d.shape, d.end_index()], [m, 0]]})));
                // The joined segment ends the drawn path now, whichever end it was drawn from.
                let joined = d.count + len - 2;
                steps.push(step("path.connectNodes", &self.base, json!({"points": [[d.shape, joined], [other.shape, other.node]]})));
                batch("Connect Nodes", steps)
            }
        }
    }

    /// Whether the drag shapes the handle on the far side of the end the gesture finishes on.
    fn shapes_far_handle(&self, other: &End) -> bool {
        self.h.dragging && self.h.out.is_some() && other.adjacent.is_some()
    }

    /// The steps that move the handle on the far side of `other` to the dragged handle, and give
    /// the node the type the drag gives it. Run before anything changes the indices.
    fn far_handle(&self, other: &End) -> Vec<Value> {
        let (Some((index, at)), Some(out), true) = (other.adjacent, self.h.out, self.h.dragging) else { return Vec::new() };
        let mut steps = Vec::new();
        if other.smooth != self.h.smooth {
            let to = if self.h.smooth { "smooth" } else { "corner" };
            steps.push(step("path.toggleNodeType", &self.base, json!({"points": [[other.shape, other.node]], "to": to, "keepOutline": true})));
        }
        steps.push(step("selection.move", &self.base, json!({"points": [[other.shape, index]], "dx": out.x - at.x, "dy": out.y - at.y})));
        steps
    }

    fn preview(&mut self) -> Option<Action> {
        let invocation = self.invocation();
        if self.sent.as_ref() == Some(&invocation.params) {
            return None;
        }
        self.sent = Some(invocation.params.clone());
        Some(Action::Preview { invocation })
    }

    /// The drawing after the interaction is committed, and the point to select.
    fn finish(&self) -> (Option<Drawing>, Option<(usize, usize)>) {
        let h = &self.h;
        match &self.kind {
            Kind::Start { shape } => (Some(Drawing { shape: *shape, at_start: false, count: 1, pending: h.out }), Some((*shape, 0))),
            Kind::Append { d, end } => {
                let added = off_curves(*end, d.pending, h.inn, h.node, self.quadratic).len() + 1;
                let next = Drawing { count: d.count + added, pending: h.out, ..*d };
                (Some(next), Some((next.shape, next.end_index())))
            }
            Kind::Close { d, .. } => (None, Some((d.shape, d.other_index()))),
            Kind::Join { .. } => (None, None),
        }
    }
}

#[derive(Clone, Debug, Default)]
enum Gesture {
    #[default]
    Idle,
    Placing(Box<Placing>),
    /// The end of the path being drawn (or an open end to continue from) pressed: a drag pulls
    /// out the handle towards the next node.
    Pull {
        h: Box<Handles>,
        d: Drawing,
    },
    /// A press with `Alt` on a node: a drag pulls a handle out of it. Without one, the press is made again as a plain click.
    Node(Box<Pull>, PointerEvent),
    /// A press whose command runs on release, and the node to select then.
    Click(Invocation, Option<(usize, usize)>),
}

/// The Draw tool.
#[derive(Clone, Debug, Default)]
pub struct DrawTool {
    gesture: Gesture,
    drawing: Option<Drawing>,
    /// Where the end of the path being drawn is.
    end_pos: Option<Point>,
    /// Where the node at its other end is.
    other_pos: Option<Point>,
    /// The handle that left the end node when the path had each node count: what an undo or a
    /// redo to that count gives back.
    trail: BTreeMap<usize, Option<Point>>,
    /// The layer's shape count as the tool last saw it.
    shapes: usize,
    /// The drawn curves are quadratic.
    quadratic: bool,
    hover: Option<Point>,
    /// What a click does where the pointer is, and where the node it adds comes.
    sign: Option<(Sign, Option<Point>)>,
    /// Where a click added or deleted a node, until the pointer leaves that place.
    done_at: Option<Point>,
    /// `Space` is held during the press.
    space: bool,
}

impl DrawTool {
    /// Brings the drawing in line with the scene: another edit, an undo or a redo may have
    /// changed its path. Ends it when the path is gone.
    fn refresh(&mut self, cx: &Context<'_>) {
        self.find_path(cx.scene);
        self.quadratic = self.draws_quadratic(cx);
    }

    fn find_path(&mut self, scene: &Scene) {
        match self.drawing.and_then(|d| self.found_again(scene, d)) {
            Some((d, end, other)) => self.resume(d, Some(end), Some(other), scene.layer.shapes.len()),
            None => self.stop(),
        }
    }

    /// Whether the next segment is quadratic: as the curves of the path being drawn, else as was chosen, else as the layer's new curves.
    fn draws_quadratic(&self, cx: &Context<'_>) -> bool {
        let scene = cx.scene;
        self.drawing
            .and_then(|d| scene.layer.shapes.get(d.shape))
            .and_then(|shape| glyphcraft_model::curve_type::quadratic_curves(std::slice::from_ref(shape)))
            .or(cx.settings.options.quadratic)
            .unwrap_or_else(|| scene.draws_quadratic())
    }

    fn resume(&mut self, d: Drawing, end: Option<Point>, other: Option<Point>, shapes: usize) {
        self.drawing = Some(d);
        self.shapes = shapes;
        self.end_pos = end;
        self.other_pos = other;
        self.trail.insert(d.count, d.pending);
    }

    fn stop(&mut self) {
        self.drawing = None;
        self.end_pos = None;
        self.other_pos = None;
        self.trail.clear();
    }

    /// The drawing `d` in `scene`, and where its two ends are: its path by the place of either
    /// end node; a path of another index that has the other end node and a node count the drawing
    /// had; else the path at its index with its node count (moved as a whole), in a layer with as many shapes as
    /// before: after a deletion another path has that index.
    fn found_again(&self, scene: &Scene, d: Drawing) -> Option<(Drawing, Point, Point)> {
        let is = |known: Option<Point>, p: Point| known.is_some_and(|q| dist(p, q) <= SAME_PLACE);
        let found = |shape: usize, (count, end, other): (usize, Point, Point)| {
            let pending = if count == d.count || is(self.end_pos, end) { d.pending } else { self.trail.get(&count).copied().flatten() };
            (Drawing { shape, count, pending, ..d }, end, other)
        };
        let here = d.ends(scene, d.shape);
        if let Some(path) = here.filter(|&(_, end, other)| is(self.end_pos, end) || is(self.other_pos, other)) {
            return Some(found(d.shape, path));
        }
        let elsewhere = (0..scene.layer.shapes.len())
            .filter(|&shape| shape != d.shape)
            .filter_map(|shape| Some((shape, d.ends(scene, shape)?)))
            .find(|&(_, (count, _, other))| self.trail.contains_key(&count) && is(self.other_pos, other));
        match elsewhere {
            Some((shape, path)) => Some(found(shape, path)),
            None => here.filter(|&(count, _, _)| count == d.count && scene.layer.shapes.len() == self.shapes).map(|path| found(d.shape, path)),
        }
    }

    /// `Backspace` while drawing: the last node goes, and the drawing goes on from the one before.
    /// `None` when something else is selected.
    fn remove_last(&mut self, cx: &Context<'_>) -> Option<Output> {
        self.refresh(cx);
        let d = self.drawing?;
        let own = Selection::from_items([Item::Point(d.shape, d.end_index())]);
        if !(cx.selection.is_empty() || *cx.selection == own) {
            return None;
        }
        let path = cx.scene.path(d.shape)?;
        let mut left: Vec<(usize, &Node)> = path.nodes.iter().enumerate().filter(|(_, n)| n.on_curve()).collect();
        if d.at_start {
            left.reverse();
        }
        left.pop()?;
        let base = Selection::new().targets(cx.scene);
        let mut out = Output::handled();
        let Some(&(before, node)) = left.last() else {
            self.stop();
            out.push(Action::Run { invocation: Invocation::new("edit.delete", params(&base, json!({"shapes": [d.shape]}))) });
            out.push(Action::Select { selection: Selection::new() });
            return Some(out);
        };
        let (next, invocation) = if left.len() == 1 {
            // A path of one node is not what `edit.delete` leaves: the node starts a path anew.
            let start = json!({"x": node.x, "y": node.y, "smooth": node.smooth});
            let steps = vec![
                step("edit.delete", &base, json!({"shapes": [d.shape]})),
                step("path.addPath", &base, json!({"closed": false, "nodes": [start]})),
            ];
            let next = Drawing { shape: cx.scene.layer.shapes.len().saturating_sub(1), count: 1, ..d };
            (next, batch("Delete", steps))
        } else {
            let count = if d.at_start { path.nodes.len().saturating_sub(before) } else { before + 1 };
            let delete = params(&base, json!({"points": [[d.shape, d.end_index()]]}));
            (Drawing { count, ..d }, Invocation::new("edit.delete", delete))
        };
        let next = Drawing { pending: self.trail.get(&next.count).copied().flatten(), ..next };
        let other = if next.count == 1 { Some(node.point()) } else { self.other_pos };
        self.resume(next, Some(node.point()), other, cx.scene.layer.shapes.len());
        out.push(Action::Run { invocation });
        out.push(select_point(next.shape, next.end_index()));
        Some(out)
    }

    /// Where a click puts a node: on the node or segment it hit, else snapped (unless `Ctrl`),
    /// then with `Shift` on a 45° line from `from`.
    fn place(cx: &Context<'_>, ev: &PointerEvent, hit: Option<&HitResult>, from: Option<Point>) -> Point {
        let p = match hit {
            Some(h) if matches!(h.hit, Hit::Node { .. } | Hit::Segment { .. }) => h.at,
            _ if ev.mods.ctrl => ev.pos,
            _ => snap(cx.scene, &cx.view, ev.pos, &Moving::default(), cx.settings.snap_distance).point,
        };
        match from {
            Some(e) if ev.mods.shift => constrain(e, p, cx.scene.slant),
            _ => p,
        }
    }

    /// What a press at `pos` does; the sign beside the pointer says the same before it.
    fn aim(&self, cx: &Context<'_>, pos: Point) -> Aim {
        let scene = cx.scene;
        let hit = hit_test(scene, &cx.view, pos, cx.settings.hit_tolerance).filter(|h| !h.locked);
        let drawing = self.drawing.zip(self.end_pos);
        if let Some(HitResult { hit: Hit::Node { shape, node }, at, .. }) = &hit {
            let (shape, node) = (*shape, *node);
            match drawing {
                Some((d, end)) if shape == d.shape => {
                    if node == d.end_index() {
                        return Aim::Pull { d, at: end };
                    }
                    if node != d.other_index() {
                        return Aim::Delete { shape, node };
                    }
                    if let Some(other) = End::of(scene, shape, node) {
                        return Aim::Close { d, end, other };
                    }
                }
                Some((d, end)) if scene.is_open_end(shape, node) => {
                    if let Some(other) = End::of(scene, shape, node) {
                        return Aim::Join { d, end, other };
                    }
                }
                Some(_) => {}
                None if scene.is_open_end(shape, node) => {
                    let count = scene.path(shape).map_or(0, |p| p.nodes.len());
                    return Aim::Pull { d: Drawing { shape, at_start: node == 0 && count > 1, count, pending: None }, at: *at };
                }
                None => return Self::opened(scene, shape, node).unwrap_or(Aim::Delete { shape, node }),
            }
            return Aim::Place(hit);
        }
        // A segment also counts where a handle or an anchor lies over it. A path being drawn goes on over other paths.
        let segment = segment_test(scene, &cx.view, pos, cx.settings.hit_tolerance).filter(|h| !h.locked);
        if let Some(HitResult { hit: Hit::Segment { shape, node, .. }, at, .. }) = segment
            && drawing.is_none_or(|(d, _)| d.shape == shape)
        {
            return Aim::Add { shape, node, at };
        }
        Aim::Place(hit)
    }

    /// Opening the path `shape` at `node`; `None` for a path that has no segment to open.
    fn opened(scene: &Scene, shape: usize, node: usize) -> Option<Aim> {
        let path = scene.path(shape)?;
        let steps = open_steps(path, &Selection::new().targets(scene), (shape, node), scene.layer.shapes.len())?;
        // A closed path gets its first node a second time, as its last; an open one ends at the node.
        let end = if path.closed { path.nodes.len() } else { node };
        Some(Aim::Open { shape, node, end, steps })
    }

    fn is_near(&self, cx: &Context<'_>, a: Point, b: Point) -> bool {
        dist(cx.view.to_screen(a), cx.view.to_screen(b)) < cx.settings.drag_threshold
    }

    fn down(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        let mut out = self.end_gesture();
        out.handled = true;
        self.space = false;
        self.sign = None;
        let scene = cx.scene;
        self.refresh(cx);
        let quadratic = self.draws_quadratic(cx);
        let base = Selection::new().targets(scene);
        let shapes = scene.layer.shapes.len();
        if let Some(near) = self.done_at.take()
            && self.is_near(cx, near, ev.pos)
        {
            // The second press of a double click does not take back what the first one did.
            self.done_at = Some(near);
            return out;
        }
        let new = |kind: Kind, node: Point, inn: Option<Point>| Placing {
            kind,
            h: Handles::new(node, ev.pos, ev.mods, inn),
            base: base.clone(),
            shapes,
            quadratic,
            stroke: stroked::pen(&cx.settings),
            sent: None,
        };
        let aim = self.aim(cx, ev.pos);
        let node = match &aim {
            Aim::Delete { shape, node } | Aim::Open { shape, node, .. } => Some((*shape, *node)),
            Aim::Place(Some(HitResult { hit: Hit::Node { shape, node }, .. })) => Some((*shape, *node)),
            _ => None,
        };
        if ev.mods.alt
            && let Some(pull) = node.and_then(|node| Pull::of(cx, node, ev.pos, false))
        {
            let plain = Modifiers { alt: false, ..ev.mods };
            self.gesture = Gesture::Node(Box::new(pull), PointerEvent { mods: plain, ..*ev });
            return out;
        }
        let placing = match aim {
            Aim::Pull { d, at } => {
                self.gesture = Gesture::Pull { h: Box::new(Handles::new(at, ev.pos, ev.mods, None)), d };
                return out;
            }
            Aim::Add { shape, node, .. } => {
                let extreme = if ev.mods.shift { insert_at_extreme(scene, &base, shape, node, ev.pos, ev.mods.alt) } else { None };
                let at = json!({"segment": [shape, node], "near": [ev.pos.x, ev.pos.y]});
                self.gesture = Gesture::Click(extreme.unwrap_or_else(|| Invocation::new(insert_command(ev.mods.alt), params(&base, at))), None);
                return out;
            }
            Aim::Delete { shape, node } => {
                self.gesture = Gesture::Click(Invocation::new("edit.delete", params(&base, json!({"points": [[shape, node]]}))), None);
                return out;
            }
            Aim::Open { shape, end, steps, .. } => {
                self.gesture = Gesture::Click(batch(OPEN_PATH, steps), Some((shape, end)));
                return out;
            }
            Aim::Close { d, end, other } => new(Kind::Close { d, end, other }, other.at, other.mirrored()),
            Aim::Join { d, end, other } => new(Kind::Join { d, end, other }, other.at, other.mirrored()),
            Aim::Place(hit) => {
                let at = Self::place(cx, ev, hit.as_ref(), self.end_pos.filter(|_| self.drawing.is_some()));
                match (self.drawing, self.end_pos) {
                    (Some(d), Some(end)) => new(Kind::Append { d, end }, at, None),
                    _ => new(Kind::Start { shape: shapes }, at, None),
                }
            }
        };
        let label = match placing.kind {
            Kind::Close { .. } => "Close Path",
            Kind::Join { .. } => "Connect Nodes",
            _ => "Draw",
        };
        let mut placing = Box::new(placing);
        out.push(Action::Begin { label: label.into() });
        if let Some(a) = placing.preview() {
            out.push(a);
        }
        self.gesture = Gesture::Placing(placing);
        out
    }

    fn drag(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        let mut out = Output::handled();
        let (threshold, space) = (cx.settings.drag_threshold, self.space);
        match &mut self.gesture {
            Gesture::Placing(p) => {
                p.h.update(&cx.view, cx.scene.slant, threshold, ev.pos, ev.mods, space);
                if let Some(a) = p.preview() {
                    out.push(a);
                }
            }
            Gesture::Pull { h, .. } => h.update(&cx.view, cx.scene.slant, threshold, ev.pos, ev.mods, false),
            Gesture::Node(pull, _) => out.extend(pull.update(cx, ev.pos, ev.mods)),
            Gesture::Click(..) => {}
            Gesture::Idle => out.handled = false,
        }
        out
    }

    fn up(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        let mut out = Output::handled();
        let (threshold, space) = (cx.settings.drag_threshold, self.space);
        self.space = false;
        match std::mem::take(&mut self.gesture) {
            Gesture::Idle => out.handled = false,
            Gesture::Node(mut pull, press) => {
                out.extend(pull.update(cx, ev.pos, ev.mods));
                match pull.finish() {
                    Some(done) => out.push(done),
                    None => {
                        out.extend(self.down(cx, &press));
                        out.extend(self.up(cx, &PointerEvent { kind: ev.kind, ..press }));
                    }
                }
            }
            Gesture::Click(invocation, select) => {
                self.done_at = Some(ev.pos);
                out.push(Action::Run { invocation });
                out.extend(select.map_or_else(Output::default, |(shape, node)| Output::with(select_point(shape, node))));
            }
            Gesture::Pull { mut h, mut d } => {
                h.update(&cx.view, cx.scene.slant, threshold, ev.pos, ev.mods, false);
                // A click without a drag takes the handle back: a straight line follows the curve.
                d.pending = h.out.filter(|_| h.dragging);
                if self.drawing.is_none_or(|old| old.shape != d.shape) {
                    self.stop();
                }
                self.resume(d, Some(h.node), self.other_pos, cx.scene.layer.shapes.len());
                self.refresh(cx);
                out.push(select_point(d.shape, d.end_index()));
            }
            Gesture::Placing(mut p) => {
                p.h.update(&cx.view, cx.scene.slant, threshold, ev.pos, ev.mods, space);
                if let Some(a) = p.preview() {
                    out.push(a);
                }
                out.push(Action::Commit);
                let (drawing, select) = p.finish();
                match (drawing, &p.kind) {
                    (Some(d), Kind::Start { .. }) => {
                        self.stop();
                        self.resume(d, Some(p.h.node), Some(p.h.node), p.shapes.saturating_add(1));
                    }
                    (Some(d), _) => {
                        // What was undone beyond this node cannot be redone.
                        self.trail.retain(|&count, _| count < d.count);
                        self.resume(d, Some(p.h.node), self.other_pos, p.shapes);
                    }
                    (None, _) => {
                        // A second click on the closing node leaves the path closed.
                        self.done_at = Some(ev.pos);
                        self.stop();
                    }
                }
                out.push(match select {
                    Some((s, n)) => select_point(s, n),
                    None => Action::Select { selection: Selection::new() },
                });
            }
        }
        out
    }

    /// Ends the press in progress; an interaction it began is cancelled.
    fn end_gesture(&mut self) -> Output {
        let mut out = Output::default();
        match std::mem::take(&mut self.gesture) {
            Gesture::Placing(_) => out.push(Action::Cancel),
            Gesture::Node(pull, _) => out.actions.extend(pull.cancel()),
            _ => {}
        }
        out
    }

    fn sign_at(&self, cx: &Context<'_>, pos: Point) -> Option<(Sign, Option<Point>)> {
        if self.done_at.is_some() || cx.scene.locked {
            return None;
        }
        match self.aim(cx, pos) {
            Aim::Add { at, .. } => Some((Sign::Plus, Some(at))),
            Aim::Delete { .. } => Some((Sign::Minus, None)),
            Aim::Open { .. } => Some((Sign::Gap, None)),
            Aim::Close { .. } => Some((Sign::Circle, None)),
            Aim::Join { .. } => Some((Sign::Slash, None)),
            Aim::Pull { .. } if self.drawing.is_none() => Some((Sign::Slash, None)),
            Aim::Pull { .. } | Aim::Place(_) => None,
        }
    }

    /// The sign of the pointer.
    fn signs(&self) -> Vec<Overlay> {
        let (Some((sign, node)), Some(at)) = (self.sign, self.hover.filter(|p| finite(*p))) else { return Vec::new() };
        let node = node.map(|at| Overlay::Marker { kind: OverlayKind::NewNode, at });
        node.into_iter().chain([Overlay::Sign { at, sign }]).collect()
    }

    /// The segment the next click would add, from the end of the path being drawn to the
    /// pointer, and the handle waiting at the end.
    fn rubber_band(&self) -> Vec<Overlay> {
        let (Some(d), Some(end)) = (self.drawing, self.end_pos) else { return Vec::new() };
        let mut v = Vec::new();
        if let Some(p) = d.pending {
            v.push(Overlay::Line { kind: OverlayKind::DrawHandle, from: end, to: p });
            v.push(Overlay::Marker { kind: OverlayKind::DrawHandle, at: p });
        }
        // A click that adds or deletes a node does not draw on.
        let draws = !matches!(self.sign, Some((Sign::Plus | Sign::Minus, _)));
        let Some(to) = self.hover.filter(|p| draws && finite(*p)) else { return v };
        let mut from = end;
        for p in samples(end, &off_curves(end, d.pending, None, to, self.quadratic), to, self.quadratic) {
            v.push(Overlay::Line { kind: OverlayKind::DrawNext, from, to: p });
            from = p;
        }
        v
    }
}

/// Adds a node to a segment, with `all` in all masters.
fn insert_command(all: bool) -> &'static str {
    if all { "path.insertNodeInAllMasters" } else { "path.insertNode" }
}

/// `path.insertNode` (with `all`, in all masters) at the extremum or inflection of the segment
/// `[shape, node]` nearest to `pos`; `None` when the segment has neither inside it.
fn insert_at_extreme(scene: &Scene, base: &Map<String, Value>, shape: usize, node: usize, pos: Point, all: bool) -> Option<Invocation> {
    let seg = scene.path(shape)?.segment_ending_at(node)?;
    let (_, t) = seg
        .extremes()
        .into_iter()
        .chain(seg.inflections())
        .filter(|t| *t > END_T && *t < 1.0 - END_T)
        .filter_map(|t| Some((seg.eval(t)?.distance(pos), t)))
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(Invocation::new(insert_command(all), params(base, json!({"segment": [shape, node], "t": t}))))
}

/// What opening a path at one of its nodes is called as an undo step.
pub const OPEN_PATH: &str = "Open Path";

/// The steps of a `command.batch` that open `path` at a node: a closed path becomes an open one that starts and ends
/// there; an open path is split there into two. `path.deleteAndBreak` removes the segment that ends at the node, and the
/// same segment is added back as a path of its own and joined on, so the outline does not change. `path` is the shape `shape` of a layer with `shapes` shapes, at its on-curve
/// node `node`, which is no open end. `base` is the address of the layer. `None` for a closed path of one node.
///
/// The super-smooth nodes at the ends of the segment are made ordinary first: the one that is opened where the outline passes
/// it, for good; the other one gets its mark back at the end.
pub fn open_steps(path: &Path, base: &Map<String, Value>, (shape, node): (usize, usize), shapes: usize) -> Option<Vec<Value>> {
    if path.closed && path.nodes.iter().filter(|n| n.on_curve()).count() < 2 {
        return None;
    }
    let seg = segments(shape, path).into_iter().find(|s| s.end == node)?;
    let start = path.nodes.get(seg.start)?;
    let end = path.nodes.get(node)?;
    let marked = |i: usize| path.nodes.get(i).is_some_and(Node::is_super_smooth);
    let place = path.effective_place(node).ok().filter(|_| marked(node)).unwrap_or(end.point());
    let mut steps = Vec::new();
    let ends: Vec<Value> = [seg.start, node].into_iter().filter(|&i| marked(i)).map(|i| json!([shape, i])).collect();
    if !ends.is_empty() {
        steps.push(step("path.toggleSuperSmooth", base, json!({"points": ends, "on": false})));
    }
    let by = place - end.point();
    if by != Vec2::ZERO {
        steps.push(step("selection.move", base, json!({"points": [[shape, node]], "dx": by.x, "dy": by.y, "mode": "pointsOnly"})));
    }
    let mut nodes = vec![json!({"x": start.x, "y": start.y})];
    for &i in &seg.handles {
        nodes.push(off(path.nodes.get(i)?.point()));
    }
    nodes.push(json!({"x": place.x, "y": place.y, "type": kind_name(end.kind), "smooth": end.smooth}));
    // The segment goes back with its own node kinds: "cubic" keeps the nodes as given.
    let add = step("path.addPath", base, json!({"closed": false, "nodes": nodes, "curve": "cubic"}));
    steps.push(step("path.deleteAndBreak", base, json!({"segments": [[shape, node]]})));
    let mark_again = |at: usize| {
        (marked(seg.start) && path.joint(seg.start).is_some())
            .then(|| step("path.toggleSuperSmooth", base, json!({"points": [[shape, at]], "on": true})))
    };
    if path.closed {
        // What is left runs from the node round to the segment's start, which is its last node.
        let last = path.nodes.len().checked_sub(seg.handles.len() + 1)?;
        steps.push(add);
        steps.push(step("path.connectNodes", base, json!({"points": [[shape, last], [shapes, 0]]})));
        steps.extend(mark_again(last));
    } else if seg.start > 0 {
        // Two pieces are left, at `shape` and `shape + 1`; the segment goes back on the first.
        steps.push(add);
        steps.push(step("path.connectNodes", base, json!({"points": [[shape, seg.start], [shapes + 1, 0]]})));
        steps.extend(mark_again(seg.start));
    } else {
        // The segment was the first one: it stays a path of its own.
        steps.push(add);
    }
    Some(steps)
}

impl Tool for DrawTool {
    fn id(&self) -> &'static str {
        "draw"
    }

    /// An undo moves the end the preview starts at while the pointer rests.
    fn follow(&mut self, scene: &Scene<'_>) {
        if matches!(self.gesture, Gesture::Idle) && self.drawing.is_some() {
            self.find_path(scene);
        }
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        match ev.kind {
            PointerKind::Move => {
                self.hover = Some(ev.pos);
                if matches!(self.gesture, Gesture::Idle) {
                    self.refresh(cx);
                    self.done_at = self.done_at.filter(|at| self.is_near(cx, *at, ev.pos));
                    self.sign = self.sign_at(cx, ev.pos);
                }
                Output::default()
            }
            PointerKind::Down => self.down(cx, ev),
            PointerKind::Drag => self.drag(cx, ev),
            PointerKind::Up => self.up(cx, ev),
            PointerKind::DoubleClick => Output::handled(),
        }
    }

    fn key(&mut self, cx: &Context<'_>, ev: &KeyEvent) -> Output {
        match ev.key {
            Key::Space => {
                let mut out = Output::handled();
                if self.space == ev.pressed {
                    return out;
                }
                self.space = ev.pressed;
                if let Gesture::Placing(p) = &mut self.gesture {
                    let (last, mods) = (p.h.last, p.h.mods);
                    p.h.update(&cx.view, cx.scene.slant, cx.settings.drag_threshold, last, mods, ev.pressed);
                    if let Some(a) = p.preview() {
                        out.push(a);
                    }
                }
                out
            }
            Key::Escape if ev.pressed => {
                if self.busy() {
                    let mut out = self.end_gesture();
                    out.handled = true;
                    return out;
                }
                let drawing = self.drawing.is_some();
                self.stop();
                if drawing { Output::handled() } else { Output::default() }
            }
            Key::Backspace if ev.pressed && !self.busy() && ev.mods == Modifiers::NONE => self.remove_last(cx).unwrap_or_default(),
            _ => Output::default(),
        }
    }

    fn modifiers(&mut self, cx: &Context<'_>, mods: Modifiers) -> Output {
        let mut out = Output::default();
        let (threshold, space) = (cx.settings.drag_threshold, self.space);
        match &mut self.gesture {
            Gesture::Placing(p) => {
                let last = p.h.last;
                p.h.update(&cx.view, cx.scene.slant, threshold, last, mods, space);
                if let Some(a) = p.preview() {
                    out.push(a);
                }
            }
            Gesture::Pull { h, .. } => {
                let last = h.last;
                h.update(&cx.view, cx.scene.slant, threshold, last, mods, false);
            }
            Gesture::Node(pull, _) => {
                let last = pull.last_pos;
                out.extend(pull.update(cx, last, mods));
            }
            Gesture::Click(..) | Gesture::Idle => {}
        }
        out
    }

    fn cancel(&mut self) -> Output {
        let out = self.end_gesture();
        self.stop();
        (self.hover, self.sign, self.done_at) = (None, None, None);
        self.space = false;
        out
    }

    fn busy(&self) -> bool {
        !matches!(self.gesture, Gesture::Idle)
    }

    fn open(&self) -> bool {
        self.drawing.is_some()
    }

    fn overlays(&self) -> Vec<Overlay> {
        match &self.gesture {
            Gesture::Placing(p) => p.h.overlays(true),
            Gesture::Pull { h, .. } => h.overlays(false),
            Gesture::Node(pull, _) => pull.overlays(),
            Gesture::Click(..) => Vec::new(),
            Gesture::Idle => {
                let mut v = self.rubber_band();
                v.extend(self.signs());
                v
            }
        }
    }
}
