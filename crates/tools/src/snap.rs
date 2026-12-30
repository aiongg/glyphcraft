//! Where a dragged point lands.
//!
//! Priority (`docs/spec/03a` question 28): nodes, then handles, then the background's points,
//! then guides ([`crate::snap_guides`]), then metric lines.
//! A point that finds none of them can still line up on one axis with another node, of a path or
//! a component; [`crate::magnetic`] does the same for the rest of what a drag moves. Points that
//! move with the drag are never targets. The snap distance is in
//! screen points; the shell passes its token value. `Ctrl` suspends snapping: the tools then do
//! not call [`snap`]. A drag that `Shift` holds to an axis snaps along it only ([`snap_along`]).

use std::collections::BTreeSet;

use glyphcraft_geom::Point;
use glyphcraft_model::NodeKind;
use serde::Serialize;

use crate::geometry::{dist, finite};
use crate::scene::Scene;
use crate::selection::Selection;
use crate::view::View;

/// A node address: shape index, node index.
type NodeRef = (usize, usize);

/// What a point snapped to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SnapKind {
    Node,
    Handle,
    Guide,
    Metric,
    /// Lined up with another node on one axis.
    Align,
}

/// The result of snapping one point.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Snap {
    /// Where the point lands (the input when nothing is near).
    pub point: Point,
    pub kind: Option<SnapKind>,
    /// The path node it snapped onto, when it snapped to one.
    pub node: Option<(usize, usize)>,
    /// Where to draw a target marker.
    pub marker: Option<Point>,
    /// Alignment and metric lines to draw.
    pub lines: Vec<(Point, Point)>,
    /// Whether x and y are taken: the magnetic guides move neither a taken axis.
    #[serde(skip)]
    pub held: [bool; 2],
    /// x lies on a slanted line: it goes this far sideways for one up.
    #[serde(skip)]
    pub lean: f64,
}

impl Snap {
    pub(crate) fn none(p: Point) -> Self {
        Self { point: p, kind: None, node: None, marker: None, lines: Vec::new(), held: [false; 2], lean: 0.0 }
    }
}

/// The points and shapes that move with a drag and so cannot be snap targets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moving {
    pub points: BTreeSet<(usize, usize)>,
    pub shapes: BTreeSet<usize>,
}

impl Moving {
    /// What dragging `selection` moves: its points, the handles of its on-curve nodes, and every
    /// point of its paths.
    pub fn from_selection(scene: &Scene, selection: &Selection) -> Self {
        let mut points = selection.points.clone();
        for &(s, n) in &selection.points {
            let Some(path) = scene.path(s) else { continue };
            if !path.nodes.get(n).is_some_and(|node| node.on_curve()) {
                continue;
            }
            let count = path.nodes.len();
            let wrap = if path.closed { count.checked_sub(1) } else { None };
            let prev = n.checked_sub(1).or(wrap);
            let next = if n + 1 < count {
                Some(n + 1)
            } else if path.closed {
                Some(0)
            } else {
                None
            };
            for i in [prev, next].into_iter().flatten() {
                if path.nodes.get(i).is_some_and(|node| node.kind == NodeKind::OffCurve) {
                    points.insert((s, i));
                }
            }
        }
        for &s in selection.shapes.union(&scene.hidden_shapes) {
            if let Some(path) = scene.path(s) {
                points.extend((0..path.nodes.len()).map(|n| (s, n)));
            }
        }
        Self { points, shapes: selection.shapes.union(&scene.hidden_shapes).copied().collect() }
    }
}

/// Where a handle dragged to `p` lands: level or upright with one of `nodes`, its own, along the italic angle from it, or on
/// it. Nothing else holds a handle: a metric line or a guide would turn the curve away from its extreme.
pub fn snap_to_nodes(view: &View, nodes: &[Point], p: Point, slant: f64, distance: f64) -> Snap {
    let tol = view.units(distance);
    if !finite(p) || tol <= 0.0 {
        return Snap::none(p);
    }
    if let Some(&at) = nodes.iter().find(|node| dist(**node, p) <= tol) {
        return Snap { point: at, kind: Some(SnapKind::Align), marker: Some(at), held: [true; 2], ..Snap::none(p) };
    }
    let leaning = move |node: Point| (slant != 0.0 && slant.is_finite()).then(|| (node, Point::new(node.x + slant * (p.y - node.y), p.y)));
    let ways = nodes.iter().flat_map(|&node| [Some((node, Point::new(p.x, node.y))), Some((node, Point::new(node.x, p.y))), leaning(node)]).flatten();
    let near = ways.map(|(node, to)| (dist(p, to), node, to)).filter(|(d, ..)| *d <= tol).min_by(|a, b| a.0.total_cmp(&b.0));
    near.map_or_else(
        || Snap::none(p),
        |(_, node, to)| Snap { point: to, kind: Some(SnapKind::Align), lines: vec![(node, to)], held: [true; 2], ..Snap::none(p) },
    )
}

