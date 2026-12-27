//! Simplify (`path.simplify`, docs/spec/03a › Simplify): the curves of a path drawn again with as few nodes as stay near
//! them.
//!
//! Corners, straight segments, the ends of an open path and the first node of a closed one stay as they are. What lies
//! between two of them, a *run* of curves that go smoothly into one another, is fitted anew, and keeps the directions in
//! which it leaves and arrives. A run that would not lose a node stays as it was, so a second run changes little or nothing.

use glyphcraft_geom::fit::FIT_ACCURACY;
use glyphcraft_geom::{BezPath, CubicBez};
use kurbo::simplify::{SimplifyOptions, simplify_bezpath};

use crate::PathOpError;
use crate::boolean::SMOOTH_MAX_DEGREES;
use crate::contour::{Contour, Node, NodeKind, Piece, RNode, Ring, angle_degrees, round_to_grid};
use crate::quadratic::{QUADRATIC_TOLERANCE, contours_quadratic, make_quadratic};

/// The most a path may move, in units.
pub const MAX_SIMPLIFY: f64 = 100.0;
/// A node that is marked smooth counts as smooth up to this angle, in degrees: the grid turns short handles.
pub(crate) const MARKED_SMOOTH_DEGREES: f64 = 15.0;
/// The tangent of the largest angle the fit passes over inside a run (over [`MARKED_SMOOTH_DEGREES`]).
const FIT_ANGLE: f64 = 0.3;
/// Where a handle that lies on its node is put for the fit, as a share of the way to the next point: a curve without one has
/// no direction there.
const LIFT: f64 = 1e-3;

/// `contour` with fewer nodes, within about `tolerance` units of it. New points are rounded to multiples of `grid` units
/// (0: not rounded). A contour with quadratic curves keeps them.
pub fn simplify(contour: &Contour, tolerance: f64, grid: f64) -> Result<Contour, PathOpError> {
    simplify_from_angle(contour, tolerance, grid, None)
}

/// From which angle a corner stays, when the caller says it.
#[derive(Debug, Clone, Copy)]
pub struct Corners {
    /// A node where the outline turns by less than this, up to [`MAX_CORNER_DEGREES`], is passed over.
    pub degrees: f64,
    /// A straight piece up to this long is a piece of a curve, and is drawn again with the curves beside it.
    pub short: f64,
}

/// The largest angle [`Corners::degrees`] may name.
pub const MAX_CORNER_DEGREES: f64 = 60.0;

/// [`simplify`] with the angle from which a corner stays. With `corners`, chains of short straight pieces become curves.
pub fn simplify_from_angle(contour: &Contour, tolerance: f64, grid: f64, corners: Option<Corners>) -> Result<Contour, PathOpError> {
    if !(tolerance > 0.0 && tolerance <= MAX_SIMPLIFY) {
        return Err(PathOpError::Invalid(format!("the tolerance must be more than 0 and at most {MAX_SIMPLIFY}, got {tolerance}")));
    }
    let ring = Ring::from_contour(contour)?;
    let Some(out) = redraw_from(&ring, tolerance, grid, &[], corners) else { return Ok(contour.clone()) };
    let out = out.to_contour();
    if contours_quadratic(std::slice::from_ref(contour)) == Some(true) {
        let quadratic = make_quadratic(vec![out], QUADRATIC_TOLERANCE, grid)?;
        return quadratic.into_iter().next().ok_or_else(|| PathOpError::Malformed("a path was lost".into()));
    }
    Ok(out)
}

/// `ring` with its runs of curves fitted anew, or `None` when it would lose no node. The nodes marked in `keep` stay too;
/// a node without an entry there isn't marked.
pub(crate) fn redraw(ring: &Ring, tolerance: f64, grid: f64, keep: &[bool]) -> Option<Ring> {
    redraw_from(ring, tolerance, grid, keep, None)
}

fn redraw_from(ring: &Ring, tolerance: f64, grid: f64, keep: &[bool], corners: Option<Corners>) -> Option<Ring> {
    let first = ring.nodes.first()?;
    let tolerance = tolerance.clamp(*FIT_ACCURACY.start(), *FIT_ACCURACY.end());
    let (mut nodes, mut run) = (vec![first.clone()], Vec::new());
    let mut changed = false;
    // Segment `j` ends at node `j`; in a closed ring the one that ends at the first node comes last.
    let order = (1..ring.len()).chain(ring.closed.then_some(0));
    for j in order {
        let Some(node) = ring.nodes.get(j) else { continue };
        if !in_curve(ring, j, corners) {
            changed |= draw_again(ring, &mut run, &mut nodes, tolerance, grid, corners);
            nodes.push(node.clone());
            continue;
        }
        run.push(j);
        if keep.get(j).copied().unwrap_or(false) || stays(ring, j, corners) {
            changed |= draw_again(ring, &mut run, &mut nodes, tolerance, grid, corners);
        }
    }
    changed |= draw_again(ring, &mut run, &mut nodes, tolerance, grid, corners);
    if !changed {
        return None;
    }
    if ring.closed
        && let Some(last) = nodes.pop()
        && let Some(first) = nodes.first_mut()
    {
        *first = last;
    }
    Some(Ring { closed: ring.closed, nodes })
}

