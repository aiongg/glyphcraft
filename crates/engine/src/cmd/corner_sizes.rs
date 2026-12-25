//! How large a corner can be cut, and the size of one that nothing is noted of.
//!
//! An outline stores points and not how they came about. A corner without a record ([`super::corner_made`]) that is round or
//! open still has a size when making it sharp and cutting it again with that size gives the same outline: [`geometric`]
//! tries that. An ink trap has none so, since it turns the lines beside it. The curves of a bowl meet as well when they go on,
//! close to the bowl itself and at a flat angle: they are no corner, since a rounding turns by what its corner turned by.

use std::f64::consts::PI;

use glyphcraft_geom::{CubicBez, ParamCurve, ParamCurveDeriv, Point, Vec2};
use glyphcraft_model::{Node, NodeKind, Path};
use glyphcraft_pathops as po;
use po::corner_helpers::replace_with_corner;
use po::filters::Context;
use po::filters::round_corners::{CornerFit, corner_fit, round_corners};
use po::{find_open_corners, round_to_grid};

use super::corner_helpers::{to_contour, to_path};
use super::corner_made::{Sharp, merged};

/// Most points of a path whose corners are measured: a window asks at each pass.
pub(super) const MAX_POINTS: usize = 1_000;
/// How far, in steps of the grid, a point may be from where the cut puts it. The corner that is found again and the points
/// of the cut are each rounded to the grid.
const SAME: f64 = 2.0;
/// Most steps to the place where the two curves beside a rounding meet.
const MOST_STEPS: usize = 30;
/// How far past its end a curve beside a rounding goes at most, as a part of what is left of it: a rounding takes at most
/// about half of a curve.
const FARTHEST: f64 = 2.0;
/// The least part of the turn of a rounding that its corner had. The rest is what the curves beside it turned by where they
/// were cut; in a bowl nearly all is.
const LEAST_TURN: f64 = 0.5;

/// A corner found by its shape alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Geometric {
    /// A rounding, else an open corner or a loop.
    pub(super) round: bool,
    /// The first and the last on-curve node of it.
    pub(super) start: usize,
    pub(super) end: usize,
    /// `None` for an open corner whose sides go past it by different lengths.
    pub(super) size: Option<f64>,
    /// The largest size that changes something, where the kind has one.
    pub(super) largest: Option<f64>,
}

fn fit(path: &Path, node: usize) -> Option<CornerFit> {
    if path.nodes.len() > MAX_POINTS {
        return None;
    }
    corner_fit(&to_contour(path), node)
}

/// The radius from which on a rounding of the corner `node` grows no more: it has half of a segment beside it.
pub fn largest_radius(path: &Path, node: usize) -> Option<f64> {
    fit(path, node).map(|fit| fit.radius(fit.room))
}

/// The width of the ink trap in the corner `node` that takes half of a segment beside it.
pub fn largest_ink_trap(path: &Path, node: usize) -> Option<f64> {
    // Its two nodes stand half the width from the corner, across the bisector.
    fit(path, node).map(|fit| 2.0 * fit.room * fit.slope.hypot(1.0) / fit.slope).filter(|width| width.is_finite())
}

/// The rounding, or the open corner, that the on-curve node `node` ends.
pub(super) fn geometric(path: &Path, node: usize, step: f64) -> Option<Geometric> {
    let smooth = |n: usize| path.nodes.get(n).is_some_and(|n| n.smooth);
    let segs = path.segments();
    let mut beside = segs.iter().filter(|seg| seg.start == node || seg.end == node);
    if smooth(node) {
        return beside
            .filter(|seg| !seg.is_line() && smooth(seg.start) && smooth(seg.end))
            .find_map(|seg| earlier_round(path, seg.start, seg.end, step));
    }
    let short = find_open_corners(path.closed, &segs).iter().filter_map(|c| segs.get(c.mid)).map(|seg| (seg.start, seg.end)).collect::<Vec<_>>();
    let (start, end) = beside.find(|seg| short.contains(&(seg.start, seg.end))).map(|seg| (seg.start, seg.end))?;
    Some(Geometric { round: false, start, end, size: open_size(path, start, end, step), largest: None })
}

