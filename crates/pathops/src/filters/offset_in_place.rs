//! Offset Curve with Keep Compatible: every node and handle moves, none is added or taken out.
//!
//! - A node goes to where the offset lines of its two segments meet; the handles keep the direction of the path there and get
//!   lengths fitted to the true offset. Parts of a curve that turn tighter than the pen, where the offset runs backwards, do
//!   not count for the fit.
//! - An edge inside the ink of another path, such as the end of a bar in a stem, is no edge of the letter: it moves only as
//!   far as it must to stay inside ([`cover`]).
//! - Where the moved edges on both sides of a piece cross, the piece is swallowed: a loop of the outline that lies nearer to the
//!   drawing than the pen reaches. Its nodes and handles go onto the crossing ([`swallow`]). This is how offset curves are
//!   trimmed elsewhere, but for the nodes that stay.
//! - Where the edges of a stroke have passed each other after that, the stroke was thinner than the offset ([`InPlace::thin`]).

use glyphcraft_geom::crossings::{SegmentCrossing, segment_crossing_pairs_within};
use glyphcraft_geom::{Affine, BezPath, CubicBez, Line, Piece as Measured, Point, Rect, Shape, Vec2, crossings};

use super::round_corners::fill_sides;
use crate::PathOpError;
use crate::contour::{Contour, Node, NodeKind, Piece, RNode, Ring, Seg, round_to_grid};
use crate::stroker::{JOIN_EPSILON, MITER_LIMIT, fit_along, fit_points, intersect, offset_at, offset_dir, reach, tangent, unit};

/// A node whose directions differ by less is smooth, in degrees.
const SMOOTH_DEGREES: f64 = 6.0;
/// Most segments of a layer in which edges inside other paths are looked for: the work grows with their square.
const MOST_COVERED: usize = 3000;
/// How deep an edge stays inside the other path, at least, where it was as deep before.
const DEPTH: f64 = 4.0;
/// A stroke has turned inside out where its edges have passed each other by more than this share of what the offset takes off it.
const INSIDE_OUT: f64 = 0.25;
/// Most box tests and curve comparisons for the crossings of one layer.
const CROSSING_WORK: usize = 5_000_000;
/// Most distances measured to tell the swallowed loops of one layer.
const DISTANCE_WORK: usize = 5_000_000;
/// Most loops of one contour that are swallowed one after the other.
const MOST_LOOPS: usize = 256;
/// A loop is swallowed when most of it lies nearer to the drawing than this share of the pen's reach, and none of it farther than
/// [`SWALLOWED_MOST`]. The edges of a counter or a gap that closes lie at the full reach, but for the error of the fit, which a
/// long loop must be clear of ([`CLEARLY`]).
const SWALLOWED: f64 = 0.97;
const CLEARLY: f64 = 0.9;
const SWALLOWED_MOST: f64 = 1.03;
/// How much of a loop has to lie that near.
const MOST: f64 = 0.8;
/// A loop this small, in reaches of the pen, is swallowed too: the fit of the curves is no better.
const TINY: f64 = 0.3;
/// From this size on, in reaches of the pen, a loop is long.
const LONG: f64 = 3.0;
/// The most of the length of a ring that a loop can have: what is swallowed is a piece of an outline.
const LARGEST: f64 = 0.5;

pub(super) struct InPlace {
    pub contours: Vec<Contour>,
    /// A stroke is thinner than the offset and has turned inside out.
    pub thin: bool,
}

pub(super) fn in_place(contours: &[Contour], rings: &[Ring], pen: Vec2, grid: f64) -> Result<InPlace, PathOpError> {
    let sides = fill_sides(contours, rings)?;
    let covers = covers(rings, &sides, pen);
    let mut distances = DISTANCE_WORK;
    let mut crossed = CROSSING_WORK;
    let mut moved: Vec<Ring> = Vec::with_capacity(rings.len());
    for (i, ring) in rings.iter().enumerate() {
        // Outward is the side away from the fill; an open path moves to its right.
        let k = if ring.closed { -sides.get(i).copied().unwrap_or(0.0) } else { -1.0 };
        if k == 0.0 {
            moved.push(ring.clone());
            continue;
        }
        let ks: Vec<f64> = (0..ring.len()).map(|j| k * covers.get(i).and_then(|c| c.get(j)).copied().unwrap_or(1.0)).collect();
        let mut out = moved_by(ring, pen, k, &ks, true);
        swallow(&mut out, ring, pen, &ks, &mut crossed, &mut distances);
        moved.push(out);
    }
    // An outline that grows can only close gaps and counters, which are then filled as they should be.
    let thin = (pen.x < 0.0 || pen.y < 0.0) && turned_out(rings, &moved, &sides, pen);
    let contours = contours
        .iter()
        .zip(&moved)
        .zip(rings)
        .map(|((contour, moved), ring)| if moved == ring { contour.clone() } else { on_grid(moved.to_contour(), grid) })
        .collect();
    Ok(InPlace { contours, thin })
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
    moved_by(ring, pen, k, &vec![k; ring.len()], keep_tags)
}

