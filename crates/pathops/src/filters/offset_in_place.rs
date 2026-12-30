//! Offset Curve with Keep Compatible: every node and handle moves, none is added or taken out.
//!
//! - A node goes to where the offset lines of its two segments meet; the handles keep the direction of the path there and get
//!   lengths fitted to the true offset. Parts of a curve that turn tighter than the pen, where the offset runs backwards, do
//!   not count for the fit.
//! - Where a stroke is too thin for a negative offset, its edges move by less ([`super::offset_shares`]).
//! - An edge inside the ink of another path, such as the end of a bar in a stem, is no edge of the letter: it goes with its ends,
//!   and those go square to the visible edge beside them. The end of a stroke goes back as a whole where the ink around it, which
//!   gets thinner, would no longer cover it ([`carry`]).
//! - Where the moved edges on both sides of a piece cross, the piece is swallowed: a loop of the outline that lies nearer to the
//!   drawing than the pen reaches. Its nodes and handles go onto the crossing ([`swallow`]). This is how offset curves are
//!   trimmed elsewhere, but for the nodes that stay.
//!
//! A node has to stay at the same place of the outline in every master. So each place is a continuous function of the drawing, and
//! the one thing that is decided, which edges lie inside other ink, is decided for all masters together ([`covered_edges`]).

use std::collections::HashSet;

use glyphcraft_geom::crossings::{SegmentCrossing, segment_crossing_pairs_within};
use glyphcraft_geom::{Affine, CubicBez, ParamCurve, Piece as Measured, Point, Rect, Vec2, crossings};

use super::offset_shares::{ALL, Hit, Ink, MOST_MEASURED, NEAR, Share, comes_nearer, is_smooth, share_at, shares};
use super::round_corners::fill_sides;
use crate::PathOpError;
use crate::contour::{Contour, Node, NodeKind, Piece, RNode, Ring, Seg, round_to_grid};
use crate::stroker::{JOIN_EPSILON, MITER_LIMIT, fit_offsets, fit_points, intersect, offset_at, offset_dir, reach, tangent, unit};

/// How deep an edge stays inside the other path, at least, where it was as deep before.
const DEPTH: f64 = 4.0;
/// Most box tests and curve comparisons for the crossings of one layer.
const CROSSING_WORK: usize = 5_000_000;
/// Most distances measured to tell the swallowed loops of one layer.
const DISTANCE_WORK: usize = 5_000_000;
/// Most loops of one contour that are swallowed one after the other.
const MOST_LOOPS: usize = 256;
/// A loop is swallowed when most of it lies nearer to the drawing than this part of the way its edges moved, and none of it farther
/// than [`SWALLOWED_MOST`]. The edges of a counter or a gap that closes lie at the full reach, but for the error of the fit, which a
/// long loop must be clear of ([`CLEARLY`]).
const SWALLOWED: f64 = 0.97;
const CLEARLY: f64 = 0.9;
const SWALLOWED_MOST: f64 = 1.03;
/// How far the fit of a curve can be off where the stroke is thin and the share changes.
const UNEVEN: f64 = 0.3;
/// How much of a loop has to lie that near.
const MOST: f64 = 0.8;
/// A loop this small, in reaches of the pen, is swallowed too: the fit of the curves is no better.
const TINY: f64 = 0.3;
/// From this size on, in reaches of the pen, a loop is long.
const LONG: f64 = 3.0;
/// The most of the length of a ring that a loop can have: what is swallowed is a piece of an outline.
const LARGEST: f64 = 0.5;

/// How a segment moves.
#[derive(Clone, Copy, Debug)]
enum Move {
    /// By a share of the offset, which can differ along it.
    Edge(Share),
    /// With its ends, which move by these vectors.
    Carried(Vec2, Vec2),
}

impl Move {
    fn share(&self, t: f64) -> f64 {
        match self {
            Move::Edge(share) => share_at(share, t).0,
            Move::Carried(..) => 0.0,
        }
    }

    fn at(&self, c: &CubicBez, t: f64, pen: Vec2, k: f64) -> Option<Point> {
        match self {
            Move::Edge(share) => offset_at(c, t, pen, k * share_at(share, t).0),
            Move::Carried(from, to) => Some(c.eval(t) + from.lerp(*to, t)),
        }
    }

    /// The unit direction of the moved curve at `t`.
    fn dir(&self, c: &CubicBez, t: f64, pen: Vec2, k: f64) -> Option<Vec2> {
        let Move::Edge(share) = self else { return tangent(c, t) };
        let (share, change) = share_at(share, t);
        let dir = offset_dir(c, t, pen, k * share)?;
        if change == 0.0 {
            return Some(dir);
        }
        let length = c.p0.distance(c.p1) + c.p1.distance(c.p2) + c.p2.distance(c.p3);
        unit(dir * length.max(JOIN_EPSILON) + reach(tangent(c, t)?, pen, k * change))
    }