/// Whether the segment that ends at node `j` is drawn again: a curve, or with `corners` a short straight piece.
fn in_curve(ring: &Ring, j: usize, corners: Option<Corners>) -> bool {
    ring.seg(j).is_some_and(|s| {
        s.is_curve() || corners.is_some_and(|c| s.pieces().into_iter().all(|p| matches!(p, Piece::Line(a, b) if a.distance(b) <= c.short)))
    })
}

/// Whether node `j`, at the end of a curve, ends a run.
fn stays(ring: &Ring, j: usize, corners: Option<Corners>) -> bool {
    let Some(next) = ring.next(j) else { return true };
    let marked = if ring.nodes.get(j).is_some_and(|r| r.node.smooth) { MARKED_SMOOTH_DEGREES } else { SMOOTH_MAX_DEGREES };
    // With the caller's angle the directions alone decide: two short straight pieces may be one curve.
    let smooth = match corners {
        Some(c) => ring.tangent_in(j).zip(ring.tangent_out(j)).is_some_and(|(a, b)| angle_degrees(a, b) <= c.degrees),
        None => ring.looks_smooth(j, marked).unwrap_or(false),
    };
    j == 0 || !in_curve(ring, next, corners) || !smooth
}

/// Appends the segments that end at the nodes `run` to `nodes`, drawn with fewer curves where that is possible, and empties
/// `run`. Whether there are fewer.
fn draw_again(ring: &Ring, run: &mut Vec<usize>, nodes: &mut Vec<RNode>, tolerance: f64, grid: f64, corners: Option<Corners>) -> bool {
    let ends = std::mem::take(run);
    let fitted = if ends.len() > 1 { fit(ring, &ends, tolerance, corners) } else { Vec::new() };
    let Some(end) = ends.last().and_then(|j| ring.nodes.get(*j)).filter(|_| !fitted.is_empty() && fitted.len() < ends.len()) else {
        nodes.extend(ends.iter().filter_map(|j| ring.nodes.get(*j)).cloned());
        return false;
    };
    let count = fitted.len();
    for (i, c) in fitted.into_iter().enumerate() {
        let mut node = if i + 1 == count { end.node } else { Node::new(round_to_grid(c.p3, grid), NodeKind::Curve) };
        node.kind = NodeKind::Curve;
        node.smooth |= i + 1 < count;
        nodes.push(RNode::new(node, vec![Node::off(round_to_grid(c.p1, grid)), Node::off(round_to_grid(c.p2, grid))]));
    }
    true
}

/// The segments that end at the nodes `ends`, one after the other, as cubic curves within `tolerance` of them.
fn fit(ring: &Ring, ends: &[usize], tolerance: f64, corners: Option<Corners>) -> Vec<CubicBez> {
    let mut path = BezPath::new();
    for piece in ends.iter().filter_map(|j| ring.seg(*j)).flat_map(|s| s.pieces()) {
        if path.is_empty() {
            path.move_to(piece.start());
        }
        match piece {
            // The fit passes a `line_to` through as it is, so a straight piece goes in as the curve it also is.
            Piece::Line(a, b) => path.curve_to(a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b),
            Piece::Quad(q) => path.quad_to(q.p1, q.p2),
            Piece::Cubic(c) => {
                let c = with_handles(c);
                path.curve_to(c.p1, c.p2, c.p3);
            }
        }
    }
    let angle = corners.map_or(FIT_ANGLE, |c| c.degrees.clamp(0.0, MAX_CORNER_DEGREES).to_radians().tan().max(FIT_ANGLE));
    let fitted = simplify_bezpath(path, tolerance, &SimplifyOptions::default().angle_thresh(angle));
    if !fitted.is_finite() {
        return Vec::new();
    }
    fitted.segments().map(|s| s.to_cubic()).collect()
}