/// [`moved_ring`] with a number of its own for each segment, in `ks`; a smooth node goes by `k` where they differ.
fn moved_by(ring: &Ring, pen: Vec2, k: f64, ks: &[f64], keep_tags: bool) -> Ring {
    let of = |j: usize| ks.get(j).copied().unwrap_or(k);
    let places: Vec<Point> = (0..ring.len()).map(|j| moved_node(ring, j, pen, k, (of(j), ring.next(j).map_or(k, of)))).collect();
    let directions: Vec<[Option<Vec2>; 2]> = (0..ring.len()).map(|j| directions(ring, j, pen, (of(j), ring.next(j).map_or(k, of)))).collect();
    let tag = |n: &Node| Node { tag: if keep_tags { n.tag } else { None }, ..*n };
    let nodes = ring
        .nodes
        .iter()
        .enumerate()
        .map(|(j, r)| {
            let to = places.get(j).copied().unwrap_or(r.node.point);
            let before = ring.prev(j);
            let from = before.and_then(|i| places.get(i).copied());
            let ctrl = match (ring.seg(j), from) {
                (Some(seg), Some(from)) if seg.is_curve() => {
                    let leaves = before.and_then(|i| directions.get(i)).and_then(|d| d[1]);
                    moved_handles(&seg, [from, to], [leaves, directions.get(j).and_then(|d| d[0])], pen, of(j))
                }
                _ => r.ctrl.clone(),
            };
            RNode { node: tag(&Node { point: to, ..r.node }), ctrl: ctrl.iter().map(&tag).collect(), src: r.src, mark: false }
        })
        .collect();
    Ring { closed: ring.closed, nodes }
}

fn is_smooth(a: Vec2, b: Vec2) -> bool {
    a.cross(b).atan2(a.dot(b)).abs().to_degrees() < SMOOTH_DEGREES
}