    /// Whether the moved curve goes the way of the drawing at `t`.
    fn forward(&self, c: &CubicBez, t: f64, pen: Vec2, k: f64) -> bool {
        tangent(c, t).zip(offset_dir(c, t, pen, k * self.share(t))).is_some_and(|(a, b)| a.dot(b) > 0.0)
    }
}

/// `covered`: the edges inside other ink, as [`covered_edges`] gives them for all masters; `None` for those of this drawing.
pub(super) fn in_place(
    contours: &[Contour],
    rings: &[Ring],
    pen: Vec2,
    grid: f64,
    covered: Option<&[(usize, usize)]>,
) -> Result<Vec<Contour>, PathOpError> {
    let sides = fill_sides(contours, rings)?;
    let covered: Vec<Vec<bool>> = match covered {
        Some(edges) => {
            let edges: HashSet<_> = edges.iter().copied().collect();
            let is = |i: usize, node: &RNode| node.src.is_some_and(|src| edges.contains(&(i, src)));
            rings.iter().enumerate().map(|(i, ring)| ring.nodes.iter().map(|node| ring.closed && is(i, node)).collect()).collect()
        }
        None => covered_in(rings, &sides),
    };
    let mut crossed = CROSSING_WORK;
    let shares = shares(rings, &sides, &covered, pen, &mut crossed);
    let ends = Ends { ink: Ink::of(rings, &sides), shares: &shares, pen };
    let mut distances = DISTANCE_WORK;
    let mut moved: Vec<Ring> = Vec::with_capacity(rings.len());
    for (i, ring) in rings.iter().enumerate() {
        // Outward is the side away from the fill; an open path moves to its right.
        let k = if ring.closed { -sides.get(i).copied().unwrap_or(0.0) } else { -1.0 };
        let (Some(shares), Some(covered)) = (shares.get(i), covered.get(i)) else { continue };
        if k == 0.0 || (ring.closed && covered.iter().all(|c| *c)) {
            moved.push(ring.clone());
            continue;
        }
        let (mut out, moves) = moved_by(ring, pen, k, shares, covered, Some(&ends), true);
        swallow(&mut out, ring, pen, (k, &moves), &mut crossed, &mut distances);
        moved.push(out);
    }
    let contours = contours
        .iter()
        .zip(&moved)
        .zip(rings)
        .map(|((contour, moved), ring)| if moved == ring { contour.clone() } else { on_grid(moved.to_contour(), grid) })
        .collect();
    Ok(contours)
}

fn on_grid(mut c: Contour, grid: f64) -> Contour {
    for n in &mut c.nodes {
        n.point = round_to_grid(n.point, grid);
    }
    c
}

// ── Moving nodes and handles ────────────────────────────────────────────────────────────────────

/// Side `k`'s offset of `ring` with the same nodes.
pub(super) fn moved_ring(ring: &Ring, pen: Vec2, k: f64, keep_tags: bool) -> Ring {
    moved_by(ring, pen, k, &vec![ALL; ring.len()], &vec![false; ring.len()], None, keep_tags).0
}

/// [`moved_ring`] with the share of each segment, and the segments that are `covered`: those go with their ends. Also gives how each
/// segment moves.
fn moved_by(ring: &Ring, pen: Vec2, k: f64, shares: &[Share], covered: &[bool], ends: Option<&Ends<'_>>, keep_tags: bool) -> (Ring, Vec<Move>) {
    let share = |j: usize| shares.get(j).copied().unwrap_or(ALL);
    let is_covered = |j: usize| covered.get(j).copied().unwrap_or(false);
    let mut places: Vec<Point> = (0..ring.len())
        .map(|j| {
            let at = |j: usize, t: f64| (!is_covered(j)).then(|| k * share_at(&share(j), t).0);
            moved_node(ring, j, pen, (at(j, 1.0), ring.next(j).and_then(|j| at(j, 0.0))))
        })
        .collect();
    if ring.closed {
        carry(ring, &mut places, covered, ends, k);
    }
    let by = |j: Option<usize>| j.and_then(|j| Some(*places.get(j)? - ring.nodes.get(j)?.node.point)).unwrap_or(Vec2::ZERO);
    let moves: Vec<Move> =
        (0..ring.len()).map(|j| if is_covered(j) { Move::Carried(by(ring.prev(j)), by(Some(j))) } else { Move::Edge(share(j)) }).collect();
    let directions: Vec<[Option<Vec2>; 2]> = (0..ring.len()).map(|j| directions(ring, j, pen, k, &moves)).collect();
    let tag = |n: &Node| Node { tag: if keep_tags { n.tag } else { None }, ..*n };
    let nodes = ring
        .nodes
        .iter()
        .zip(&moves)
        .enumerate()
        .map(|(j, (r, how))| {
            let to = places.get(j).copied().unwrap_or(r.node.point);
            let before = ring.prev(j);
            let from = before.and_then(|i| places.get(i).copied());
            let ctrl = match (ring.seg(j), from, how) {
                (Some(seg), Some(from), Move::Edge(_)) if seg.is_curve() => {
                    let leaves = before.and_then(|i| directions.get(i)).and_then(|d| d[1]);
                    moved_handles(&seg, [from, to], [leaves, directions.get(j).and_then(|d| d[0])], pen, k, how)
                }
                (_, _, Move::Carried(a, b)) => {
                    let last = r.ctrl.len().saturating_sub(1).max(1) as f64;
                    r.ctrl.iter().enumerate().map(|(i, n)| Node { point: n.point + a.lerp(*b, i as f64 / last), ..*n }).collect()
                }
                _ => r.ctrl.clone(),
            };
            RNode { node: tag(&Node { point: to, ..r.node }), ctrl: ctrl.iter().map(&tag).collect(), src: r.src, mark: false }
        })
        .collect();
    (Ring { closed: ring.closed, nodes }, moves)
}

