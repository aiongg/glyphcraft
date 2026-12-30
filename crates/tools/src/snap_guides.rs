//! Snapping to guides and to the background (`docs/spec/03a` § 20, question 28;
//! `background.snapping`).
//!
//! [`crate::snap::snap`] asks these after the layer's own nodes and handles:
//!
//! | Target | Lands on |
//! |---|---|
//! | a node, anchor or handle of the background, also of its components | that point (handles last) |
//! | a guide line that crosses another, a metric line or a sidebearing near the point | the crossing |
//! | a guide line | the nearest point of the line |
//!
//! A guide offers several lines (`guide.setThickness`, `guide.addMarkers`): the guide itself; with
//! a thickness, its second edge and the centre line between the two; and at each marker, a line
//! across the guide through the marker. A guide with magnetism (`guide.setAppearance`) catches a
//! point within its own distance, in screen points, instead of the snap distance.
//!
//! A crossing beats the line alone, so a point dragged near where a guide meets the baseline
//! lands exactly on both. Metric lines and sidebearings on their own stay with
//! [`crate::snap::snap`], after guides.

use glyphcraft_geom::Point;
use glyphcraft_model::{Guide, guide_data};

use crate::geometry::{direction, dist, finite};
use crate::scene::Scene;
use crate::selection::GuideScope;
use crate::snap::{HoldAxis, Snap, SnapKind};
use crate::view::View;

/// Lines closer to parallel than this (the sine of the angle between them) do not cross.
const PARALLEL: f64 = 1e-9;
/// A direction component smaller than this is taken as 0 (axis-aligned lines).
const AXIS_EPSILON: f64 = 1e-12;

/// A straight line: a point on it and its direction (a unit vector).
#[derive(Clone, Copy, Debug)]
struct Line {
    origin: Point,
    dir: (f64, f64),
}

impl Line {
    fn new(origin: Point, angle_degrees: f64) -> Option<Self> {
        // cos 90° is not exactly 0: round such leftovers so a point snapped to a line across a
        // horizontal guide lands on a whole coordinate.
        let exact = |c: f64| if c.abs() < AXIS_EPSILON { 0.0 } else { c };
        let (dx, dy) = direction(angle_degrees);
        let dir = (exact(dx), exact(dy));
        (finite(origin) && dir.0.is_finite() && dir.1.is_finite()).then_some(Self { origin, dir })
    }

    /// The distance from `p` to the line and the nearest point on it.
    fn nearest(&self, p: Point) -> Option<(f64, Point)> {
        let along = (p.x - self.origin.x) * self.dir.0 + (p.y - self.origin.y) * self.dir.1;
        let foot = Point::new(self.origin.x + along * self.dir.0, self.origin.y + along * self.dir.1);
        let d = dist(p, foot);
        (d.is_finite() && finite(foot)).then_some((d, foot))
    }

    /// Where this line crosses `other`, or `None` for parallel lines.
    fn crossing(&self, other: &Line) -> Option<Point> {
        let (u, v) = (self.dir, other.dir);
        let cross = u.0 * v.1 - u.1 * v.0;
        if cross.abs() < PARALLEL {
            return None;
        }
        let (bx, by) = (other.origin.x - self.origin.x, other.origin.y - self.origin.y);
        let s = (bx * v.1 - by * v.0) / cross;
        let p = Point::new(self.origin.x + s * u.0, self.origin.y + s * u.1);
        finite(p).then_some(p)
    }
}

/// The nearest node or anchor, then the nearest handle, of the background within `tol` font
/// units of `p` ([`Scene::background_points`]).
pub fn background(scene: &Scene, p: Point, tol: f64) -> Option<Snap> {
    for want_on_curve in [true, false] {
        let mut best: Option<(f64, Point)> = None;
        for q in scene.background_points(want_on_curve) {
            let d = dist(p, q);
            if finite(q) && d <= tol && best.is_none_or(|b| d < b.0) {
                best = Some((d, q));
            }
        }
        if let Some((_, q)) = best {
            let kind = if want_on_curve { SnapKind::Node } else { SnapKind::Handle };
            return Some(Snap { point: q, kind: Some(kind), marker: Some(q), held: [true; 2], ..Snap::none(p) });
        }
    }
    None
}

/// One line a guide offers as a snap target.
#[derive(Clone, Copy, Debug)]
struct GuideLine {
    line: Line,
    /// How near, in font units, a point must be to snap to it.
    tol: f64,
    /// For the line across a guide at a marker: the marker's point on the guide.
    marker: Option<Point>,
}