fn moved_node(ring: &Ring, j: usize, pen: Vec2, k: f64, (kin, kout): (f64, f64)) -> Point {
    let Some(p) = ring.nodes.get(j).map(|r| r.node.point) else { return Point::ZERO };
    match (ring.tangent_in(j), ring.tangent_out(j)) {
        (Some(a), Some(b)) => {
            let (kin, kout) = if kin != kout && is_smooth(a, b) { (k, k) } else { (kin, kout) };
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
        (Some(t), None) => p + reach(t, pen, kin),
        (None, Some(t)) => p + reach(t, pen, kout),
        (None, None) => p,
    }
}

/// The directions in which the moved path arrives at node `j` and leaves it. They never turn round against the drawing, and a
/// smooth node stays smooth: with two distances the offsets of its two segments differ by their curvature.
fn directions(ring: &Ring, j: usize, pen: Vec2, (kin, kout): (f64, f64)) -> [Option<Vec2>; 2] {
    let own = |seg: Option<usize>, t: f64, drawn: Option<Vec2>, k: f64| -> Option<Vec2> {
        let drawn = drawn?;
        let cubic = seg.and_then(|j| ring.seg(j)).and_then(|s| as_cubic(&s));
        cubic.and_then(|c| offset_dir(&c, t, pen, k)).filter(|d| d.dot(drawn) > 0.5).or(Some(drawn))
    };
    let (a, b) = (ring.tangent_in(j), ring.tangent_out(j));
    let (arrives, leaves) = (own(Some(j), 1.0, a, kin), own(ring.next(j), 0.0, b, kout));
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
fn moved_handles(seg: &Seg<'_>, [from, to]: [Point; 2], [leaves, arrives]: [Option<Vec2>; 2], pen: Vec2, k: f64) -> Vec<Node> {
    if let (Some(c), [c1, c2]) = (as_cubic(seg), seg.ctrl) {
        let legs = [c1.point.distance(seg.from), seg.to.distance(c2.point)];
        let retracted = legs.map(|leg| leg <= JOIN_EPSILON);
        // As long as before, beside the new distance of the ends.
        let by = if c.p0.distance(c.p3) > JOIN_EPSILON { from.distance(to) / c.p0.distance(c.p3) } else { 1.0 };
        let forward = |t: f64| tangent(&c, t).zip(offset_dir(&c, t, pen, k)).is_some_and(|(a, b)| a.dot(b) > 0.0);
        let ends = [leaves.unwrap_or(Vec2::ZERO), arrives.unwrap_or(Vec2::ZERO)];
        let f = fit_along(&c, [from, to], ends, (pen, k), retracted, forward, legs.map(|leg| leg * by));
        return vec![Node { point: f.p1, ..*c1 }, Node { point: f.p2, ..*c2 }];
    }
    // A quadratic spline: each off-curve point goes where the offset lines of its two legs of the
    // control polygon meet; the first and last legs pass through the moved ends.
    let points: Vec<Point> = std::iter::once(seg.from).chain(seg.ctrl.iter().map(|n| n.point)).chain(std::iter::once(seg.to)).collect();
    let last = seg.ctrl.len().saturating_sub(1);
    let leg = |a: Option<&Point>, b: Option<&Point>, anchor: Option<Point>| -> Option<(Point, Vec2, Vec2)> {
        let (a, b) = (*a?, *b?);
        let d = unit(b - a)?;
        let w = reach(d, pen, k);
        Some((anchor.unwrap_or(a + w), d, w))
    };
    seg.ctrl
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let before = leg(points.get(i), points.get(i + 1), (i == 0).then_some(from));
            let after = leg(points.get(i + 1), points.get(i + 2), (i == last).then_some(to));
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

/// For each segment of each ring, by its end node: how far it moves, as a share of the offset. 1 for an edge of the letter.
fn covers(rings: &[Ring], sides: &[f64], pen: Vec2) -> Vec<Vec<f64>> {
    let mut out: Vec<Vec<f64>> = rings.iter().map(|r| vec![1.0; r.len()]).collect();
    let count: usize = rings.iter().map(Ring::len).sum();
    if count > MOST_COVERED {
        return out;
    }
    let ink = Ink::of(rings, sides);
    for ((ring, side), out) in rings.iter().zip(sides).zip(&mut out).filter(|((r, s), _)| r.closed && **s != 0.0) {
        for (j, share) in out.iter_mut().enumerate() {
            if let Some(own) = ring.seg(j).and_then(|seg| cover(&seg, -side, &ink, pen)) {
                *share = own;
            }
        }
    }
    out
}

struct Ink {
    paths: Vec<(BezPath, Rect, f64)>,
    edges: Vec<(Measured, Rect, f64)>,
}

impl Ink {
    /// The closed ones of `rings`, with the fill on their left.
    fn of(rings: &[Ring], sides: &[f64]) -> Ink {
        let mut ink = Ink { paths: Vec::new(), edges: Vec::new() };
        for (ring, side) in rings.iter().zip(sides).filter(|(r, s)| r.closed && **s != 0.0) {
            let path = ring.to_bez();
            let bounds = path.bounding_box();
            ink.paths.push((path, bounds, *side));
            for piece in ring.segment_ends().filter_map(|j| ring.seg(j)).flat_map(|s| s.measured()) {
                if let Some(hull) = crossings::piece_hull(&piece) {
                    ink.edges.push((piece, hull, *side));
                }
            }
        }
        ink
    }

    /// How often the point is covered.
    fn depth(&self, p: Point) -> f64 {
        self.paths.iter().filter(|(_, b, _)| b.contains(p)).map(|(path, _, side)| f64::from(path.winding(p)) * side).sum()
    }

    /// How far it is from `p` along the unit vector `n` to where the point is covered as often as `stop` says, at most `far`.
    fn until(&self, p: Point, n: Vec2, far: f64, stop: impl Fn(f64) -> bool) -> f64 {
        let ray = Line::new(p, p + n * far);
        let reach = Rect::from_points(ray.p0, ray.p1).inflate(1e-6, 1e-6);
        let mut steps: Vec<(f64, f64)> = Vec::new();
        for (piece, hull, side) in &self.edges {
            if hull.x0 > reach.x1 || hull.x1 < reach.x0 || hull.y0 > reach.y1 || hull.y1 < reach.y0 {
                continue;
            }
            for (t, u) in crossings::line_piece_crossings(piece, ray) {
                let along = piece.eval((t + 1e-4).min(1.0)) - piece.eval((t - 1e-4).max(0.0));
                steps.push((u * far, if along.cross(n) > 0.0 { *side } else { -side }));
            }
        }
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut depth = self.depth(p);
        for (at, step) in steps {
            depth += step;
            if stop(depth) {
                return at;
            }
        }
        f64::INFINITY
    }
}

/// The share of the offset by which a segment inside other ink moves, and `None` for an edge of the letter. `k` is the outward
/// side. Everything around it moves by the offset: it stays where it is, but no nearer than before, up to [`DEPTH`], to the edges
/// it would come out of.
fn cover(seg: &Seg<'_>, k: f64, ink: &Ink, pen: Vec2) -> Option<f64> {
    const NEAR: f64 = 0.05;
    let pieces = seg.pieces();
    let (mut ahead, mut behind, mut way) = (f64::INFINITY, f64::INFINITY, 0.0);
    let far = pen.x.abs().max(pen.y.abs()) + DEPTH + 1.0;
    let mut seen = 0usize;
    for piece in &pieces {
        for t in [0.04, 0.27, 0.5, 0.73, 0.96] {
            let along = unit(piece.eval(t + 0.01) - piece.eval(t - 0.01))?;
            let out = reach(along, Vec2::new(1.0, 1.0), k);
            let p = piece.eval(t);
            if ink.depth(p + out * NEAR) < 1.0 {
                return None;
            }
            ahead = f64::min(ahead, ink.until(p + out * NEAR, out, far, |depth| depth <= 0.0) + NEAR);
            behind = f64::min(behind, ink.until(p - out * NEAR, -out, far, |depth| depth <= 1.0) + NEAR);
            way += reach(along, pen, k).dot(out);
            seen += 1;
        }
    }
    let way = way / seen.max(1) as f64;
    if way.abs() < 1e-6 {
        return None;
    }
    let (least, most) = (behind.min(DEPTH) - behind - way, ahead + way - ahead.min(DEPTH));
    let own = if least > most { (least + most) / 2.0 } else { 0f64.clamp(least, most) };
    own.is_finite().then_some(own / way)
}

// ── Swallowed pieces ────────────────────────────────────────────────────────────────────────────

/// The segments of a ring by their end nodes, for [`segment_crossing_pairs_within`].
fn measured(ring: &Ring) -> Vec<Vec<Measured>> {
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
fn swallow(ring: &mut Ring, drawn: &Ring, pen: Vec2, ks: &[f64], crossed: &mut usize, distances: &mut usize) {
    let Ok(before) = segment_crossing_pairs_within(&measured(drawn), crossed) else { return };
    let zone = Reach::of(drawn, pen);
    let count = ring.len();
    let mut edges = Edges { drawn, pen, ks, left: vec![(0.0, 1.0); count] };
    for _ in 0..MOST_LOOPS {
        let segments = measured(ring);
        let Ok(pairs) = segment_crossing_pairs_within(&segments, crossed) else { return };
        let mut found: Option<Loop> = None;
        for pair in pairs.iter().filter(|p| is_crossing(p, &segments) && !was_there(p, &before, count, ring.closed)) {
            let inner = Loop { first: pair.a, from: pair.ta, last: pair.b, to: pair.tb, nodes: pair.b - pair.a };
            let outer = Loop { first: pair.b, from: pair.tb, last: pair.a, to: pair.ta, nodes: count - inner.nodes };
            for one in [Some(inner), ring.closed.then_some(outer)].into_iter().flatten() {
                if one.nodes < count && found.is_none_or(|f| f.nodes < one.nodes) && is_swallowed(&one, &segments, &zone, distances) {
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

fn is_swallowed(one: &Loop, segments: &[Vec<Measured>], zone: &Reach, work: &mut usize) -> bool {
    const POINTS: usize = 6;
    let count = segments.len().max(1);
    let mut near: Vec<f64> = Vec::new();
    let mut bounds: Option<Rect> = None;
    let mut length = 0.0;
    for step in 0..=one.nodes {
        let Some(segment) = segments.get((one.first + step) % count) else { continue };
        let (from, to) = (if step == 0 { one.from } else { 0.0 }, if step == one.nodes { one.to } else { 1.0 });
        length += length_of(segment) * (to - from).max(0.0);
        for i in 0..POINTS {
            let Some(p) = place(segment, from + (to - from) * (i as f64 + 0.5) / POINTS as f64) else { continue };
            let Some(distance) = zone.distance(p, 2.0, work) else { return false };
            if distance > SWALLOWED_MOST {
                return false;
            }
            near.push(distance);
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
    size < TINY || near.iter().filter(|d| **d < limit).count() as f64 >= MOST * near.len() as f64
}

/// About how long a segment is.
fn length_of(segment: &[Measured]) -> f64 {
    segment.iter().map(|p| [0.0, 0.25, 0.5, 0.75].iter().map(|t| p.eval(*t).distance(p.eval(t + 0.25))).sum::<f64>()).sum()
}

/// The segments of the drawing beside the loops, with what is left of each by its parameters.
struct Edges<'a> {
    drawn: &'a Ring,
    pen: Vec2,
    ks: &'a [f64],
    left: Vec<(f64, f64)>,
}

impl Edges<'_> {
    /// The true offset of what is left of segment `j`, between its ends in `ring`: points with their parameters. `None` for a
    /// quadratic spline.
    fn points(&self, ring: &Ring, j: usize, steps: usize) -> Option<Vec<(f64, Point)>> {
        let (seg, now) = (self.drawn.seg(j)?, ring.seg(j)?);
        let (k, &(from, to)) = (self.ks.get(j)?, self.left.get(j)?);
        let mut out = vec![(from, now.from)];
        if let Some(c) = as_cubic(&seg) {
            let steps = (0..=steps).map(|i| from + (to - from) * i as f64 / steps as f64);
            let forward = |t: f64| tangent(&c, t).zip(offset_dir(&c, t, self.pen, *k)).is_some_and(|(a, b)| a.dot(b) > 0.0);
            out.extend(steps.filter(|t| forward(*t)).filter_map(|t| Some((t, offset_at(&c, t, self.pen, *k)?))));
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
        let (k, &(start, end)) = (self.ks.get(j)?, self.left.get(j)?);
        let [c1, c2] = now.ctrl else { return None };
        // An end that was not cut keeps its handle's direction, or stays without a handle.
        let way = |t: f64, kept: Vec2| -> (Vec2, bool) {
            if t <= 0.0 || t >= 1.0 {
                return unit(kept).map_or((Vec2::ZERO, true), |way| (way, false));
            }
            let own = tangent(&c, t);
            let way = offset_dir(&c, t, self.pen, *k).filter(|d| own.is_none_or(|own| own.dot(*d) > 0.0)).or(own);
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

// ── Strokes thinner than the offset ─────────────────────────────────────────────────────────────

/// Whether a contour is gone, or a stroke has turned inside out: for a stretch, its edges have passed each other by more than
/// [`INSIDE_OUT`]. Where they passed by less or in one place only, a thin line is left, as at the end of a tail.
fn turned_out(rings: &[Ring], moved: &[Ring], sides: &[f64], pen: Vec2) -> bool {
    const NEAR: f64 = 0.05;
    let closed = || rings.iter().zip(moved).zip(sides).filter(|((r, _), s)| r.closed && **s != 0.0);
    // Turned over in one direction, or in both.
    let gone = |ring: &Ring, moved: &Ring| {
        let chord = |r: &Ring, j: usize| r.seg(j).map_or(Vec2::ZERO, |s| s.to - s.from);
        moved.area() * ring.area().signum() <= 0.0 || (0..ring.len()).map(|j| chord(ring, j).dot(chord(moved, j))).sum::<f64>() <= 0.0
    };
    if closed().any(|((ring, moved), _)| ring.area() != 0.0 && gone(ring, moved)) {
        return true;
    }
    if moved.iter().map(Ring::len).sum::<usize>() > MOST_COVERED {
        return false;
    }
    let ink = Ink::of(moved, sides);
    let far = 4.0 * pen.x.abs().max(pen.y.abs());
    let past = |piece: &Piece, t: f64, k: f64, length: f64| -> Option<bool> {
        let along = unit(piece.eval(t + 0.01) - piece.eval(t - 0.01))?;
        let out = reach(along, Vec2::new(1.0, 1.0), k);
        let p = piece.eval(t) + out * NEAR;
        // Between edges that have passed each other the winding is that of no paper and no ink.
        if ink.depth(p) > -0.5 {
            return Some(false);
        }
        let width = ink.until(p, out, far, |depth| depth > -0.5) + NEAR;
        // The end of a stroke measures its length.
        Some(width > (INSIDE_OUT * 2.0 * reach(along, pen, k).hypot()).max(1.0) && 2.0 * width <= length)
    };
    closed().any(|((_, moved), side)| {
        moved.segment_ends().filter_map(|j| moved.seg(j)).flat_map(|s| s.pieces()).any(|piece| {
            let length = [0.0, 0.25, 0.5, 0.75].iter().map(|t| piece.eval(*t).distance(piece.eval(t + 0.25))).sum();
            [0.04, 0.27, 0.5, 0.73, 0.96].iter().filter(|t| past(&piece, **t, -side, length).unwrap_or(false)).count() > 1
        })
    })
}