/// Where node `j` goes, by the sides and shares of the edges at it. An edge inside other ink has none (`None`): the node goes square
/// to the other one.
fn moved_node(ring: &Ring, j: usize, pen: Vec2, (kin, kout): (Option<f64>, Option<f64>)) -> Point {
    let Some(p) = ring.nodes.get(j).map(|r| r.node.point) else { return Point::ZERO };
    match (ring.tangent_in(j).zip(kin), ring.tangent_out(j).zip(kout)) {
        (Some((a, kin)), Some((b, kout))) => {
            let (wa, wb) = (reach(a, pen, kin), reach(b, pen, kout));
            let (ae, bs) = (p + wa, p + wb);
            if ae.distance(bs) <= JOIN_EPSILON {
                return ae.midpoint(bs);
            }
            let limit = MITER_LIMIT * wa.hypot().max(wb.hypot());
            match intersect(ae, a, bs, b) {
                Some((m, _, _)) if m.distance(p) <= limit => m,
                Some((m, _, _)) => p + (m - p).normalize() * limit,
                None => ae.midpoint(bs),
            }
        }
        (Some((t, k)), None) | (None, Some((t, k))) => p + reach(t, pen, k),
        (None, None) => p,
    }
}

/// The directions in which the moved path arrives at node `j` and leaves it. They never turn round against the drawing, and a
/// smooth node stays smooth: with two distances the offsets of its two segments differ by their curvature.
fn directions(ring: &Ring, j: usize, pen: Vec2, k: f64, moves: &[Move]) -> [Option<Vec2>; 2] {
    let own = |seg: Option<usize>, t: f64, drawn: Option<Vec2>| -> Option<Vec2> {
        let drawn = drawn?;
        let cubic = seg.and_then(|j| ring.seg(j)).and_then(|s| as_cubic(&s));
        cubic.zip(seg.and_then(|j| moves.get(j))).and_then(|(c, how)| how.dir(&c, t, pen, k)).filter(|d| d.dot(drawn) > 0.5).or(Some(drawn))
    };
    let (a, b) = (ring.tangent_in(j), ring.tangent_out(j));
    let (arrives, leaves) = (own(Some(j), 1.0, a), own(ring.next(j), 0.0, b));
    let (Some(a), Some(b), Some(da), Some(db)) = (a, b, arrives, leaves) else { return [arrives, leaves] };
    if !is_smooth(a, b) {
        return [arrives, leaves];
    }
    let line = |j: Option<usize>| j.and_then(|j| ring.seg(j)).is_some_and(|s| !s.is_curve());
    let shared = if line(Some(j)) {
        da
    } else if line(ring.next(j)) {
        db
    } else {
        unit(da + db).unwrap_or(da)
    };
    [Some(shared), Some(shared)]
}

fn as_cubic(seg: &Seg<'_>) -> Option<CubicBez> {
    match (seg.kind, seg.ctrl) {
        (NodeKind::Curve, [c1, c2]) => Some(CubicBez::new(seg.from, c1.point, c2.point, seg.to)),
        _ => None,
    }
}

