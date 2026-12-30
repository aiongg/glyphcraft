//! Add Extremes and Force Extremes (`path.addExtremes`, `path.forceExtremes`,
//! `extremes.definitions`, docs/spec/03a › question 17), and Align Nodes to Extremes (`path.alignNodesToExtremes`).

use std::collections::HashSet;

use glyphcraft_geom::curve_faults::{Axis, Extreme, SAME_POINT, missing_extremes};
use glyphcraft_geom::joint::{Joint, Unchanged};
use glyphcraft_geom::{CubicBez, ParamCurve, Point, Vec2};

use crate::PathOpError;
use crate::contour::{Contour, Node, NodeKind, Piece, RNode, Ring, SplitSegment, dist_to_segment, round_to_grid, split_segment, unit_roots};

/// A smooth node between two cubics moves onto an extreme this close: this many units, or this
/// share of the length (along the chord) of the segment the extreme is on, whichever is more.
pub const NEAR_EXTREME_DISTANCE: f64 = 2.0;
pub const NEAR_EXTREME_SHARE: f64 = 0.01;
/// A node moves onto an extreme only when the two refitted curves stay within this many units of
/// the old ones.
pub const MAX_EXTREME_SHIFT: f64 = 0.5;
/// Align Nodes to Extremes moves a node onto an extreme within this share of the curve from it. Less than half, so that
/// a node halfway between two extremes, as on a circle turned by 45°, stays.
pub const BESIDE_SHARE: f64 = 0.4;
/// Where the node cannot move, a handle within this many degrees of horizontal or vertical, at a
/// node within [`NEAR_EXTREME_DISTANCE`] of an extreme, is made exactly horizontal or vertical (the
/// `almostOrthogonalHandle` thresholds).
pub const NEAR_EXTREME_DEGREES: f64 = 2.0;
/// Points sampled on a curve that is refitted, and rounds of the fit.
const FIT_SAMPLES: usize = 24;
const FIT_ROUNDS: usize = 4;
/// Most times the curves are looked at again after they were cut: a part of one is shorter than the whole, so that an extreme
/// too close to an end by a tenth of the whole can count on it.
const MAX_ROUNDS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExtremesOptions {
    /// Force Extremes: no short-segment exception.
    pub force: bool,
    /// New points are rounded to multiples of this many units; 0 leaves them unrounded.
    pub grid: f64,
    /// A threshold of its own: an extreme closer than this many units to a point is skipped, in
    /// place of the rule `force` chooses.
    pub min_segment: Option<f64>,
}

/// Degrees between a handle direction and the tangent an extreme of `axis` has.
fn off_by(axis: Axis, v: Vec2) -> f64 {
    let (across, along) = match axis {
        Axis::X => (v.x.abs(), v.y.abs()),
        Axis::Y => (v.y.abs(), v.x.abs()),
    };
    across.atan2(along).to_degrees()
}

/// Lines the handle `h` up with node `p` so the tangent at `p` has an extreme of `axis`.
fn align(axis: Axis, h: &mut Node, p: Point) {
    match axis {
        Axis::X => h.point.x = p.x,
        Axis::Y => h.point.y = p.y,
    }
}

/// Add Extremes (or Force Extremes) on one contour, on the segments whose two end nodes are in
/// `selected` (indices into `contour.nodes`), or on all of them.
///
/// First, a smooth node between two cubics with an extreme near it (within 2 units or 1% of the
/// segment) moves onto the extreme, its handles made exactly horizontal or vertical and the two
/// curves refitted, when they stay within half a unit of the old ones. Where a node cannot move, a
/// node whose handle is within 2° of horizontal or vertical, and that has an extreme of that
/// direction within 2 units on the handle's segment, keeps its place and has its handles that are
/// within 2° made exactly horizontal or vertical. Either way the extreme is on the node and no
/// point is added next to it. Then a node goes at each point inside a curve where the tangent is horizontal or vertical.
/// Add Extremes skips an extreme closer than 3 units, or than both 10 units and a tenth of its
/// segment's chord, to an end of its segment or to the extreme before it; Force Extremes adds every extreme that is a new point.
/// New nodes are smooth and rounded to `grid`, and their handles are lined up with them so the
/// tangent stays exactly horizontal or vertical. A quadratic spline that gets a node has each of
/// its implied on-curve points made a node.
pub fn add_extremes(contour: &Contour, selected: Option<&[usize]>, options: ExtremesOptions) -> Result<Contour, PathOpError> {
    add_extremes_together(&[contour], selected, options)?.pop().ok_or_else(|| PathOpError::Malformed("no path was given".into()))
}