/// Snaps `p` (font units) to what is within `distance` screen points of it.
pub fn snap(scene: &Scene, view: &View, p: Point, moving: &Moving, distance: f64) -> Snap {
    if !finite(p) {
        return Snap::none(p);
    }
    let tol = view.units(distance);
    if tol <= 0.0 {
        return Snap::none(p);
    }

    // Nodes, then handles: the nearest one within the distance.
    for want_on_curve in [true, false] {
        let mut best: Option<(f64, Point, Option<NodeRef>)> = None;
        let mut consider = |q: Point, node: Option<NodeRef>| {
            let d = dist(p, q);
            if d <= tol && best.is_none_or(|b| d < b.0) {
                best = Some((d, q, node));
            }
        };
        for (shape, path) in scene.layer.shapes.iter().enumerate().filter_map(|(i, s)| match s {
            glyphcraft_model::Shape::Path(path) => Some((i, path)),
            _ => None,
        }) {
            for (n, node) in path.nodes.iter().enumerate() {
                if node.on_curve() == want_on_curve && !moving.points.contains(&(shape, n)) {
                    consider(node.point(), Some((shape, n)));
                }
            }
        }
        for c in scene.components().iter().filter(|c| !moving.shapes.contains(&c.shape)) {
            let list = if want_on_curve { &c.nodes } else { &c.handles };
            for q in list {
                consider(*q, None);
            }
        }
        if let Some((_, q, node)) = best {
            let kind = if want_on_curve { SnapKind::Node } else { SnapKind::Handle };
            return Snap { point: q, kind: Some(kind), node, marker: Some(q), held: [true; 2], ..Snap::none(p) };
        }
    }

    // The background's points, then guides and their crossings, each only while it is showing.
    let background = scene.background_shown.then(|| crate::snap_guides::background(scene, p, tol)).flatten();
    if let Some(s) = background.or_else(|| scene.guides_shown.then(|| crate::snap_guides::guides(scene, view, p, distance)).flatten()) {
        return s;
    }

    // Metric lines and other nodes on y; then, at that height, the sides of the box and other nodes on x, upright or along
    // the italic angle.
    let width = if scene.layer.width.is_finite() { scene.layer.width } else { 0.0 };
    let slant = if scene.slant.is_finite() { scene.slant } else { 0.0 };
    let mut out = Snap::none(p);
    let mut align_y: Option<(f64, Point)> = None;
    let level = nearest_value(p.y, scene.metric_lines.iter().copied(), tol);
    if let Some(y) = level {
        out.point.y = y;
        out.kind = Some(SnapKind::Metric);
        out.lines.push((Point::new(p.x.min(0.0), y), Point::new(p.x.max(width), y)));
    } else {
        for q in still_nodes(scene, moving) {
            let dy = (q.y - p.y).abs();
            if dy <= tol && align_y.is_none_or(|b| dy < b.0) {
                align_y = Some((dy, q));
            }
        }
        if let Some((_, q)) = align_y {
            out.point.y = q.y;
        }
    }
    let y = out.point.y;
    let side = nearest_value(p.x, scene.sides_at(y), tol);
    // Another node, straight above or below, or along the italic angle: how far, the node, and the lean of that line.
    let mut align_x: Option<(f64, Point, f64)> = None;
    for q in still_nodes(scene, moving) {
        for lean in [Some(0.0), (slant != 0.0).then_some(slant)].into_iter().flatten() {
            let d = (q.x + lean * (y - q.y) - p.x).abs();
            if d <= tol && align_x.is_none_or(|b| d < b.0) {
                align_x = Some((d, q, lean));
            }
        }
    }
    // A side of the box comes before a node; in an italic the nearer of the two does.
    if let (Some(x), Some((d, ..))) = (side, align_x) {
        if slant == 0.0 || (x - p.x).abs() <= d {
            align_x = None;
        }
    }
    if let (Some(x), None) = (side, align_x) {
        out.point.x = x;
        out.kind = Some(SnapKind::Metric);
        out.lean = if scene.upright_sides && (x == 0.0 || x == width) { 0.0 } else { slant };
    }
    if let Some((_, q, lean)) = align_x {
        out.point.x = q.x + lean * (y - q.y);
        out.lean = lean;
        out.kind = out.kind.or(Some(SnapKind::Align));
        out.lines.push((q, out.point));
    }
    if let Some((_, q)) = align_y {
        out.kind = out.kind.or(Some(SnapKind::Align));
        out.lines.push((q, Point::new(out.point.x, q.y)));
    }
    out.held = [side.is_some() || align_x.is_some(), level.is_some() || align_y.is_some()];
    out
}