/// The handles of `seg` for its new ends, which it leaves and reaches in the directions given.
fn moved_handles(seg: &Seg<'_>, [from, to]: [Point; 2], [leaves, arrives]: [Option<Vec2>; 2], pen: Vec2, k: f64, how: &Move) -> Vec<Node> {
    if let (Some(c), [c1, c2]) = (as_cubic(seg), seg.ctrl) {
        let legs = [c1.point.distance(seg.from), seg.to.distance(c2.point)];
        let retracted = legs.map(|leg| leg <= JOIN_EPSILON);
        // As long as before, beside the new distance of the ends.
        let by = if c.p0.distance(c.p3) > JOIN_EPSILON { from.distance(to) / c.p0.distance(c.p3) } else { 1.0 };
        let along = |t: f64| how.forward(&c, t, pen, k).then(|| how.at(&c, t, pen, k)).flatten();
        let ends = [leaves.unwrap_or(Vec2::ZERO), arrives.unwrap_or(Vec2::ZERO)];
        let f = fit_offsets(&c, [from, to], ends, along, retracted, legs.map(|leg| leg * by));
        return vec![Node { point: f.p1, ..*c1 }, Node { point: f.p2, ..*c2 }];
    }
    // A quadratic spline: each off-curve point goes where the offset lines of its two legs of the
    // control polygon meet; the first and last legs pass through the moved ends.
    let points: Vec<Point> = std::iter::once(seg.from).chain(seg.ctrl.iter().map(|n| n.point)).chain(std::iter::once(seg.to)).collect();
    let last = seg.ctrl.len().saturating_sub(1);
    let leg = |i: usize, anchor: Option<Point>| -> Option<(Point, Vec2, Vec2)> {
        let (a, b) = (*points.get(i)?, *points.get(i + 1)?);
        let d = unit(b - a)?;
        let w = reach(d, pen, k * how.share((i as f64 + 0.5) / (last + 2) as f64));
        Some((anchor.unwrap_or(a + w), d, w))
    };
    seg.ctrl
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let before = leg(i, (i == 0).then_some(from));
            let after = leg(i + 1, (i == last).then_some(to));
            let here = n.point;
            let point = match (before, after) {
                (Some((p, a, wa)), Some((q, b, wb))) => {
                    let limit = MITER_LIMIT * wa.hypot().max(wb.hypot());
                    match intersect(p, a, q, b) {
                        Some((m, _, _)) if m.distance(here) <= limit => m,
                        _ => here + (wa + wb) * 0.5,
                    }
                }
                (Some((_, _, w)), None) | (None, Some((_, _, w))) => here + w,
                (None, None) => here,
            };
            Node { point, ..*n }
        })
        .collect()
}

// ── Edges inside other paths ────────────────────────────────────────────────────────────────────

/// The edges of closed contours that lie inside the ink of another one from end to end, such as the end of a bar in a stem, as
/// (contour, the node that ends the segment). In a font of several masters an edge counts only if it is one of these in each.
pub fn covered_edges(contours: &[Contour]) -> Result<Vec<(usize, usize)>, PathOpError> {
    let rings = contours.iter().map(Ring::from_contour).collect::<Result<Vec<_>, _>>()?;
    let covered = covered_in(&rings, &fill_sides(contours, &rings)?);
    let of = |(i, (ring, covered)): (usize, (&Ring, Vec<bool>))| {
        ring.nodes.iter().zip(covered).filter(|(_, covered)| *covered).filter_map(|(node, _)| Some((i, node.src?))).collect::<Vec<_>>()
    };
    Ok(rings.iter().zip(covered).enumerate().flat_map(of).collect())
}

fn covered_in(rings: &[Ring], sides: &[f64]) -> Vec<Vec<bool>> {
    let mut out: Vec<Vec<bool>> = rings.iter().map(|r| vec![false; r.len()]).collect();
    if rings.iter().map(Ring::len).sum::<usize>() > MOST_MEASURED {
        return out;
    }
    let ink = Ink::of(rings, sides);
    for ((ring, side), out) in rings.iter().zip(sides).zip(&mut out).filter(|((r, s), _)| r.closed && **s != 0.0) {
        for (j, covered) in out.iter_mut().enumerate() {
            let pieces = ring.seg(j).map(|seg| seg.pieces()).unwrap_or_default();
            *covered = !pieces.is_empty()
                && pieces.iter().flat_map(|piece| [0.04, 0.27, 0.5, 0.73, 0.96].map(|t| (piece, t))).all(|(piece, t)| {
                    let along = unit(piece.eval(t + 0.01) - piece.eval(t - 0.01));
                    along.is_some_and(|along| ink.depth(piece.eval(t) + reach(along, Vec2::new(1.0, 1.0), -side) * NEAR) >= 1.0)
                });
        }
    }
    out
}

/// What the covered end of a stroke is kept inside of.
struct Ends<'a> {
    ink: Ink,
    shares: &'a [Vec<Share>],
    pen: Vec2,
}