/// [`add_extremes`] on the drawings of one contour in several masters, which get as many nodes each: where one drawing lacks a node
/// at an extreme, every drawing gets one. In a drawing without that extreme on the segment it is at the same share of the curve,
/// and the curve keeps its shape. Drawings that are not built the same get their nodes each by itself.
pub fn add_extremes_together(contours: &[&Contour], selected: Option<&[usize]>, options: ExtremesOptions) -> Result<Vec<Contour>, PathOpError> {
    let mut rings = contours.iter().map(|contour| Ring::from_contour(contour)).collect::<Result<Vec<Ring>, _>>()?;
    let alike = |a: &Ring, b: &Ring| {
        let same = |(a, b): (&RNode, &RNode)| a.node.kind == b.node.kind && a.ctrl.len() == b.ctrl.len();
        a.closed == b.closed && a.len() == b.len() && a.nodes.iter().zip(&b.nodes).all(same)
    };
    if !rings.windows(2).all(|pair| matches!(pair, [a, b] if alike(a, b))) {
        return contours.iter().map(|contour| add_extremes(contour, selected, options)).collect();
    }
    let set: Option<HashSet<usize>> = selected.map(|s| s.iter().copied().collect());
    // A node made between two chosen ones is marked.
    let chosen = |r: &RNode| r.mark || set.as_ref().is_none_or(|s| r.src.is_some_and(|i| s.contains(&i)));

    for ring in &mut rings {
        for j in 0..ring.len() {
            if ring.nodes.get(j).is_some_and(&chosen) && !move_onto_extreme(ring, j, options.grid) {
                align_near_extreme(ring, j);
            }
        }
    }

    // Drawings with other extremes on a segment than the one with the most get theirs in a later round.
    let rounds = if options.force && rings.len() < 2 { 1 } else { MAX_ROUNDS };
    for _ in 0..rounds {
        let mut found: Vec<Vec<Vec<Cut>>> = rings.iter().map(|ring| missing(ring, &chosen, options)).collect();
        if found.iter().flatten().all(Vec::is_empty) {
            break;
        }
        share(&mut found);
        for (ring, cuts) in rings.iter_mut().zip(&found) {
            cut_ring(ring, cuts, options.grid);
        }
    }
    Ok(rings.iter().map(Ring::to_contour).collect())
}

/// A place on a segment that gets a node.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cut {
    piece: usize,
    t: f64,
    /// The extreme it is at; `None` where only another drawing has one.
    axis: Option<Axis>,
}

impl Cut {
    /// What makes the same nodes of two cuts: one at an end of a piece is at the implied point there, and adds none.
    fn sort(&self) -> (usize, Option<Axis>, bool, bool) {
        (self.piece, self.axis, self.t <= 0.0, self.t >= 1.0)
    }
}

/// The extremes that lack a node on the segments between two chosen nodes, for each segment by the node it ends at.
fn missing(ring: &Ring, chosen: impl Fn(&RNode) -> bool, options: ExtremesOptions) -> Vec<Vec<Cut>> {
    let of = |j: usize| {
        let ends_chosen = ring.nodes.get(j).is_some_and(&chosen) && ring.prev(j).and_then(|p| ring.nodes.get(p)).is_some_and(&chosen);
        if !ends_chosen {
            return Vec::new();
        }
        extremes(ring, j, options).iter().map(|e| Cut { piece: e.piece, t: e.t, axis: Some(e.axis) }).collect()
    };
    (0..ring.len()).map(of).collect()
}

/// Gives the drawings the same cuts, segment by segment: those of the drawing with the most. A drawing with the same extremes
/// keeps its own places for them; any other is cut at the mean of the places in those that have them.
fn share(found: &mut [Vec<Vec<Cut>>]) {
    for j in 0..found.first().map_or(0, Vec::len) {
        let of = |drawing: &Vec<Vec<Cut>>| drawing.get(j).cloned().unwrap_or_default();
        let mut most: Vec<Cut> = Vec::new();
        for own in found.iter().map(of) {
            if own.len() > most.len() {
                most = own;
            }
        }
        let same = |own: &[Cut]| own.len() == most.len() && own.iter().zip(&most).all(|(a, b)| a.sort() == b.sort());
        let having: Vec<Vec<Cut>> = found.iter().map(of).filter(|own| same(own)).collect();
        let mean = |(i, cut): (usize, &Cut)| {
            let places = having.iter().filter_map(|own| own.get(i)).map(|cut| cut.t);
            Cut { t: places.sum::<f64>() / having.len().max(1) as f64, axis: None, ..*cut }
        };
        let shared: Vec<Cut> = most.iter().enumerate().map(mean).collect();
        for own in found.iter_mut().filter_map(|drawing| drawing.get_mut(j)).filter(|own| !same(own)) {
            own.clone_from(&shared);
        }
    }
}