/// `path` with the rounding, or the open corner, from `start` to `end` sharp.
pub(super) fn sharp(path: &Path, round: bool, start: usize, end: usize, step: f64) -> Option<Sharp> {
    if round && let Some((before, after)) = curves_beside(path, start, end) {
        return meeting(path, (start, end), (before, after), step);
    }
    let now = to_contour(path);
    let (contour, node) = if round {
        let sharp = replace_with_corner(&now, Some(end), step).ok()?;
        let [node] = *sharp.nodes.as_slice() else { return None };
        (sharp.contour, node)
    } else {
        let (sharp, pairs) = po::reconnect_nodes_paired(std::slice::from_ref(&now), &[(0, start), (0, end)], step).ok()?;
        let ([contour], [(0, node)], [pair]) = (sharp.contours.as_slice(), sharp.selection.as_slice(), pairs.as_slice()) else { return None };
        if !pair.corner {
            return None;
        }
        (contour.clone(), *node)
    };
    let mut moved = vec![None; path.nodes.len()];
    for (n, tag) in contour.nodes.iter().enumerate().filter_map(|(n, now)| Some((n, now.tag?))) {
        if let Some(moved) = moved.get_mut(tag).filter(|moved| moved.is_none() && ![start, end].contains(&tag)) {
            *moved = Some(n);
        }
    }
    Some(Sharp { path: to_path(&contour, path), node, moved })
}

fn earlier_round(path: &Path, start: usize, end: usize, step: f64) -> Option<Geometric> {
    let (from, to) = (path.nodes.get(start)?.point(), path.nodes.get(end)?.point());
    let sharp = sharp(path, true, start, end, step)?;
    let contour = to_contour(&sharp.path);
    let corner = sharp.path.nodes.get(sharp.node)?.point();
    let fit = corner_fit(&contour, sharp.node)?;
    if PI - 2.0 * fit.slope.atan() < LEAST_TURN * sweep(path, start, end)? {
        return None;
    }
    let radius = fit.radius((corner.distance(from) + corner.distance(to)) / 2.0);
    let selection = [(0, sharp.node)];
    let cx = Context { grid: step, selection: &selection, ..Context::default() };
    let again = |size: f64| round_corners(std::slice::from_ref(&contour), size, false, &cx).ok()?.pop();
    let size = sized(radius, &to_contour(path), step, again)?;
    Some(Geometric { round: true, start, end, size: Some(size), largest: Some(fit.radius(fit.room)) })
}

/// The angle that the curve from `start` to `end` turns by; 0 where a handle lies on its node.
fn sweep(path: &Path, start: usize, end: usize) -> Option<f64> {
    let segs = path.segments();
    let handles = &segs.iter().find(|seg| seg.start == start && seg.end == end)?.handles;
    let point = |n: usize| path.nodes.get(n).map(Node::point);
    let (from, to) = (point(*handles.first()?)? - point(start)?, point(end)? - point(*handles.last()?)?);
    Some(from.cross(to).abs().atan2(from.dot(to)))
}

/// How far both sides of the open corner go past it.
fn open_size(path: &Path, start: usize, end: usize, step: f64) -> Option<f64> {
    let (from, to) = (path.nodes.get(start)?.point(), path.nodes.get(end)?.point());
    let sharp = sharp(path, false, start, end, step)?;
    let contour = to_contour(&sharp.path);
    let corner = sharp.path.nodes.get(sharp.node)?.point();
    let reach = (corner.distance(from) + corner.distance(to)) / 2.0;
    let again = |size: f64| po::open_corners(&contour, &[sharp.node], Vec2::new(size, size), step).ok().map(|opened| opened.contour);
    sized(reach, &to_contour(path), step, again)
}

/// A curve or a line beside a rounding, with the nodes of its handles.
struct Beside {
    curve: CubicBez,
    handles: Option<[usize; 2]>,
}