/// Moves the nodes inside each run of covered edges with the two ends of the run, and the run as a whole where the ink around it
/// would no longer cover it. The outward side is `k`.
fn carry(ring: &Ring, places: &mut [Point], covered: &[bool], ends: Option<&Ends<'_>>, k: f64) {
    let count = ring.len();
    let is = |j: usize| covered.get(j % count.max(1)).copied().unwrap_or(false);
    let point = |j: usize| ring.nodes.get(j % count).map(|r| r.node.point).unwrap_or_default();
    // A run starts at the node after which the outline is covered.
    for first in (0..count).filter(|j| !is(*j) && is(j + 1)) {
        let steps = (1..=count).take_while(|step| is(first + step)).count();
        let last = first + steps;
        let mut ways = vec![0.0];
        for step in 1..=steps {
            let way = ring.seg((first + step) % count).map_or(0.0, |s| s.measured().iter().map(|p| p.eval(0.0).distance(p.eval(1.0))).sum());
            ways.push(ways.last().copied().unwrap_or(0.0) + way);
        }
        let whole = ways.last().copied().unwrap_or(0.0).max(JOIN_EPSILON);
        let by = |j: usize| places.get(j % count).map_or(Vec2::ZERO, |to| *to - point(j));
        let (from, to) = (by(first), by(last));
        let mut moves: Vec<Vec2> = ways.iter().map(|way| from.lerp(to, way / whole)).collect();
        if let (Some(ends), Some(a), Some(b)) = (ends, ring.tangent_in(first), ring.tangent_out(last % count)) {
            let along = |j: usize| (first + 1..=last).contains(&j).then(|| ring.seg(j % count)).flatten();
            // The end of a notch stays where it is: between edges that nearly follow it, it would go far.
            let is_end = a.dot(b) < 0.0 && a.cross(b) * k <= 0.0;
            if let Some((u, back)) = unit(a - b).filter(|_| is_end).and_then(|u| Some((u, ends.back(along, first + 1..=last, u, &moves)?))) {
                for (step, by) in moves.iter_mut().enumerate() {
                    // The ends go along the edges they lie on.
                    let way = if step == 0 {
                        a / a.dot(u).max(0.5)
                    } else if step == steps {
                        -b / (-b.dot(u)).max(0.5)
                    } else {
                        u
                    };
                    *by -= way * back;
                }
            }
        }
        for (step, by) in moves.iter().enumerate() {
            if let Some(to) = places.get_mut((first + step) % count) {
                *to = point(first + step) + *by;
            }
        }
    }
}

impl Ends<'_> {
    /// How far the end of a stroke, which points along `u` and moves by `moves`, has to go back to stay covered, or on (negative):
    /// the ink ahead of it and behind it stays as deep as before, up to [`DEPTH`].
    fn back<'s>(&self, segment: impl Fn(usize) -> Option<Seg<'s>>, run: std::ops::RangeInclusive<usize>, u: Vec2, moves: &[Vec2]) -> Option<f64> {
        let far = self.pen.x.abs().max(self.pen.y.abs()) * 3.0 + DEPTH + 1.0;
        let share = |hit: &Hit| self.shares.get(hit.ring).and_then(|r| r.get(hit.segment)).map_or(1.0, |s| share_at(s, hit.t).0);
        let (mut least, mut most) = (f64::NEG_INFINITY, f64::INFINITY);
        for (j, by) in run.zip(moves.windows(2)) {
            let (Some(seg), [from, to]) = (segment(j), by) else { continue };
            let pieces = seg.pieces();
            for (i, piece) in pieces.iter().enumerate() {
                for t in [0.04, 0.27, 0.5, 0.73, 0.96] {
                    let p = piece.eval(t);
                    let on = from.lerp(*to, (i as f64 + t) / pieces.len() as f64).dot(u);
                    if let Some(hit) = self.ink.leaves(p + u * NEAR, u, far, 0.0) {
                        let ahead = hit.distance + NEAR;
                        least = least.max(ahead.min(DEPTH) - (ahead - comes_nearer(&hit, u, self.pen, share(&hit)) - on));
                    }
                    if let Some(hit) = self.ink.leaves(p - u * NEAR, -u, far, 1.0) {
                        let behind = hit.distance + NEAR;
                        most = most.min(behind - comes_nearer(&hit, -u, self.pen, share(&hit)) + on - behind.min(DEPTH));
                    }
                }
            }
        }
        let back = if least > most { (least + most) / 2.0 } else { 0f64.clamp(least, most) };
        (back != 0.0 && back.is_finite()).then_some(back)
    }
}

// ── Swallowed pieces ────────────────────────────────────────────────────────────────────────────

/// The segments of a ring by their end nodes, for [`segment_crossing_pairs_within`].
pub(super) fn measured(ring: &Ring) -> Vec<Vec<Measured>> {
    (0..ring.len()).map(|j| ring.seg(j).map(|s| s.measured()).unwrap_or_default()).collect()
}

/// The drawing, in coordinates in which the pen reaches 1 every way.
struct Reach {
    to: Affine,
    edges: Vec<(Measured, Rect)>,
}