/// Puts a node at each of `cuts`, given for each segment by the node it ends at.
fn cut_ring(ring: &mut Ring, cuts: &[Vec<Cut>], grid: f64) {
    let mut out: Vec<RNode> = Vec::with_capacity(ring.len());
    let mut axes: Vec<Option<Axis>> = Vec::with_capacity(ring.len());
    let mut tail: Vec<(RNode, Option<Axis>)> = Vec::new();
    for j in 0..ring.len() {
        let Some(original) = ring.nodes.get(j) else { continue };
        let found = cuts.get(j).map(Vec::as_slice).unwrap_or_default();
        let places: Vec<(usize, f64)> = found.iter().map(|cut| (cut.piece, cut.t)).collect();
        let Some(SplitSegment { mut nodes, at }) = split_segment(ring, j, &places).filter(|_| !found.is_empty()) else {
            out.push(original.clone());
            axes.push(None);
            continue;
        };
        let new = nodes.len().saturating_sub(1);
        for (i, r) in nodes.iter_mut().enumerate() {
            for c in &mut r.ctrl {
                c.point = round_to_grid(c.point, grid);
            }
            if i < new {
                r.node.point = round_to_grid(r.node.point, grid);
                r.mark = true;
            }
        }
        // The implied points of a spline are among `nodes` too, and have no extreme.
        let mut marks: Vec<Option<Axis>> = vec![None; nodes.len()];
        for (cut, i) in found.iter().zip(at) {
            if let Some(m) = i.and_then(|i| marks.get_mut(i)) {
                *m = cut.axis;
            }
        }
        if j == 0 && ring.closed {
            // The start stays first; the closing segment's new nodes go at the end.
            let end = nodes.pop();
            marks.pop();
            tail = nodes.into_iter().zip(marks).collect();
            if let Some(end) = end {
                out.push(end);
                axes.push(None);
            }
        } else {
            out.extend(nodes);
            axes.extend(marks);
        }
    }
    for (r, a) in tail {
        out.push(r);
        axes.push(a);
    }
    ring.nodes = out;
    for (i, axis) in axes.iter().enumerate() {
        let (Some(axis), Some(p)) = (axis, ring.nodes.get(i).map(|r| r.node.point)) else { continue };
        if let Some(h) = ring.nodes.get_mut(i).and_then(|r| r.ctrl.last_mut()) {
            align(*axis, h, p);
        }
        if let Some(h) = ring.next(i).and_then(|n| ring.nodes.get_mut(n)).and_then(|r| r.ctrl.first_mut()) {
            align(*axis, h, p);
        }
    }
}

/// The extremes that lack a node inside the segment that ends at node `j`, in path order ([`missing_extremes`]).
fn extremes(ring: &Ring, j: usize, options: ExtremesOptions) -> Vec<Extreme> {
    let Some(seg) = ring.seg(j).filter(|seg| seg.is_curve()) else { return Vec::new() };
    let least = options.min_segment.or_else(|| options.force.then_some(SAME_POINT));
    missing_extremes(&seg.measured(), least, options.grid)
}

/// The segment that ends at node `j` when it is a cubic.
fn cubic(ring: &Ring, j: usize) -> Option<CubicBez> {
    let seg = ring.seg(j)?;
    match (seg.kind, seg.ctrl) {
        (NodeKind::Curve, [a, b]) => Some(CubicBez::new(seg.from, a.point, b.point, seg.to)),
        _ => None,
    }
}

/// Moves node `j`, smooth between two cubics, onto the nearest extreme close to it on either of
/// them, and refits the two. Returns whether it did.
fn move_onto_extreme(ring: &mut Ring, j: usize, grid: f64) -> bool {
    let Some((next, na, nb)) = moved_onto_extreme(ring, j, grid) else { return false };
    if let Some(r) = ring.nodes.get_mut(j) {
        r.node.point = na.p3;
        r.node.smooth = true;
        for (h, p) in r.ctrl.iter_mut().zip([na.p1, na.p2]) {
            h.point = p;
        }
    }
    if let Some(r) = ring.nodes.get_mut(next) {
        for (h, p) in r.ctrl.iter_mut().zip([nb.p1, nb.p2]) {
            h.point = p;
        }
    }
    true
}

/// The node after `j` and the two curves at node `j` once it has moved. The curves must stay within
/// [`MAX_EXTREME_SHIFT`] of the old ones, and a node whose handle is horizontal or vertical is an extreme
/// already.
fn moved_onto_extreme(ring: &Ring, j: usize, grid: f64) -> Option<(usize, CubicBez, CubicBez)> {
    let next = ring.next(j).filter(|n| *n != j)?;
    if ring.looks_smooth(j, NEAR_EXTREME_DEGREES) != Some(true) {
        return None;
    }
    let (a, b) = (cubic(ring, j)?, cubic(ring, next)?);
    if level(a.p3 - a.p2) || level(b.p1 - b.p0) {
        return None;
    }
    let near = |c: CubicBez| NEAR_EXTREME_DISTANCE.max(NEAR_EXTREME_SHARE * c.p0.distance(c.p3));
    let beside = nearest_extreme(a, b, |c, share, distance| share < 0.5 && distance <= near(c))?;
    let (na, nb) = refit_at(a, b, beside, grid, MAX_EXTREME_SHIFT)?;
    Some((next, na, nb))
}

