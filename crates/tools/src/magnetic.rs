//! Magnetic guides for the whole selection (`guides.magnetic`).
//!
//! [`crate::snap::snap`] places the grabbed point. An axis it leaves free takes the nearest match
//! of everything else the drag moves: its on-curve nodes and, where a box is shown around it, the box's corners and centre,
//! against the on-curve nodes that stay, those of components, the metric lines and the
//! sidebearings. Every match at the final place gives a line.

use std::collections::BTreeMap;

use glyphcraft_geom::Point;
use glyphcraft_model::Shape;

use crate::geometry::finite;
use crate::scene::Scene;
use crate::selection::Selection;
use crate::snap::{HoldAxis, Moving, Snap, SnapKind};

/// Most dragged nodes compared with the targets.
pub const MAX_DRAGGED_NODES: usize = 2000;
/// Most magnetic lines one place shows.
pub const MAX_MAGNETIC_LINES: usize = 64;
/// How near, in font units, two coordinates count as the same.
const SAME: f64 = 1e-6;

/// The targets that share one coordinate of an axis: the coordinate and how far they reach across.
#[derive(Clone, Copy, Debug)]
struct Group {
    at: f64,
    lo: f64,
    hi: f64,
}

/// The targets of one axis, sorted by coordinate.
#[derive(Clone, Debug, Default)]
struct Sorted(Vec<Group>);

impl Sorted {
    /// From (coordinate, coordinate across) pairs.
    fn new(mut values: Vec<(f64, f64)>) -> Self {
        values.retain(|v| v.0.is_finite() && v.1.is_finite());
        values.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut groups: Vec<Group> = Vec::new();
        for (at, across) in values {
            match groups.last_mut() {
                Some(g) if at - g.at <= SAME => {
                    g.lo = g.lo.min(across);
                    g.hi = g.hi.max(across);
                }
                _ => groups.push(Group { at, lo: across, hi: across }),
            }
        }
        Self(groups)
    }

    /// The group nearest to `v`, with its index.
    fn nearest(&self, v: f64) -> Option<(usize, Group)> {
        let after = self.0.partition_point(|g| g.at < v);
        [after.checked_sub(1), Some(after)]
            .into_iter()
            .flatten()
            .filter_map(|i| self.0.get(i).map(|g| (i, *g)))
            .min_by(|a, b| (a.1.at - v).abs().total_cmp(&(b.1.at - v).abs()))
    }
}

/// A dragged point, where it was when the drag began.
#[derive(Clone, Copy, Debug)]
struct Probe {
    at: Point,
    /// It moves sideways: a component aligned horizontally does not.
    x: bool,
}

/// What one drag compares, taken from the scene as the drag begins.
#[derive(Clone, Debug, Default)]
pub struct Magnetic {
    /// Targets by x (vertical lines) and by y (horizontal lines).
    axes: [Sorted; 2],
    probes: Vec<Probe>,
    grab: Point,
    /// The grab is a node, handle or anchor that moves, not just where the pointer went down.
    grab_is_point: bool,
}