impl Reach {
    fn of(ring: &Ring, pen: Vec2) -> Reach {
        // A pen without any width in one direction still has to have a shape.
        let least = 0.02 * pen.x.abs().max(pen.y.abs());
        let to = Affine::scale_non_uniform(1.0 / pen.x.abs().max(least), 1.0 / pen.y.abs().max(least));
        let edges = measured(ring)
            .into_iter()
            .flatten()
            .filter_map(|p| {
                let p = match p {
                    Measured::Line(l) => Measured::Line(to * l),
                    Measured::Quad(q) => Measured::Quad(to * q),
                    Measured::Cubic(c) => Measured::Cubic(to * c),
                };
                Some((p, crossings::piece_hull(&p)?))
            })
            .collect();
        Reach { to, edges }
    }

    /// The distance of a point from the drawing; `most` if it is farther.
    fn distance(&self, p: Point, most: f64, work: &mut usize) -> Option<f64> {
        let p = self.to * p;
        let mut best = most;
        for (edge, hull) in &self.edges {
            let (dx, dy) = ((hull.x0 - p.x).max(p.x - hull.x1).max(0.0), (hull.y0 - p.y).max(p.y - hull.y1).max(0.0));
            if dx.hypot(dy) >= best {
                continue;
            }
            *work = work.checked_sub(1)?;
            best = edge.nearest(p).map_or(best, |(d, _)| d.min(best));
        }
        Some(best)
    }
}

/// A loop of a ring: from the crossing on segment `first` on, over the nodes up to the crossing on segment `last`.
#[derive(Clone, Copy, Debug)]
struct Loop {
    first: usize,
    from: f64,
    last: usize,
    to: f64,
    /// How many nodes lie on it.
    nodes: usize,
}

/// Puts every swallowed loop of `ring`, the moved `drawn`, onto the point where it crosses itself, the largest first.
fn swallow(ring: &mut Ring, drawn: &Ring, pen: Vec2, (k, moves): (f64, &[Move]), crossed: &mut usize, distances: &mut usize) {
    let Ok(before) = segment_crossing_pairs_within(&measured(drawn), crossed) else { return };
    let zone = Reach::of(drawn, pen);
    let count = ring.len();
    let mut edges = Edges { drawn, pen, k, moves, left: vec![(0.0, 1.0); count] };
    for _ in 0..MOST_LOOPS {
        let segments = measured(ring);
        let Ok(pairs) = segment_crossing_pairs_within(&segments, crossed) else { return };
        let mut found: Option<Loop> = None;
        for pair in pairs.iter().filter(|p| is_crossing(p, &segments) && !was_there(p, &before, count, ring.closed)) {
            let inner = Loop { first: pair.a, from: pair.ta, last: pair.b, to: pair.tb, nodes: pair.b - pair.a };
            let outer = Loop { first: pair.b, from: pair.tb, last: pair.a, to: pair.ta, nodes: count - inner.nodes };
            for one in [Some(inner), ring.closed.then_some(outer)].into_iter().flatten() {
                if one.nodes < count && found.is_none_or(|f| f.nodes < one.nodes) && is_swallowed(&one, &segments, moves, &zone, distances) {
                    found = Some(one);
                }
            }
        }
        let Some(one) = found else { return };
        collapse(ring, &one, &mut edges);
    }
}

/// Whether two segments cross, and don't only follow each other.
fn is_crossing(pair: &SegmentCrossing, segments: &[Vec<Measured>]) -> bool {
    let end = |j: usize, t: f64| {
        let point = place(segments.get(j)?, t)?;
        let ends = [segments.get(j)?.first()?.eval(0.0), segments.get(j)?.last()?.eval(1.0)];
        Some(ends.iter().any(|e| e.distance(point) < 0.05))
    };
    // Two edges that only touch, at a node of each.
    !(end(pair.a, pair.ta).unwrap_or(true) && end(pair.b, pair.tb).unwrap_or(true))
}

/// The point at the parameter `t` of a segment.
fn place(segment: &[Measured], t: f64) -> Option<Point> {
    let at = (t * segment.len() as f64).clamp(0.0, segment.len() as f64);
    let piece = (at as usize).min(segment.len().checked_sub(1)?);
    Some(segment.get(piece)?.eval(at - piece as f64))
}

/// Whether the drawing crosses itself at this place already, or one segment beside it.
fn was_there(pair: &SegmentCrossing, before: &[SegmentCrossing], count: usize, closed: bool) -> bool {
    let near = |a: usize, b: usize| a.abs_diff(b) <= 1 || (closed && a.abs_diff(b) + 1 >= count);
    let apart = |a: usize, b: usize| !near(a, b);
    before.iter().any(|b| apart(b.a, b.b) && ((near(pair.a, b.a) && near(pair.b, b.b)) || (near(pair.a, b.b) && near(pair.b, b.a))))
}