/// The two curves of `j` with its node on the nearest extreme beside it, the handles there exactly
/// horizontal or vertical, for Align Nodes to Extremes. An extreme is beside the node within
/// [`BESIDE_SHARE`] of its curve. The curves are refitted, and stay within
/// [`NEAR_EXTREME_DISTANCE`] units or [`NEAR_EXTREME_SHARE`] of their two chords, whichever is more,
/// of the old ones.
pub fn node_to_extreme(j: Joint, grid: f64) -> Result<Joint, Unchanged> {
    let Joint { before: a, after: b } = j;
    if !j.finite() || a.p3.distance(b.p0) > SAME_POINT {
        return Err(Unchanged::NotAJoint);
    }
    let (Some(into), Some(out)) = (unit(a.p3 - a.p2), unit(b.p1 - b.p0)) else { return Err(Unchanged::NotAJoint) };
    if level(into) && level(out) {
        return Err(Unchanged::AtExtreme);
    }
    let beside = nearest_extreme(a, b, |_, share, _| share <= BESIDE_SHARE).ok_or(Unchanged::NoExtreme)?;
    let most = NEAR_EXTREME_DISTANCE.max(NEAR_EXTREME_SHARE * (a.p0.distance(a.p3) + b.p0.distance(b.p3)));
    let (before, after) = refit_at(a, b, beside, grid, most).ok_or(Unchanged::ShapeChanges)?;
    let new = Joint { before, after };
    if new.finite() { Ok(new) } else { Err(Unchanged::ShapeChanges) }
}

fn level(v: Vec2) -> bool {
    v.x == 0.0 || v.y == 0.0
}

/// An extreme on one of the two curves at a node.
#[derive(Clone, Copy, Debug)]
struct Beside {
    /// On the curve that ends at the node, not on the one that starts there.
    incoming: bool,
    t: f64,
    axis: Axis,
}

/// The extreme of `a`, which ends at the node, or of `b`, which starts there, that is nearest to the
/// node, of those `counts` takes: it gets the curve, the share of the curve's parameter between
/// the node and the extreme, and the distance.
fn nearest_extreme(a: CubicBez, b: CubicBez, counts: impl Fn(CubicBez, f64, f64) -> bool) -> Option<Beside> {
    let mut best: Option<(f64, Beside)> = None;
    for (incoming, c) in [(true, a), (false, b)] {
        let (qa, qb, qc) = Piece::Cubic(c).deriv_coeffs();
        for axis in [Axis::X, Axis::Y] {
            for t in unit_roots(axis.of(qa), axis.of(qb), axis.of(qc)) {
                let distance = c.eval(t).distance(a.p3);
                let share = if incoming { 1.0 - t } else { t };
                if counts(c, share, distance) && best.is_none_or(|(least, _)| distance < least) {
                    best = Some((distance, Beside { incoming, t, axis }));
                }
            }
        }
    }
    best.map(|(_, beside)| beside)
}

/// The curves `a` and `b`, which meet at a node, with the node at the extreme `at`: the curve it is
/// on is cut there, and one curve is fitted to the rest of it and the other curve. `None` when the
/// new curves are more than `most` units from the old ones.
fn refit_at(a: CubicBez, b: CubicBez, at: Beside, grid: f64, most: f64) -> Option<(CubicBez, CubicBez)> {
    let Beside { incoming, t, axis } = at;
    let c = if incoming { a } else { b };
    let (qa, qb, qc) = Piece::Cubic(c).deriv_coeffs();
    let along = qa * (t * t) + qb * t + qc;
    let direction = match axis {
        Axis::X => Vec2::new(0.0, along.y.signum()),
        Axis::Y => Vec2::new(along.x.signum(), 0.0),
    };
    let target = round_to_grid(c.eval(t), grid);
    let sample = |c: CubicBez| (1..=FIT_SAMPLES).map(move |i| c.eval(i as f64 / FIT_SAMPLES as f64));
    let (mut na, mut nb) = if incoming {
        let mut points = vec![target];
        points.extend(sample(a.subsegment(t..1.0)));
        points.extend(sample(b));
        (CubicBez { p3: target, ..a.subsegment(0.0..t) }, fit(&points, direction, unit(b.p3 - b.p2)?)?)
    } else {
        let mut points = vec![a.p0];
        points.extend(sample(a));
        points.extend(sample(b.subsegment(0.0..t)));
        if let Some(last) = points.last_mut() {
            *last = target;
        }
        (fit(&points, unit(a.p1 - a.p0)?, direction)?, CubicBez { p0: target, ..b.subsegment(t..1.0) })
    };
    for p in [&mut na.p1, &mut na.p2, &mut nb.p1, &mut nb.p2] {
        *p = round_to_grid(*p, grid);
    }
    match axis {
        Axis::X => (na.p2.x, nb.p1.x) = (target.x, target.x),
        Axis::Y => (na.p2.y, nb.p1.y) = (target.y, target.y),
    }
    let runs_on = (na.p3 - na.p2).dot(direction) > 0.0 && (nb.p1 - nb.p0).dot(direction) > 0.0;
    let close = within(&[a, b], &[na, nb], most) && within(&[na, nb], &[a, b], most);
    (runs_on && close).then_some((na, nb))
}