/// The lines `g` offers, placed in the scene: the guide, its second edge and centre line when it
/// has a thickness, and a line across it at each marker. They all catch a point within the
/// guide's magnetism when it has one, else within `tol`.
fn guide_lines(scene: &Scene, view: &View, (scope, g): (GuideScope, &Guide), tol: f64, out: &mut Vec<GuideLine>) {
    let knob = scene.knob(scope, g);
    let Some(main) = Line::new(knob, g.angle) else { return };
    let tol = guide_data::magnetism(g).map_or(tol, |m| view.units(m));
    if !(tol.is_finite() && tol > 0.0) {
        return;
    }
    out.push(GuideLine { line: main, tol, marker: None });
    let (dx, dy) = main.dir;
    if let Some(t) = guide_data::thickness(g) {
        // The second edge lies on the left of the guide's direction for a positive thickness.
        for offset in [t, t / 2.0] {
            let origin = Point::new(knob.x - dy * offset, knob.y + dx * offset);
            if let Some(line) = Line::new(origin, g.angle) {
                out.push(GuideLine { line, tol, marker: None });
            }
        }
    }
    for d in guide_data::markers(g) {
        let at = Point::new(knob.x + dx * d, knob.y + dy * d);
        if let Some(line) = Line::new(at, g.angle + 90.0) {
            out.push(GuideLine { line, tol, marker: Some(at) });
        }
    }
}

/// The lines of the guides that show in the scene; `tol` is the snap distance in font units.
fn lines(scene: &Scene, view: &View, tol: f64) -> Vec<GuideLine> {
    let mut out = Vec::new();
    for (scope, g) in scene.shown_guides() {
        guide_lines(scene, view, (scope, g), tol, &mut out);
    }
    out
}

/// Where the guides' lines cross the line through `p` along `axis`, each with the distance in
/// font units within which it catches a point. `distance` is the snap distance in screen points.
pub fn crossings(scene: &Scene, view: &View, p: Point, axis: HoldAxis, distance: f64) -> Vec<(Point, f64)> {
    let Some(held) = Line::new(p, if axis == HoldAxis::Horizontal { 0.0 } else { 90.0 }) else { return Vec::new() };
    lines(scene, view, view.units(distance)).iter().filter_map(|g| held.crossing(&g.line).map(|q| (q, g.tol))).collect()
}

/// The sides of the box that are on the canvas, upright, slanted or both.
fn sides(scene: &Scene) -> Vec<Line> {
    let width = if scene.layer.width.is_finite() { scene.layer.width } else { 0.0 };
    let mut out = Vec::new();
    for x in [0.0, width] {
        if scene.upright_sides || scene.slant == 0.0 {
            out.extend(Line::new(Point::new(x, 0.0), 90.0));
        }
        if scene.slant != 0.0 {
            out.extend(Line::new(Point::new(x, scene.half_height), 1f64.atan2(scene.slant).to_degrees()));
        }
    }
    out
}

/// The guide line nearest to `p` within its distance (the guide's magnetism, else `distance`
/// screen points): where it crosses another guide line, a metric line or a sidebearing, when that
/// crossing is also within that distance, else the nearest point of the line.
pub fn guides(scene: &Scene, view: &View, p: Point, distance: f64) -> Option<Snap> {
    let all = lines(scene, view, view.units(distance));
    let mut nearest: Option<(f64, usize, Point)> = None;
    for (i, g) in all.iter().enumerate() {
        let Some((d, foot)) = g.line.nearest(p) else { continue };
        if d <= g.tol && nearest.is_none_or(|b| d < b.0) {
            nearest = Some((d, i, foot));
        }
    }
    let (_, index, foot) = nearest?;
    let guide = all.get(index)?;
    let tol = guide.tol;

    let others = all
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != index)
        .map(|(_, g)| g.line)
        .chain(scene.metric_lines.iter().filter_map(|&y| Line::new(Point::new(0.0, y), 0.0)))
        .chain(sides(scene));
    let mut crossing: Option<(f64, Point)> = None;
    for other in others {
        let Some(q) = guide.line.crossing(&other) else { continue };
        let d = dist(p, q);
        if d <= tol && crossing.is_none_or(|b| d < b.0) {
            crossing = Some((d, q));
        }
    }
    let point = crossing.map_or(foot, |(_, q)| q);
    // A point on a horizontal or vertical line alone may still slide along it.
    let (dx, dy) = guide.line.dir;
    let held = match crossing {
        None if dy == 0.0 => [false, true],
        None if dx == 0.0 => [true, false],
        _ => [true; 2],
    };
    let lines = guide.marker.filter(|m| dist(*m, point) > 0.0).map(|m| vec![(m, point)]).unwrap_or_default();
    Some(Snap { point, kind: Some(SnapKind::Guide), marker: Some(point), lines, held, ..Snap::none(p) })
}