fn is_swallowed(one: &Loop, segments: &[Vec<Measured>], moves: &[Move], zone: &Reach, work: &mut usize) -> bool {
    const POINTS: usize = 6;
    let count = segments.len().max(1);
    // The distance of each place from the drawing, and the one it has by its share.
    let mut near: Vec<(f64, f64)> = Vec::new();
    let mut bounds: Option<Rect> = None;
    let mut length = 0.0;
    for step in 0..=one.nodes {
        let j = (one.first + step) % count;
        let (Some(segment), Some(how)) = (segments.get(j), moves.get(j)) else { continue };
        let (from, to) = (if step == 0 { one.from } else { 0.0 }, if step == one.nodes { one.to } else { 1.0 });
        length += length_of(segment) * (to - from).max(0.0);
        for i in 0..POINTS {
            let t = from + (to - from) * (i as f64 + 0.5) / POINTS as f64;
            let Some(p) = place(segment, t) else { continue };
            let Some(distance) = zone.distance(p, 2.0, work) else { return false };
            let share = how.share(t).abs();
            if distance > SWALLOWED_MOST * share + UNEVEN * (1.0 - share) {
                return false;
            }
            near.push((distance, share));
            let p = zone.to * p;
            let own = Rect::from_points(p, p);
            bounds = Some(bounds.map_or(own, |b| b.union(own)));
        }
    }
    let whole: f64 = segments.iter().map(|s| length_of(s)).sum();
    if near.is_empty() || length > LARGEST * whole {
        return false;
    }
    let size = bounds.map_or(0.0, |b| b.width().max(b.height()));
    let limit = if size > LONG { CLEARLY } else { SWALLOWED };
    size < TINY || near.iter().filter(|(d, share)| *d < limit * share).count() as f64 >= MOST * near.len() as f64
}

/// About how long a segment is.
fn length_of(segment: &[Measured]) -> f64 {
    segment.iter().map(|p| [0.0, 0.25, 0.5, 0.75].iter().map(|t| p.eval(*t).distance(p.eval(t + 0.25))).sum::<f64>()).sum()
}

/// The segments of the drawing beside the loops, with what is left of each by its parameters.
struct Edges<'a> {
    drawn: &'a Ring,
    pen: Vec2,
    k: f64,
    moves: &'a [Move],
    left: Vec<(f64, f64)>,
}

impl Edges<'_> {
    /// The true offset of what is left of segment `j`, between its ends in `ring`: points with their parameters. `None` for a
    /// quadratic spline.
    fn points(&self, ring: &Ring, j: usize, steps: usize) -> Option<Vec<(f64, Point)>> {
        let (seg, now) = (self.drawn.seg(j)?, ring.seg(j)?);
        let (how, &(from, to)) = (self.moves.get(j)?, self.left.get(j)?);
        let mut out = vec![(from, now.from)];
        if let Some(c) = as_cubic(&seg) {
            let steps = (0..=steps).map(|i| from + (to - from) * i as f64 / steps as f64);
            out.extend(steps.filter(|t| how.forward(&c, *t, self.pen, self.k)).filter_map(|t| Some((t, how.at(&c, t, self.pen, self.k)?))));
        } else if seg.is_curve() {
            return None;
        }
        out.push((to, now.to));
        Some(out)
    }

    /// Where the true offsets of the segments at both ends of a loop cross, nearest to `near`, with the parameters there.
    fn crossing(&self, ring: &Ring, one: &Loop, near: Point) -> Option<(Point, f64, f64)> {
        const STEPS: usize = 48;
        let (first, last) = (self.points(ring, one.first, STEPS)?, self.points(ring, one.last, STEPS)?);
        let (end, start) = (first.last()?.0, last.first()?.0);
        let mut best: Option<(f64, (Point, f64, f64))> = None;
        for (a, b) in first.windows(2).filter_map(|w| Some((w.first()?, w.get(1)?))) {
            for (c, d) in last.windows(2).filter_map(|w| Some((w.first()?, w.get(1)?))) {
                let (u, v, w) = (b.1 - a.1, d.1 - c.1, c.1 - a.1);
                let cross = u.cross(v);
                if cross.abs() < 1e-12 {
                    continue;
                }
                let (s, r) = (w.cross(v) / cross, w.cross(u) / cross);
                if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&r) {
                    continue;
                }
                let (at, ta, tb) = (a.1 + u * s, a.0 + (b.0 - a.0) * s, c.0 + (d.0 - c.0) * r);
                // The node the two share is no crossing.
                if ta >= end - 1e-6 && tb <= start + 1e-6 {
                    continue;
                }
                if best.is_none_or(|(distance, _)| at.distance(near) < distance) {
                    best = Some((at.distance(near), (at, ta, tb)));
                }
            }
        }
        best.filter(|(distance, _)| *distance <= self.pen.x.abs().max(self.pen.y.abs())).map(|(_, found)| found)
    }

    /// The handles of what is left of segment `j` between `from` and `to`, fitted to its true offset.
    fn handles(&self, ring: &Ring, j: usize, [from, to]: [Point; 2]) -> Option<Vec<Point>> {
        const STEPS: usize = 16;
        let (seg, now) = (self.drawn.seg(j)?, ring.seg(j)?);
        let Some(c) = as_cubic(&seg) else { return Some(Vec::new()) };
        let (how, &(start, end)) = (self.moves.get(j)?, self.left.get(j)?);
        let [c1, c2] = now.ctrl else { return None };
        // An end that was not cut keeps its handle's direction, or stays without a handle.
        let way = |t: f64, kept: Vec2| -> (Vec2, bool) {
            if t <= 0.0 || t >= 1.0 {
                return unit(kept).map_or((Vec2::ZERO, true), |way| (way, false));
            }
            let own = tangent(&c, t);
            let way = how.dir(&c, t, self.pen, self.k).filter(|d| own.is_none_or(|own| own.dot(*d) > 0.0)).or(own);
            (way.unwrap_or(Vec2::ZERO), way.is_none())
        };
        let ((leaves, bare), (arrives, bare_too)) = (way(start, c1.point - now.from), way(end, now.to - c2.point));
        let points: Vec<Point> = self.points(ring, j, STEPS)?.into_iter().filter(|(t, _)| *t > start && *t < end).map(|(_, p)| p).collect();
        let f = fit_points(&points, [from, to], [leaves, arrives], [bare, bare_too]);
        Some(vec![f.p1, f.p2])
    }

    /// Cuts the segments at both ends of a loop where their true offsets cross: the crossing, and the handles of what is left.
    fn cut(&mut self, ring: &Ring, one: &Loop, near: Point) -> Option<(Point, Vec<Point>, Vec<Point>)> {
        let (at, ta, tb) = self.crossing(ring, one, near)?;
        let before = (*self.left.get(one.first)?, *self.left.get(one.last)?);
        self.left.get_mut(one.first)?.1 = ta;
        self.left.get_mut(one.last)?.0 = tb;
        let (from, to) = (ring.seg(one.first)?.from, ring.seg(one.last)?.to);
        let cut = self.handles(ring, one.first, [from, at]).zip(self.handles(ring, one.last, [at, to]));
        if cut.is_none() {
            (*self.left.get_mut(one.first)?, *self.left.get_mut(one.last)?) = before;
        }
        cut.map(|(start, end)| (at, start, end))
    }
}