fn unit(v: Vec2) -> Option<Vec2> {
    (v.hypot() > 1e-9).then(|| v.normalize())
}

/// Do all of `a`'s sampled points lie within `most` units of `b`?
fn within(a: &[CubicBez], b: &[CubicBez], most: f64) -> bool {
    let points = |cs: &[CubicBez], n: usize| -> Vec<Point> { cs.iter().flat_map(|c| (0..=n).map(move |i| c.eval(i as f64 / n as f64))).collect() };
    let line = points(b, 2 * FIT_SAMPLES);
    points(a, FIT_SAMPLES).iter().all(|p| line.windows(2).any(|w| matches!(w, [q, r] if dist_to_segment(*p, *q, *r) <= most)))
}

/// The cubic from the first of `points` to the last that leaves along `from` and arrives along `to`
/// (unit vectors) and lies closest to the points: least squares over the two handle lengths, with
/// parameters by chord length, improved by Newton steps.
fn fit(points: &[Point], from: Vec2, to: Vec2) -> Option<CubicBez> {
    let (p0, p3) = (*points.first()?, *points.last()?);
    let mut params = Vec::with_capacity(points.len());
    let mut length = 0.0;
    let mut last = p0;
    for p in points {
        length += p.distance(last);
        last = *p;
        params.push(length);
    }
    if !(length.is_finite() && length > 0.0) {
        return None;
    }
    for u in &mut params {
        *u /= length;
    }
    let mut best = None;
    for _ in 0..FIT_ROUNDS {
        let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (p, &u) in points.iter().zip(&params) {
            let v = 1.0 - u;
            let (b0, b1, b2, b3) = (v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u);
            let (e0, e1) = (from * b1, to * -b2);
            let rest = p.to_vec2() - p0.to_vec2() * (b0 + b1) - p3.to_vec2() * (b2 + b3);
            c00 += e0.dot(e0);
            c01 += e0.dot(e1);
            c11 += e1.dot(e1);
            x0 += e0.dot(rest);
            x1 += e1.dot(rest);
        }
        let det = c00 * c11 - c01 * c01;
        if !(det.is_finite() && det.abs() > 1e-12) {
            break;
        }
        let (h0, h1) = ((x0 * c11 - x1 * c01) / det, (c00 * x1 - c01 * x0) / det);
        if !(h0.is_finite() && h1.is_finite() && h0 > 0.0 && h1 > 0.0) {
            break;
        }
        let c = CubicBez::new(p0, p0 + from * h0, p3 - to * h1, p3);
        best = Some(c);
        let (qa, qb, qc) = Piece::Cubic(c).deriv_coeffs();
        for (p, u) in points.iter().zip(&mut params) {
            let off = c.eval(*u) - *p;
            let d1 = (qa * (*u * *u) + qb * *u + qc) * 3.0;
            let d2 = (qa * (2.0 * *u) + qb) * 3.0;
            let below = d1.dot(d1) + off.dot(d2);
            if below.abs() > 1e-12 {
                *u = (*u - off.dot(d1) / below).clamp(0.0, 1.0);
            }
        }
    }
    best
}