/// The on-curve points that stay during a drag, of paths and of components.
fn still_nodes<'s>(scene: &'s Scene, moving: &'s Moving) -> impl Iterator<Item = Point> + 's {
    let paths = scene.layer.shapes.iter().enumerate().filter_map(|(i, s)| match s {
        glyphcraft_model::Shape::Path(path) => Some((i, path)),
        _ => None,
    });
    let nodes = paths.flat_map(move |(shape, path)| {
        path.nodes.iter().enumerate().filter(move |(n, node)| node.on_curve() && !moving.points.contains(&(shape, *n))).map(|(_, node)| node.point())
    });
    let components = scene.components().iter().filter(|c| !moving.shapes.contains(&c.shape)).flat_map(|c| c.nodes.iter().copied());
    nodes.chain(components).filter(|&q| finite(q))
}

/// The axis a drag held with `Shift` moves along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldAxis {
    Horizontal,
    Vertical,
}

impl HoldAxis {
    /// The axis nearer to the way from `from` to `to`; horizontal when both are as near.
    pub fn of(from: Point, to: Point) -> Self {
        if (to.x - from.x).abs() >= (to.y - from.y).abs() { HoldAxis::Horizontal } else { HoldAxis::Vertical }
    }

    /// `p` moved onto the line through `from` along the axis.
    pub fn hold(self, from: Point, p: Point) -> Point {
        match self {
            HoldAxis::Horizontal => Point::new(p.x, from.y),
            HoldAxis::Vertical => Point::new(from.x, p.y),
        }
    }

    /// The coordinates of `p` along the axis and across it.
    fn split(self, p: Point) -> (f64, f64) {
        match self {
            HoldAxis::Horizontal => (p.x, p.y),
            HoldAxis::Vertical => (p.y, p.x),
        }
    }
}

/// How far from the line of a held drag, in font units, a point still counts as on it.
const ON_LINE: f64 = 1e-6;

/// Snaps `p` as [`snap`] does, but only along `axis`: the coordinate across it stays. Nodes, then
/// handles, count as targets when they lie on the line the drag keeps to; then guides where they
/// cross it, the sidebearings (or the metric lines) and lining up with a node.
pub fn snap_along(scene: &Scene, view: &View, p: Point, axis: HoldAxis, moving: &Moving, distance: f64) -> Snap {
    let tol = view.units(distance);
    if !finite(p) || !tol.is_finite() || tol <= 0.0 {
        return Snap::none(p);
    }
    let (along, across) = axis.split(p);
    let at = |v: f64| match axis {
        HoldAxis::Horizontal => Point::new(v, p.y),
        HoldAxis::Vertical => Point::new(p.x, v),
    };
    let paths = || {
        scene.layer.shapes.iter().enumerate().filter_map(|(i, s)| match s {
            glyphcraft_model::Shape::Path(path) => Some((i, path)),
            _ => None,
        })
    };
    for want_on_curve in [true, false] {
        let mut best: Option<(f64, f64, Option<NodeRef>)> = None;
        let mut consider = |q: Point, node: Option<NodeRef>| {
            let (u, v) = axis.split(q);
            let d = (u - along).abs();
            if (v - across).abs() <= ON_LINE && d <= tol && best.is_none_or(|b| d < b.0) {
                best = Some((d, u, node));
            }
        };
        for (shape, path) in paths() {
            for (n, node) in path.nodes.iter().enumerate() {
                if node.on_curve() == want_on_curve && !moving.points.contains(&(shape, n)) {
                    consider(node.point(), Some((shape, n)));
                }
            }
        }
        for c in scene.components().iter().filter(|c| !moving.shapes.contains(&c.shape)) {
            let list = if want_on_curve { &c.nodes } else { &c.handles };
            for q in list {
                consider(*q, None);
            }
        }
        if scene.background_shown {
            for q in scene.background_points(want_on_curve) {
                consider(q, None);
            }
        }
        if let Some((_, u, node)) = best {
            let kind = if want_on_curve { SnapKind::Node } else { SnapKind::Handle };
            return Snap { point: at(u), kind: Some(kind), node, marker: Some(at(u)), held: [true; 2], ..Snap::none(p) };
        }
    }
    if scene.guides_shown {
        // Each guide line catches the point within its own distance (its guide's magnetism).
        let mut best: Option<(f64, f64)> = None;
        for (q, line_tol) in crate::snap_guides::crossings(scene, view, p, axis, distance) {
            let u = axis.split(q).0;
            let d = (u - along).abs();
            if u.is_finite() && d <= line_tol && best.is_none_or(|b| d < b.0) {
                best = Some((d, u));
            }
        }
        if let Some((_, u)) = best {
            return Snap { point: at(u), kind: Some(SnapKind::Guide), marker: Some(at(u)), held: [true; 2], ..Snap::none(p) };
        }
    }
    let width = if scene.layer.width.is_finite() { scene.layer.width } else { 0.0 };
    let metric = match axis {
        HoldAxis::Horizontal => nearest_value(along, scene.sides_at(p.y), tol),
        HoldAxis::Vertical => nearest_value(along, scene.metric_lines.iter().copied(), tol),
    };
    if let Some(u) = metric {
        let lines = match axis {
            HoldAxis::Horizontal => Vec::new(),
            HoldAxis::Vertical => vec![(Point::new(p.x.min(0.0), u), Point::new(p.x.max(width), u))],
        };
        return Snap { point: at(u), kind: Some(SnapKind::Metric), lines, held: [true; 2], ..Snap::none(p) };
    }
    // Sideways, also along the italic angle from a node.
    let slant = if axis == HoldAxis::Horizontal && scene.slant.is_finite() { scene.slant } else { 0.0 };
    let mut aligned: Option<(f64, f64, Point)> = None;
    for q in still_nodes(scene, moving) {
        for u in [Some(axis.split(q).0), (slant != 0.0).then(|| q.x + slant * (p.y - q.y))].into_iter().flatten() {
            let d = (u - along).abs();
            if d <= tol && aligned.is_none_or(|b| d < b.0) {
                aligned = Some((d, u, q));
            }
        }
    }
    match aligned {
        Some((_, u, q)) => {
            let to = at(u);
            Snap { point: to, kind: Some(SnapKind::Align), lines: vec![(q, to)], held: [true; 2], ..Snap::none(p) }
        }
        None => Snap::none(p),
    }
}