/// Puts the nodes of a loop, with their handles, onto the point where it crosses itself.
fn collapse(ring: &mut Ring, one: &Loop, edges: &mut Edges<'_>) {
    let count = ring.len().max(1);
    let ends = |j: usize| ring.seg(j).map(|s| s.pieces());
    let (Some(first), Some(last)) = (ends(one.first), ends(one.last)) else { return };
    let Some(near) = place_of(&first, one.from).zip(place_of(&last, one.to)).map(|(a, b)| a.midpoint(b)) else { return };
    let (at, start, end) = edges.cut(ring, one, near).unwrap_or_else(|| (near, cut(&first, 0.0, one.from, near), cut(&last, one.to, 1.0, near)));
    for step in 0..=one.nodes {
        let Some(node) = ring.nodes.get_mut((one.first + step) % count) else { continue };
        let ctrl: &[Point] = match step {
            0 => &start,
            _ if step == one.nodes => &end,
            _ => &[],
        };
        for (i, handle) in node.ctrl.iter_mut().enumerate() {
            handle.point = ctrl.get(i).copied().unwrap_or(at);
        }
        if step < one.nodes {
            node.node.point = at;
            node.node.smooth = false;
        }
    }
}

fn place_of(pieces: &[Piece], t: f64) -> Option<Point> {
    let at = t * pieces.len() as f64;
    let piece = (at as usize).min(pieces.len().checked_sub(1)?);
    Some(pieces.get(piece)?.eval(at - piece as f64))
}

/// The off-curve points of the part of a segment between two parameters; those of the rest lie at `at`.
fn cut(pieces: &[Piece], from: f64, to: f64, at: Point) -> Vec<Point> {
    let count = pieces.len() as f64;
    pieces
        .iter()
        .enumerate()
        .flat_map(|(i, piece)| {
            let (a, b) = ((from * count - i as f64).clamp(0.0, 1.0), (to * count - i as f64).clamp(0.0, 1.0));
            let part = if b - a >= 1.0 { *piece } else { piece.subsegment(a, b) };
            match part {
                Piece::Line(..) => Vec::new(),
                Piece::Quad(q) => vec![if a < b { q.p1 } else { at }],
                Piece::Cubic(c) => vec![c.p1, c.p2],
            }
        })
        .collect()
}