/// What comes before the rounding from `start` to `end`, and what comes after it, when one of them is a curve.
fn curves_beside(path: &Path, start: usize, end: usize) -> Option<(Beside, Beside)> {
    let segs = path.segments();
    let point = |n: usize| path.nodes.get(n).map(Node::point);
    let beside = |from: usize, to: usize, handles: &[usize]| {
        let (a, d) = (point(from)?, point(to)?);
        match (handles, path.nodes.get(to)?.kind) {
            ([], _) => Some(Beside { curve: CubicBez::new(a, a.lerp(d, 1.0 / 3.0), a.lerp(d, 2.0 / 3.0), d), handles: None }),
            ([b, c], NodeKind::Curve) => Some(Beside { curve: CubicBez::new(a, point(*b)?, point(*c)?, d), handles: Some([*b, *c]) }),
            _ => None,
        }
    };
    let before = segs.iter().find(|seg| seg.end == start).and_then(|seg| beside(seg.start, seg.end, &seg.handles))?;
    let after = segs.iter().find(|seg| seg.start == end).and_then(|seg| beside(seg.start, seg.end, &seg.handles))?;
    // One curve on both sides of the only corner of a path can't go on at both ends.
    let apart = segs.len() > 2;
    (apart && (before.handles.is_some() || after.handles.is_some())).then_some((before, after))
}

/// `path` with the rounding between `start` and `end` replaced by the place where what comes before it and what comes after
/// it meet as they go on.
fn meeting(path: &Path, (start, end): (usize, usize), (before, after): (Beside, Beside), step: f64) -> Option<Sharp> {
    let (a, b) = (before.curve, after.curve);
    let (da, db) = (a.deriv(), b.deriv());
    let (mut s, mut t) = (1.0_f64, 0.0_f64);
    for _ in 0..MOST_STEPS {
        let gap = b.eval(t) - a.eval(s);
        if gap.hypot() < 1e-6 {
            break;
        }
        let (u, v) = (da.eval(s).to_vec2(), db.eval(t).to_vec2());
        let cross = u.cross(v);
        if cross.abs() < 1e-9 {
            return None;
        }
        s += gap.cross(v) / cross;
        t += gap.cross(u) / cross;
        if !((1.0 - 1e-6)..=(1.0 + FARTHEST)).contains(&s) || !(-FARTHEST..=1e-6).contains(&t) {
            return None;
        }
    }
    let corner: Point = a.eval(s);
    if b.eval(t).distance(corner) > 1e-3 {
        return None;
    }
    let (a, b) = (a.subsegment(0.0..s), b.subsegment(t..1.0));
    let mut handles = Vec::new();
    for (curve, own) in [(a, before.handles), (b, after.handles)] {
        if let Some([first, second]) = own {
            handles.extend([(first, round_to_grid(curve.p1, step)), (second, round_to_grid(curve.p2, step))]);
        }
    }
    // The two handles of the arc and its end go.
    let count = path.segments().iter().find(|seg| seg.start == start && seg.end == end)?.handles.len().checked_add(2)?;
    merged(path, start, count, round_to_grid(corner, step), &handles)
}

/// `measured` as the size that `again` gives the outline `now` with, a whole number when one does.
fn sized(measured: f64, now: &po::Contour, step: f64, again: impl Fn(f64) -> Option<po::Contour>) -> Option<f64> {
    let near = SAME * step.max(1.0);
    [measured.round(), measured].into_iter().filter(|size| *size > 0.0).find(|size| again(*size).is_some_and(|cut| same(&cut, now, near)))
}

/// Whether two contours have the same nodes, in the same order, each no further than `near` from the other's.
fn same(a: &po::Contour, b: &po::Contour, near: f64) -> bool {
    a.closed == b.closed
        && a.nodes.len() == b.nodes.len()
        && a.nodes.iter().zip(&b.nodes).all(|(a, b)| a.kind == b.kind && a.point.distance(b.point) <= near)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn a_size_ends_with_half_of_the_shorter_side() {
        let corners = [(0.0, 0.0), (400.0, 0.0), (400.0, 300.0), (0.0, 300.0)];
        let sharp = Path::new(true, corners.iter().map(|(x, y)| Node::new(*x, *y, NodeKind::Line)).collect());
        assert!((largest_radius(&sharp, 2).unwrap() - 150.0).abs() < 1e-6);
        assert!((largest_ink_trap(&sharp, 2).unwrap() - 300.0 * 2.0_f64.sqrt()).abs() < 1e-6);
    }
}