/// `c` with a short handle where one lies on its node.
fn with_handles(mut c: CubicBez) -> CubicBez {
    if c.p1 == c.p0 {
        c.p1 = c.p0.lerp(if c.p2 == c.p0 { c.p3 } else { c.p2 }, LIFT);
    }
    if c.p2 == c.p3 {
        c.p2 = c.p3.lerp(if c.p1 == c.p3 { c.p0 } else { c.p1 }, LIFT);
    }
    c
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use glyphcraft_geom::{ParamCurve, ParamCurveNearest, Point};

    use super::*;
    use crate::contour::contours_from_bez;

    /// A wave of `count` curves from (0, 0) along the x axis, each 20 units wide, with all nodes marked smooth.
    fn wave(count: u32) -> Contour {
        let at = |x: f64| Point::new(x, 80.0 * (x / 90.0).sin());
        let slope = |x: f64| 80.0 / 90.0 * (x / 90.0).cos();
        let mut path = BezPath::new();
        path.move_to(at(0.0));
        for i in 0..count {
            let (a, b) = (f64::from(i) * 20.0, f64::from(i + 1) * 20.0);
            let (p, q) = (at(a), at(b));
            path.curve_to((a + 20.0 / 3.0, p.y + slope(a) * 20.0 / 3.0), (b - 20.0 / 3.0, q.y - slope(b) * 20.0 / 3.0), (q.x, q.y));
        }
        let mut c = contours_from_bez(&path).remove(0);
        c.nodes.iter_mut().filter(|n| n.on_curve()).for_each(|n| n.smooth = true);
        c
    }

    fn on_curve(c: &Contour) -> Vec<Point> {
        c.nodes.iter().filter(|n| n.on_curve()).map(|n| n.point).collect()
    }

    #[test]
    fn a_line_gets_fewer_nodes_and_stays_near_what_it_was() {
        let line = wave(40);
        let near = simplify(&line, 1.0, 1.0).unwrap();
        let calm = simplify(&line, 20.0, 1.0).unwrap();
        let count = |c: &Contour| on_curve(c).len();
        assert!(count(&near) < count(&line) / 2 && count(&calm) <= count(&near), "{} of {}, {}", count(&near), count(&line), count(&calm));
        let (was, is) = (line.to_bez().unwrap(), near.to_bez().unwrap());
        for p in was.segments().map(|s| s.eval(0.5)) {
            let off = is.segments().map(|s| s.nearest(p, 1e-3).distance_sq).fold(f64::INFINITY, f64::min).sqrt();
            assert!(off < 2.5, "{p:?} is {off} units off");
        }
        assert_eq!((on_curve(&near)[0], *on_curve(&near).last().unwrap()), (on_curve(&line)[0], *on_curve(&line).last().unwrap()));
        assert!(simplify(&line, 0.0, 1.0).is_err() && simplify(&line, f64::NAN, 1.0).is_err());
    }

    #[test]
    fn corners_and_straight_segments_stay() {
        // A stem whose top is an arch of four curves, and a letter of lines alone.
        let arch = "M0,0 L100,0 L100,300 C100,314 94,327 85,335 C76,344 64,350 50,350 C36,350 24,344 15,335 C6,327 0,314 0,300 Z";
        let mut c = contours_from_bez(&BezPath::from_svg(arch).unwrap()).remove(0).tagged();
        c.nodes.iter_mut().filter(|n| n.on_curve() && n.point.y >= 300.0).for_each(|n| n.smooth = true);
        let out = simplify(&c, 5.0, 1.0).unwrap();
        let points = on_curve(&out);
        assert!(points.len() < on_curve(&c).len(), "{points:?}");
        for p in [(0.0, 0.0), (100.0, 0.0), (100.0, 300.0), (0.0, 300.0)] {
            assert!(points.contains(&Point::from(p)), "{p:?} is not among {points:?}");
        }
        assert_eq!((out.closed, points[0]), (true, Point::ZERO));
        let block = contours_from_bez(&BezPath::from_svg("M0,0 L100,0 L100,50 L50,51 L0,50 Z").unwrap()).remove(0);
        assert_eq!(simplify(&block, 50.0, 1.0).unwrap(), block);
    }

    #[test]
    fn with_an_angle_a_ring_of_short_straight_pieces_becomes_curves() {
        let mut ring = BezPath::new();
        ring.move_to((200.0, 0.0));
        for i in 1..40 {
            let a = f64::from(i) * std::f64::consts::TAU / 40.0;
            ring.line_to((200.0 * a.cos(), 200.0 * a.sin()));
        }
        ring.close_path();
        let ring = contours_from_bez(&ring).remove(0);
        assert_eq!(simplify(&ring, 2.0, 1.0).unwrap(), ring);
        let out = simplify_from_angle(&ring, 2.0, 1.0, Some(Corners { degrees: 30.0, short: 50.0 })).unwrap();
        assert!(on_curve(&out).len() <= 8, "{:?}", on_curve(&out));
        // Pieces longer than the named length are straight sides and stay.
        let kept = simplify_from_angle(&ring, 2.0, 1.0, Some(Corners { degrees: 30.0, short: 10.0 })).unwrap();
        assert_eq!(kept, ring);
    }
}