impl Magnetic {
    /// For a drag of `selection` by `grab`. What `moving` names moves with it and is not a target.
    pub fn new(scene: &Scene, selection: &Selection, moving: &Moving, grab: Point, grab_is_point: bool) -> Self {
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        let mut target = |q: Point| {
            if finite(q) {
                xs.push((q.x, q.y));
                ys.push((q.y, q.x));
            }
        };
        for (shape, path) in scene.layer.shapes.iter().enumerate() {
            let Shape::Path(path) = path else { continue };
            for (n, node) in path.nodes.iter().enumerate() {
                if node.on_curve() && !moving.points.contains(&(shape, n)) {
                    target(node.point());
                }
            }
        }
        for c in scene.components().iter().filter(|c| !moving.shapes.contains(&c.shape)) {
            c.nodes.iter().for_each(|&q| target(q));
        }
        let width = if scene.layer.width.is_finite() { scene.layer.width } else { 0.0 };
        if scene.upright_sides || scene.slant == 0.0 {
            xs.extend([(0.0, 0.0), (width, 0.0)]);
        }
        ys.extend(scene.metric_lines.iter().flat_map(|&y| [(y, 0.0), (y, width)]));

        let selected = |&&(s, n): &&(usize, usize)| selection.shapes.contains(&s) || selection.points.contains(&(s, n));
        let nodes = moving
            .points
            .iter()
            .filter(selected)
            .filter_map(|&(s, n)| scene.node(s, n))
            .filter(|n| n.on_curve())
            .map(|n| Probe { at: n.point(), x: true });
        let components = scene
            .components()
            .iter()
            .filter(|c| moving.shapes.contains(&c.shape) && !c.locked)
            .flat_map(|c| c.nodes.iter().map(|&at| Probe { at, x: !c.x_fixed }));
        let mut probes: Vec<Probe> = grab_is_point.then_some(Probe { at: grab, x: true }).into_iter().collect();
        probes.extend(nodes.chain(components).take(MAX_DRAGGED_NODES));
        if let Some(r) = crate::bbox::shown_box(scene, selection) {
            let corners = [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1), ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)];
            probes.extend(corners.map(|(x, y)| Probe { at: Point::new(x, y), x: true }));
        }
        probes.retain(|p| finite(p.at));
        Self { axes: [Sorted::new(xs), Sorted::new(ys)], probes, grab, grab_is_point }
    }

    /// Completes `snap`, the grabbed point's own snap of `target`, with the other dragged points:
    /// fills the axes it left free (`held` keeps a `Shift`-drag to its axis) from matches within
    /// `tol` font units, and draws every match at the final place.
    pub fn apply(&self, snap: &mut Snap, target: Point, held: Option<HoldAxis>, tol: f64) {
        if self.probes.is_empty() || !finite(target) || !tol.is_finite() || tol <= 0.0 {
            return;
        }
        // A pointer that only lines up with a node moves no point there.
        if !self.grab_is_point && snap.kind == Some(SnapKind::Align) && snap.marker.is_none() {
            *snap = Snap::none(target);
        }
        let free = [!snap.held[0] && held != Some(HoldAxis::Vertical), !snap.held[1] && held != Some(HoldAxis::Horizontal)];
        let (dx, dy) = (snap.point.x - self.grab.x, snap.point.y - self.grab.y);
        let mut shift = [0.0, 0.0];
        for (i, ((sorted, shift), free)) in [&self.axes[0], &self.axes[1]].into_iter().zip(&mut shift).zip(free).enumerate() {
            if !free {
                continue;
            }
            let best = self
                .probes
                .iter()
                .filter(|p| i == 1 || p.x)
                .filter_map(|p| {
                    let v = if i == 0 { p.at.x + dx } else { p.at.y + dy };
                    sorted.nearest(v).map(|(_, g)| g.at - v)
                })
                .min_by(|a, b| a.abs().total_cmp(&b.abs()));
            if let Some(d) = best.filter(|d| d.abs() <= tol) {
                *shift = d;
                snap.kind = snap.kind.or(Some(SnapKind::Align));
            }
        }
        // A point on a slanted line stays on it.
        shift[0] += snap.lean * shift[1];
        let from = snap.point;
        snap.point = Point::new(from.x + shift[0], from.y + shift[1]);
        // A marker and a line that end on the point go with it.
        if snap.marker == Some(from) {
            snap.marker = Some(snap.point);
        }
        for line in snap.lines.iter_mut().filter(|l| l.1 == from) {
            line.1 = snap.point;
        }
        self.lines(snap);
    }

    fn lines(&self, snap: &mut Snap) {
        let (dx, dy) = (snap.point.x - self.grab.x, snap.point.y - self.grab.y);
        // By (axis, group): how far the line reaches across.
        let mut found: BTreeMap<(usize, usize), (f64, f64, f64)> = BTreeMap::new();
        for p in &self.probes {
            let at = Point::new(if p.x { p.at.x + dx } else { p.at.x }, p.at.y + dy);
            for (i, (sorted, (v, across))) in self.axes.iter().zip([(at.x, at.y), (at.y, at.x)]).enumerate() {
                let Some((index, g)) = sorted.nearest(v).filter(|(_, g)| (g.at - v).abs() <= SAME) else { continue };
                let line = found.entry((i, index)).or_insert((g.at, g.lo, g.hi));
                line.1 = line.1.min(across);
                line.2 = line.2.max(across);
            }
        }
        // These lines include the grabbed point's own alignment and metric lines.
        if self.grab_is_point && snap.marker.is_none() {
            snap.lines.retain(|(a, b)| a.x != b.x && a.y != b.y);
        }
        let lines = found.into_iter().filter(|(_, (_, lo, hi))| hi > lo).take(MAX_MAGNETIC_LINES);
        snap.lines.extend(lines.map(|((i, _), (at, lo, hi))| match i {
            0 => (Point::new(at, lo), Point::new(at, hi)),
            _ => (Point::new(lo, at), Point::new(hi, at)),
        }));
    }
}
