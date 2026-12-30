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
//! - Edges that cross after that and did not before belong to a stroke thinner than the offset ([`InPlace::thin`]).

use glyphcraft_geom::crossings::{SegmentCrossing, segment_crossing_pairs_within};
use glyphcraft_geom::{Affine, BezPath, CubicBez, Line, Piece as Measured, Point, Rect, Shape, Vec2, crossings};

use super::round_corners::fill_sides;
use crate::PathOpError;
use crate::contour::{Contour, Node, NodeKind, Piece, RNode, Ring, Seg, round_to_grid};
use crate::stroker::{JOIN_EPSILON, MITER_LIMIT, fit_along, intersect, offset_dir, reach, tangent, unit};

/// A node whose directions differ by less is smooth, in degrees.
const SMOOTH_DEGREES: f64 = 6.0;
/// Most segments of a layer in which edges inside other paths are looked for: the work grows with their square.
const MOST_COVERED: usize = 3000;
/// How deep an edge stays inside the other path, at least, where it was as deep before.
const DEPTH: f64 = 4.0;
/// Most box tests and curve comparisons for the crossings of one layer.
const CROSSING_WORK: usize = 5_000_000;
/// Most distances measured to tell the swallowed loops of one layer.
const DISTANCE_WORK: usize = 5_000_000;
/// Most loops of one contour that are swallowed one after the other.
const MOST_LOOPS: usize = 256;
/// A loop is swallowed when it lies at this share of the pen's reach from the drawing, on average, and nowhere farther than the
/// second. The edges of a counter or a gap that closes lie at the full reach.
const SWALLOWED: f64 = 0.98;
const SWALLOWED_MOST: f64 = 1.03;
/// A loop this small, in reaches of the pen, is swallowed too: the fit of the curves is no better.
const TINY: f64 = 0.3;

pub(super) struct InPlace {
    pub contours: Vec<Contour>,
    /// A stroke is thinner than the offset: its edges have changed sides.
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
        swallow(&mut out, ring, pen, &mut crossed, &mut distances);
        moved.push(out);
    }
    // An outline that grows can only close gaps and counters, which are then filled as they should be.
    let thin = (pen.x < 0.0 || pen.y < 0.0) && changed_sides(rings, &moved, &sides, &mut crossed);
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
    // The outlines with the fill on their left.
    let mut ink: Vec<(BezPath, Rect, f64)> = Vec::new();
    let mut edges: Vec<(Measured, Rect, f64)> = Vec::new();
    for (ring, side) in rings.iter().zip(sides).filter(|(r, s)| r.closed && **s != 0.0) {
        let path = ring.to_bez();
        ink.push((path.clone(), path.bounding_box(), *side));
        for piece in ring.segment_ends().filter_map(|j| ring.seg(j)).flat_map(|s| s.measured()) {
            if let Some(hull) = crossings::piece_hull(&piece) {
                edges.push((piece, hull, *side));
            }
        }
    }
    let ink = Ink { paths: ink, edges };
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
    /// How often the point is covered.
    fn depth(&self, p: Point) -> f64 {
        self.paths.iter().filter(|(_, b, _)| b.contains(p)).map(|(path, _, side)| f64::from(path.winding(p)) * side).sum()
    }

    /// How far it is from `p` along the unit vector `n` to where the point is covered no more than `least` times, at most `far`.
    fn until(&self, p: Point, n: Vec2, least: f64, far: f64) -> f64 {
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
            if depth <= least {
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
            ahead = f64::min(ahead, ink.until(p + out * NEAR, out, 0.0, far) + NEAR);
            behind = f64::min(behind, ink.until(p - out * NEAR, -out, 1.0, far) + NEAR);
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
fn swallow(ring: &mut Ring, drawn: &Ring, pen: Vec2, crossed: &mut usize, distances: &mut usize) {
    let Ok(before) = segment_crossing_pairs_within(&measured(drawn), crossed) else { return };
    let zone = Reach::of(drawn, pen);
    let count = ring.len();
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
        collapse(ring, &one);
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
    let (mut sum, mut seen) = (0.0, 0usize);
    let mut bounds: Option<Rect> = None;
    for step in 0..=one.nodes {
        let Some(segment) = segments.get((one.first + step) % count) else { continue };
        let (from, to) = (if step == 0 { one.from } else { 0.0 }, if step == one.nodes { one.to } else { 1.0 });
        for i in 0..POINTS {
            let Some(p) = place(segment, from + (to - from) * (i as f64 + 0.5) / POINTS as f64) else { continue };
            let Some(distance) = zone.distance(p, 2.0, work) else { return false };
            if distance > SWALLOWED_MOST {
                return false;
            }
            sum += distance;
            seen += 1;
            let p = zone.to * p;
            let own = Rect::from_points(p, p);
            bounds = Some(bounds.map_or(own, |b| b.union(own)));
        }
    }
    let size = bounds.map_or(0.0, |b| b.width().max(b.height()));
    seen > 0 && (sum <= SWALLOWED * seen as f64 || size < TINY)
}

/// Puts the nodes of a loop, with their handles, onto the point where it crosses itself.
fn collapse(ring: &mut Ring, one: &Loop) {
    let count = ring.len().max(1);
    let ends = |j: usize| ring.seg(j).map(|s| s.pieces());
    let (Some(first), Some(last)) = (ends(one.first), ends(one.last)) else { return };
    let Some(at) = place_of(&first, one.from).zip(place_of(&last, one.to)).map(|(a, b)| a.midpoint(b)) else { return };
    let (start, end) = (cut(&first, 0.0, one.from, at), cut(&last, one.to, 1.0, at));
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

/// Whether edges cross now that did not before, or a contour is turned inside out.
fn changed_sides(rings: &[Ring], moved: &[Ring], sides: &[f64], work: &mut usize) -> bool {
    let closed = || rings.iter().zip(moved).zip(sides).filter(|((r, _), s)| r.closed && **s != 0.0).map(|(pair, _)| pair);
    if closed().any(|(ring, moved)| moved.area() * ring.area().signum() <= 0.0) {
        return true;
    }
    let all = |which: &dyn Fn((&Ring, &Ring)) -> Vec<Vec<Measured>>| closed().flat_map(which).collect::<Vec<_>>();
    let (before, after) = (all(&|(ring, _)| measured(ring)), all(&|(_, moved)| measured(moved)));
    let (Ok(old), Ok(new)) = (segment_crossing_pairs_within(&before, work), segment_crossing_pairs_within(&after, work)) else { return false };
    let count = after.len();
    new.iter().filter(|p| is_crossing(p, &after)).any(|p| !was_there(p, &old, count, false) && !follows(p, &after))
}

/// Whether the two segments share an end: a crossing there is a trace of what was swallowed.
fn follows(pair: &SegmentCrossing, segments: &[Vec<Measured>]) -> bool {
    let ends = |j: usize| Some([segments.get(j)?.first()?.eval(0.0), segments.get(j)?.last()?.eval(1.0)]);
    let Some((a, b)) = ends(pair.a).zip(ends(pair.b)) else { return true };
    a.iter().any(|p| b.iter().any(|q| p.distance(*q) < 1e-6))
}