/// Makes the handles of node `j` exactly horizontal or vertical where one of them is nearly so and
/// its segment has an extreme of that direction close to the node.
fn align_near_extreme(ring: &mut Ring, j: usize) {
    let Some(p) = ring.nodes.get(j).map(|r| r.node.point) else { return };
    let next = ring.next(j);
    let handle_in = ring.seg(j).filter(|s| s.is_curve()).and_then(|s| s.ctrl.last()).map(|h| h.point - p);
    let handle_out = next.and_then(|n| ring.seg(n)).filter(|s| s.is_curve()).and_then(|s| s.ctrl.first()).map(|h| h.point - p);
    let near =
        |v: Option<Vec2>, axis: Axis| v.is_some_and(|v| v.hypot() > 0.0 && (f64::MIN_POSITIVE..=NEAR_EXTREME_DEGREES).contains(&off_by(axis, v)));
    let extreme_near = |seg_end: Option<usize>, axis: Axis| {
        let Some(seg) = seg_end.and_then(|e| ring.seg(e)) else { return false };
        seg.pieces().iter().any(|piece| {
            let (a, b, c) = piece.deriv_coeffs();
            unit_roots(axis.of(a), axis.of(b), axis.of(c)).iter().any(|&t| piece.eval(t).distance(p) <= NEAR_EXTREME_DISTANCE)
        })
    };
    let Some(axis) = [Axis::X, Axis::Y]
        .into_iter()
        .find(|&axis| (near(handle_in, axis) && extreme_near(Some(j), axis)) || (near(handle_out, axis) && extreme_near(next, axis)))
    else {
        return;
    };
    if near(handle_in, axis)
        && let Some(h) = ring.nodes.get_mut(j).and_then(|r| r.ctrl.last_mut())
    {
        align(axis, h, p);
    }
    if near(handle_out, axis)
        && let Some(h) = next.and_then(|n| ring.nodes.get_mut(n)).and_then(|r| r.ctrl.first_mut())
    {
        align(axis, h, p);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::contour::{NodeKind, contours_from_bez};
    use crate::coverage_difference;
    use glyphcraft_geom::BezPath;

    /// A circle of radius 100 around (0, 0) drawn with four cubics whose nodes sit at 45°, so
    /// none of its extremes has a node.
    fn rotated_circle() -> Contour {
        let k = 0.552_284_749_8 * 100.0;
        let dir = |deg: f64| Vec2::new(deg.to_radians().cos(), deg.to_radians().sin());
        let nodes: Vec<Vec2> = (0..4).map(|q| dir(-45.0 + 90.0 * q as f64) * 100.0).collect();
        let mut path = BezPath::new();
        path.move_to(nodes[0].to_point());
        for (q, &pa) in nodes.iter().enumerate() {
            let a = -45.0 + 90.0 * q as f64;
            let pb = nodes[(q + 1) % 4];
            let ta = dir(a + 90.0) * k;
            let tb = dir(a) * k;
            path.curve_to((pa + ta).to_point(), (pb + tb).to_point(), pb.to_point());
        }
        path.close_path();
        contours_from_bez(&path).remove(0)
    }

    /// The drawings of a glyph in its masters keep as many nodes each, also where only one of them has the extreme.
    #[test]
    fn an_extreme_in_one_drawing_gives_every_drawing_a_node() {
        let drawing = |first: (f64, f64), second: (f64, f64), end: f64| {
            let mut path = BezPath::new();
            path.move_to((0.0, 0.0));
            path.curve_to(first, second, (200.0, end));
            path.line_to((200.0, 300.0));
            path.line_to((0.0, 300.0));
            path.close_path();
            contours_from_bez(&path).remove(0)
        };
        let bowed = drawing((60.0, -80.0), (140.0, -80.0), 0.0);
        let rising = drawing((60.0, 20.0), (140.0, 50.0), 80.0);
        let options = ExtremesOptions { force: false, grid: 1.0, min_segment: None };
        assert_eq!(add_extremes(&rising, None, options).unwrap(), rising, "it has no extreme of its own");
        let kinds = |contour: &Contour| contour.nodes.iter().map(|node| node.kind).collect::<Vec<_>>();
        for drawings in [[&bowed, &rising], [&rising, &bowed]] {
            let out = add_extremes_together(&drawings, None, options).unwrap();
            assert_eq!(out[0].nodes.len(), bowed.nodes.len() + 3, "a node and its two handles");
            assert_eq!(kinds(&out[0]), kinds(&out[1]));
            for (before, after) in drawings.iter().zip(&out) {
                let d = coverage_difference(&[before.to_bez().unwrap()], &[after.to_bez().unwrap()]).unwrap();
                assert!(d.within(1.0, 0.01), "the curve keeps its shape: {d:?}");
            }
        }
    }

    #[test]
    fn a_circle_without_extremes_gets_four() {
        let circle = rotated_circle();
        let out = add_extremes(&circle, None, ExtremesOptions { force: false, grid: 1.0, min_segment: None }).unwrap();
        let on: Vec<&Node> = out.nodes.iter().filter(|n| n.on_curve()).collect();
        assert_eq!(on.len(), 8);
        for p in [Point::new(100.0, 0.0), Point::new(0.0, 100.0), Point::new(-100.0, 0.0), Point::new(0.0, -100.0)] {
            let n = on.iter().find(|n| n.point == p).unwrap_or_else(|| panic!("no node at {p:?}: {on:?}"));
            assert!(n.smooth && n.kind == NodeKind::Curve);
        }
        // Each new node's handles are exactly horizontal or vertical.
        let n = out.nodes.len();
        for (i, node) in out.nodes.iter().enumerate() {
            if !node.on_curve() || !(node.point.x == 0.0 || node.point.y == 0.0) {
                continue;
            }
            let before = out.nodes[(i + n - 1) % n].point;
            let after = out.nodes[(i + 1) % n].point;
            if node.point.y == 0.0 {
                assert!(before.x == node.point.x && after.x == node.point.x, "{node:?} {before:?} {after:?}");
            } else {
                assert!(before.y == node.point.y && after.y == node.point.y, "{node:?} {before:?} {after:?}");
            }
        }
        let bez = out.to_bez().unwrap();
        let d = coverage_difference(&[circle.to_bez().unwrap()], &[bez]).unwrap();
        assert!(d.within(0.5, 0.005), "{d:?}");
        // A second run adds nothing.
        assert_eq!(add_extremes(&out, None, ExtremesOptions { force: false, grid: 1.0, min_segment: None }).unwrap(), out);
    }

    #[test]
    fn extremes_of_a_quadratic_spline_keep_every_node() {
        // A round shape as one spline of eight off-curve nodes at 22.5°, 67.5° and so on, with its
        // on-curve node at 0° and its implied points at 45°, 90° and so on, moved round by 10° so
        // that no extreme is at an implied point.
        let at = |deg: f64, r: f64| Point::new(r * deg.to_radians().cos(), r * deg.to_radians().sin());
        let handle = 200.0 / 22.5f64.to_radians().cos();
        let mut nodes = vec![Node { smooth: true, ..Node::new(at(10.0, 200.0), NodeKind::QCurve) }];
        nodes.extend((0..8).map(|i| Node::off(at(32.5 + 45.0 * f64::from(i), handle))));
        let c = Contour::new(true, nodes);
        let out = add_extremes(&c, None, ExtremesOptions { force: false, grid: 1.0, min_segment: None }).unwrap();
        // The start, seven implied points and four extremes, each with one off-curve node before it.
        let on: Vec<Point> = out.nodes.iter().filter(|n| n.on_curve()).map(|n| n.point).collect();
        assert_eq!((on.len(), out.nodes.len()), (12, 24), "{:?}", out.nodes);
        let d = coverage_difference(&[c.to_bez().unwrap()], &[out.to_bez().unwrap()]).unwrap();
        assert!(d.within(0.6, 0.01), "{d:?}");
        // The handles beside each extreme, and only those, are in line with it.
        let n = out.nodes.len();
        for p in [Point::new(200.0, 0.0), Point::new(0.0, 200.0), Point::new(-200.0, 0.0), Point::new(0.0, -200.0)] {
            let i = out.nodes.iter().position(|q| q.on_curve() && q.point.distance(p) <= 3.0).unwrap_or_else(|| panic!("none near {p:?}: {on:?}"));
            let (q, before, after) = (out.nodes[i].point, out.nodes[(i + n - 1) % n].point, out.nodes[(i + 1) % n].point);
            if p.y == 0.0 {
                assert!(before.x == q.x && after.x == q.x, "{before:?} {q:?} {after:?}");
            } else {
                assert!(before.y == q.y && after.y == q.y, "{before:?} {q:?} {after:?}");
            }
        }
    }

    #[test]
    fn short_segments_are_skipped_unless_forced() {
        // The curve's top lies within 3 units of its end node: Add Extremes leaves it, Force adds it.
        let path = BezPath::from_svg("M0,0 C0,60 97,102 99,100 L99,0 Z").unwrap();
        let c = contours_from_bez(&path).remove(0);
        let added = add_extremes(&c, None, ExtremesOptions { force: false, grid: 1.0, min_segment: None }).unwrap();
        assert_eq!(added.nodes.iter().filter(|n| n.on_curve()).count(), 3);
        let forced = add_extremes(&c, None, ExtremesOptions { force: true, grid: 0.0, min_segment: None }).unwrap();
        assert_eq!(forced.nodes.iter().filter(|n| n.on_curve()).count(), 4);
        // Less than five units from the end of a 344-unit curve is short; a circle of radius 9 cut at its
        // diagonals gets its extremes, seven units from their neighbours.
        let long = BezPath::from_svg("M0,0 C0,150 270,208 280,200 L280,0 Z").unwrap();
        let c = contours_from_bez(&long).remove(0);
        assert_eq!(add_extremes(&c, None, ExtremesOptions { force: false, grid: 1.0, min_segment: None }).unwrap(), c);
        // A threshold of its own replaces the rule.
        let near = add_extremes(&c, None, ExtremesOptions { force: false, grid: 1.0, min_segment: Some(1.0) }).unwrap();
        assert!(near.nodes.len() > c.nodes.len());
        assert_eq!(add_extremes(&c, None, ExtremesOptions { force: false, grid: 1.0, min_segment: Some(500.0) }).unwrap(), c);
        let mut small = rotated_circle();
        for n in &mut small.nodes {
            n.point = (n.point.to_vec2() * 0.09).to_point();
        }
        let added = add_extremes(&small, None, ExtremesOptions { force: false, grid: 0.0, min_segment: None }).unwrap();
        assert_eq!(added.nodes.iter().filter(|n| n.on_curve()).count(), 8);
    }

    /// An ellipse-like arch whose right half is cut a little before its top, so the node nearest the
    /// top is off it: (0,0) up to a top at (100, 100) and down to (200, 0).
    fn arch_cut_at(t: f64) -> Contour {
        let left = CubicBez::new(Point::new(0.0, 0.0), Point::new(0.0, 55.0), Point::new(45.0, 100.0), Point::new(100.0, 100.0));
        let right = CubicBez::new(Point::new(100.0, 100.0), Point::new(155.0, 100.0), Point::new(200.0, 55.0), Point::new(200.0, 0.0));
        let (short, rest) = (right.subsegment(0.0..t), right.subsegment(t..1.0));
        // The left curve and the first bit of the right one as one curve.
        let mut points = vec![left.p0];
        points.extend((1..=24).map(|i| left.eval(i as f64 / 24.0)));
        points.extend((1..=4).map(|i| short.eval(i as f64 / 4.0)));
        let long = fit(&points, Vec2::new(0.0, 1.0), (short.p3 - short.p2).normalize()).unwrap();
        let mut path = BezPath::new();
        path.move_to(long.p0);
        path.curve_to(long.p1, long.p2, long.p3);
        path.curve_to(rest.p1, rest.p2, rest.p3);
        path.close_path();
        contours_from_bez(&path).remove(0)
    }

    #[test]
    fn a_node_just_off_an_extreme_moves_onto_it() {
        let arch = arch_cut_at(0.01);
        let off = arch.nodes.iter().find(|n| n.on_curve() && n.point.x > 50.0 && n.point.x < 150.0).unwrap().point;
        assert!(off.x > 101.0 && off.x < 103.0, "{off:?}");
        let out = add_extremes(&arch, None, ExtremesOptions { force: false, grid: 1.0, min_segment: None }).unwrap();
        assert_eq!(out.nodes.len(), arch.nodes.len(), "{out:?}");
        let at = out.nodes.iter().position(|n| n.on_curve() && n.point == Point::new(100.0, 100.0)).unwrap_or_else(|| panic!("{out:?}"));
        assert!(out.nodes[at].smooth);
        assert_eq!((out.nodes[at - 1].point.y, out.nodes[at + 1].point.y), (100.0, 100.0));
        let d = coverage_difference(&[arch.to_bez().unwrap()], &[out.to_bez().unwrap()]).unwrap();
        assert!(d.within(0.6, 0.005), "{d:?}");
        // A second run changes nothing.
        assert_eq!(add_extremes(&out, None, ExtremesOptions { force: false, grid: 1.0, min_segment: None }).unwrap(), out);
        // A node further off than 2 units stays, and the extreme gets a node of its own.
        let far = arch_cut_at(0.1);
        let out = add_extremes(&far, None, ExtremesOptions { force: false, grid: 1.0, min_segment: None }).unwrap();
        assert_eq!(out.nodes.len(), far.nodes.len() + 3, "{out:?}");
    }

    #[test]
    fn a_handle_slightly_off_horizontal_is_levelled() {
        // The handle into (100, 100) leans 1° above horizontal, so the curve's top lies just
        // before the node, a corner where a straight segment leaves. The handle is levelled instead
        // of a point being forced in next to the node; the extreme on the right side is added.
        let path = BezPath::from_svg("M0,0 L100,0 C150,0 150,100 100,100 L0,100 Z").unwrap();
        let mut c = contours_from_bez(&path).remove(0);
        // Nodes: (0,0) (100,0) handle handle (100,100) (0,100).
        c.nodes[3].point.y = 100.0 + 1f64.to_radians().tan() * 50.0;
        let out = add_extremes(&c, None, ExtremesOptions { force: true, grid: 1.0, min_segment: None }).unwrap();
        let top = out.nodes.iter().position(|n| n.on_curve() && n.point == Point::new(100.0, 100.0)).unwrap();
        assert_eq!(out.nodes[top - 1].point.y, 100.0);
        assert_eq!(out.nodes.iter().filter(|n| n.on_curve()).count(), 5);
    }
}
