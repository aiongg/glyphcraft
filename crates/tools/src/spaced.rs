//! Keeps the nodes of a line drawn by hand apart: of two nodes close together one goes, and the curve that replaces
//! its two sides follows the hand.

use glyphcraft_geom::Point;
use glyphcraft_model::{Node, NodeKind};

use crate::geometry::dist;

/// The smallest turn at a node that makes it a corner, which stays, in degrees.
const CORNER_DEGREES: f64 = 30.0;

/// An on-curve node with the handles of the two sides.
struct Knot {
    node: Node,
    before: Option<Point>,
    after: Option<Point>,
}

/// `nodes` without those nearer than `apart` units to a neighbour, along the positions of the hand in `way`. Corners and
/// the two ends of an open line stay. Lines with quadratic curves come back as they are.
pub(crate) fn spaced(nodes: Vec<Node>, closed: bool, way: &[Point], apart: f64) -> Vec<Node> {
    let Some(mut knots) = knots(&nodes, closed) else { return nodes };
    // A closed line keeps two nodes, an open one its ends.
    while knots.len() > 2 {
        let Some(gone) = crowded(&knots, closed, apart) else { break };
        let count = knots.len();
        let (from, to) = ((gone + count - 1) % count, (gone + 1) % count);
        let Some((a, b)) = bridge(&knots, from, gone, to, way, closed) else { break };
        if let Some(knot) = knots.get_mut(from) {
            knot.after = a;
        }
        if let Some(knot) = knots.get_mut(to) {
            knot.before = b;
        }
        knots.remove(gone);
    }
    smooth_through(&mut knots, closed);
    written(knots, closed)
}

fn knots(nodes: &[Node], closed: bool) -> Option<Vec<Knot>> {
    if nodes.iter().any(|n| n.kind == NodeKind::QCurve) {
        return None;
    }
    let first = nodes.iter().position(|n| n.kind != NodeKind::OffCurve)?;
    let mut knots: Vec<Knot> = Vec::new();
    let mut handles: Vec<Point> = Vec::new();
    for node in nodes.iter().cycle().skip(first).take(nodes.len() + usize::from(closed)) {
        if node.kind == NodeKind::OffCurve {
            handles.push(node.point());
            continue;
        }
        let (a, b) = (handles.first().copied(), handles.get(1).copied());
        handles.clear();
        if let Some(last) = knots.last_mut() {
            last.after = a;
        }
        knots.push(Knot { node: node.clone(), before: b, after: None });
    }
    // Round a closed line the first node came twice; the second time holds the side that ends there.
    if closed && knots.len() > 1 {
        let again = knots.pop()?;
        let start = knots.first_mut()?;
        start.before = again.before;
        start.node.kind = again.node.kind;
    }
    Some(knots)
}

fn written(knots: Vec<Knot>, closed: bool) -> Vec<Node> {
    let off = |p: Point| Node::new(p.x, p.y, NodeKind::OffCurve);
    let mut out = Vec::new();
    let mut after: Option<Point> = None;
    let mut closing = Vec::new();
    for (i, knot) in knots.into_iter().enumerate() {
        let sides: Vec<Node> = after.zip(knot.before).map(|(a, b)| vec![off(a), off(b)]).unwrap_or_default();
        let mut node = knot.node;
        if i > 0 {
            node.kind = if sides.is_empty() { NodeKind::Line } else { NodeKind::Curve };
            out.extend(sides);
        } else {
            closing.extend(knot.before);
        }
        after = knot.after;
        out.push(node);
    }
    if closed {
        let sides = after.zip(closing.first().copied());
        if let Some(first) = out.first_mut() {
            first.kind = if sides.is_some() { NodeKind::Curve } else { NodeKind::Line };
        }
        out.extend(sides.into_iter().flat_map(|(a, b)| [off(a), off(b)]));
    }
    out
}

/// The direction into a knot or out of it, from the handle or else from the node beside it.
fn toward(from: Point, handle: Option<Point>, node: Point) -> Point {
    handle.filter(|h| dist(*h, from) > 1e-9).unwrap_or(node)
}

fn corner(knots: &[Knot], i: usize, closed: bool) -> bool {
    let count = knots.len();
    if !closed && (i == 0 || i + 1 == count) {
        return true;
    }
    let (Some(knot), Some(prev), Some(next)) = (knots.get(i), knots.get((i + count - 1) % count), knots.get((i + 1) % count)) else {
        return true;
    };
    let p = knot.node.point();
    let (a, b) = (p - toward(p, knot.before, prev.node.point()), toward(p, knot.after, next.node.point()) - p);
    a.cross(b).atan2(a.dot(b)).abs().to_degrees() >= CORNER_DEGREES
}