/// Snaps the height of `p`, which a drag holds on the slant through `from`: to a metric line, then to the height of a node
/// that stays. The point stays on the slant.
pub fn snap_on_slant(scene: &Scene, view: &View, from: Point, p: Point, slant: f64, moving: &Moving, distance: f64) -> Snap {
    let at = |y: f64| Point::new(from.x + slant * (y - from.y), y);
    let to = at(p.y);
    let tol = view.units(distance);
    if !finite(to) || !tol.is_finite() || tol <= 0.0 {
        return Snap::none(to);
    }
    let width = if scene.layer.width.is_finite() { scene.layer.width } else { 0.0 };
    if let Some(y) = nearest_value(p.y, scene.metric_lines.iter().copied(), tol) {
        let point = at(y);
        let lines = vec![(Point::new(point.x.min(0.0), y), Point::new(point.x.max(width), y))];
        return Snap { point, kind: Some(SnapKind::Metric), lines, held: [true; 2], ..Snap::none(to) };
    }
    let near = still_nodes(scene, moving).map(|q| ((q.y - p.y).abs(), q)).filter(|(d, _)| *d <= tol);
    match near.reduce(|a, b| if b.0 < a.0 { b } else { a }) {
        Some((_, q)) => {
            let point = at(q.y);
            Snap { point, kind: Some(SnapKind::Align), lines: vec![(q, point)], held: [true; 2], ..Snap::none(to) }
        }
        None => Snap::none(to),
    }
}

/// How far, as a multiple of the snap distance, a component's node shows as a snap marker during a drag.
pub const COMPONENT_MARKER_REACH: f64 = 4.0;
/// Most component node markers one drag shows.
pub const MAX_COMPONENT_MARKERS: usize = 64;

/// The on-curve points of the components that do not move with the drag within
/// [`COMPONENT_MARKER_REACH`] snap distances of `p`, nearest first: the markers a drag shows near a
/// component (`snapping.toNodesAndHandles`), at most [`MAX_COMPONENT_MARKERS`].
pub fn component_markers(scene: &Scene, view: &View, p: Point, moving: &Moving, distance: f64) -> Vec<Point> {
    let reach = view.units(distance) * COMPONENT_MARKER_REACH;
    if !finite(p) || !reach.is_finite() || reach <= 0.0 {
        return Vec::new();
    }
    let mut near: Vec<(f64, Point)> = scene
        .components()
        .iter()
        .filter(|c| !moving.shapes.contains(&c.shape))
        .flat_map(|c| c.nodes.iter().copied())
        .filter(|&q| finite(q))
        .map(|q| (dist(p, q), q))
        .filter(|(d, _)| *d <= reach)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.into_iter().take(MAX_COMPONENT_MARKERS).map(|(_, q)| q).collect()
}

fn nearest_value(v: f64, candidates: impl IntoIterator<Item = f64>, tol: f64) -> Option<f64> {
    let mut best: Option<(f64, f64)> = None;
    for c in candidates.into_iter().filter(|c| c.is_finite()) {
        let d = (c - v).abs();
        if d <= tol && best.is_none_or(|b| d < b.0) {
            best = Some((d, c));
        }
    }
    best.map(|b| b.1)
}