/// The node to take out of the closest pair that is nearer than `apart`: not a corner, and of two that are free the one
/// that is nearer to its other neighbour.
fn crowded(knots: &[Knot], closed: bool, apart: f64) -> Option<usize> {
    let count = knots.len();
    let point = |i: usize| knots.get(i % count).map(|k| k.node.point());
    let gap = |a: usize, b: usize| point(a).zip(point(b)).map_or(f64::INFINITY, |(a, b)| dist(a, b));
    let sides = if closed { count } else { count.saturating_sub(1) };
    let mut pairs: Vec<(f64, usize)> = (0..sides).map(|i| (gap(i, i + 1), i)).filter(|(d, _)| *d < apart).collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    pairs.into_iter().find_map(|(_, i)| {
        let j = (i + 1) % count;
        match (corner(knots, i, closed), corner(knots, j, closed)) {
            (true, true) => None,
            (true, false) => Some(j),
            (false, true) => Some(i),
            (false, false) => Some(if gap(i + count - 1, i) < gap(j, j + 1) { i } else { j }),
        }
    })
}

/// Lays the two handles of every node that is no corner on one line through it, and calls the node smooth.
fn smooth_through(knots: &mut [Knot], closed: bool) {
    for i in 0..knots.len() {
        if corner(knots, i, closed) {
            continue;
        }
        let Some(knot) = knots.get_mut(i) else { continue };
        let (Some(a), Some(b)) = (knot.before, knot.after) else { continue };
        let p = knot.node.point();
        let (into, out) = (p - a, b - p);
        if into.hypot() > 1e-9 && out.hypot() > 1e-9 {
            let along = into / into.hypot() + out / out.hypot();
            if along.hypot() > 1e-9 {
                let along = along / along.hypot();
                (knot.before, knot.after) = (Some(p - along * into.hypot()), Some(p + along * out.hypot()));
                knot.node.smooth = true;
            }
        }
    }
}

/// The place in `way` nearest to `p`.
fn nearest(way: &[Point], p: Point) -> Option<usize> {
    (0..way.len()).min_by(|a, b| {
        let off = |i: &usize| way.get(*i).map_or(f64::INFINITY, |q| dist(*q, p));
        off(a).total_cmp(&off(b))
    })
}

/// The handles of the one curve from the knot `from` to `to` that takes the place of the two sides of `gone`: it leaves and
/// arrives in the directions the two have, with the lengths that follow the hand closest (least squares).
fn bridge(knots: &[Knot], from: usize, gone: usize, to: usize, way: &[Point], closed: bool) -> Option<(Option<Point>, Option<Point>)> {
    let (a, mid, b) = (knots.get(from)?, knots.get(gone)?, knots.get(to)?);
    let (p, q) = (a.node.point(), b.node.point());
    if a.after.is_none() && mid.after.is_none() {
        return Some((None, None));
    }
    let unit = |v: glyphcraft_geom::Vec2| if v.hypot() > 1e-9 { v / v.hypot() } else { v };
    let out = unit(toward(p, a.after, mid.node.point()) - p);
    let back = unit(toward(q, b.before, mid.node.point()) - q);
    let (start, end) = (nearest(way, p)?, nearest(way, q)?);
    let length = if end > start {
        end - start
    } else if closed {
        way.len().saturating_sub(start) + end
    } else {
        0
    };
    let run: Vec<Point> = way.iter().cycle().skip(start).take(length + 1).copied().collect();
    let total: f64 = run.windows(2).map(|w| w.first().zip(w.last()).map_or(0.0, |(a, b)| dist(*a, *b))).sum();
    let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut along, mut last) = (0.0, p);
    for &point in &run {
        along += dist(last, point);
        last = point;
        let t = if total > 0.0 { (along / total).min(1.0) } else { 0.0 };
        let s = 1.0 - t;
        let (b1, b2) = (3.0 * s * s * t, 3.0 * s * t * t);
        let (u, v) = (out * b1, back * b2);
        let ends = p.to_vec2() * (s * s * s + b1) + q.to_vec2() * (b2 + t * t * t);
        let rest = point.to_vec2() - ends;
        c00 += u.dot(u);
        c01 += u.dot(v);
        c11 += v.dot(v);
        x0 += u.dot(rest);
        x1 += v.dot(rest);
    }
    let det = c00 * c11 - c01 * c01;
    let chord = dist(p, q);
    let fair = |d: f64| d.is_finite() && d > chord * 0.05 && d < total.max(chord);
    let (mut l, mut r) = if det.abs() > 1e-9 { ((x0 * c11 - x1 * c01) / det, (c00 * x1 - c01 * x0) / det) } else { (0.0, 0.0) };
    if !(fair(l) && fair(r)) {
        (l, r) = (total / 3.0, total / 3.0);
    }
    Some((Some(p + out * l), Some(q + back * r)))
}
