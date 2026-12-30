//! How much of an offset each place of an outline takes, for [`super::offset_in_place`].
//!
//! An edge that goes inward takes all of the offset where the stroke is wide enough for it, and less where it is not, so that
//! [`KEPT`] of the width always stays. The share is a continuous function of the drawing: the same place of the outline moves
//! by nearly the same share in masters that are nearly alike.
//!
//! - The width at a place is the distance to the edge that faces it across the ink. An edge that turns away counts for less
//!   ([`FACING`]).
//! - A round end has no edge that faces its tip: there it is the radius of the end that counts.
//! - Along the outline the share changes gradually ([`STEEPEST`]), and along a line evenly.

use std::collections::HashSet;

use glyphcraft_geom::crossings::{SegmentCrossing, segment_crossing_pairs_within};
use glyphcraft_geom::{BezPath, Line, Piece as Measured, Point, Rect, Shape, Vec2, crossings};

use super::offset_in_place::measured;
use crate::contour::Ring;
use crate::stroker::{reach, unit};

/// The part of the width of a stroke that is left at least.
const KEPT: f64 = 0.2;
/// Edges face each other fully up to the first angle between them, in degrees, and not at all from the second on. The two edges at
/// one node meet there in any case: they face each other only where they are nearly parallel.
const FACING: (f64, f64) = (35.0, 70.0);
const FACING_AT_NODE: (f64, f64) = (10.0, 25.0);
/// The most of a segment that the edge at its end takes off it, as far as its widths go.
const TAKEN_OFF: f64 = 0.45;
/// The most by which the distance an edge moves changes along the outline, per unit of its length.
const STEEPEST: f64 = 0.3;
/// How far the outline turns from the tip of a round end to its sides, in degrees.
const ROUND_END: f64 = 75.0;
/// Most segments of a layer whose widths are measured: the work grows with their square.
pub(super) const MOST_MEASURED: usize = 3000;
/// A node whose directions differ by less is smooth, in degrees.
const SMOOTH_DEGREES: f64 = 6.0;
/// How far beside an edge the ink is looked at.
pub(super) const NEAR: f64 = 0.05;
const STEPS: usize = 10;

/// The shares along one segment, at even steps of its parameter.
pub(super) type Share = [f64; STEPS + 1];

pub(super) const ALL: Share = [1.0; STEPS + 1];

/// The share at the parameter `t`, and how fast it changes there.
pub(super) fn share_at(share: &Share, t: f64) -> (f64, f64) {
    let at = (t * STEPS as f64).clamp(0.0, STEPS as f64);
    let step = (at as usize).min(STEPS - 1);
    let (a, b) = (share.get(step).copied().unwrap_or(1.0), share.get(step + 1).copied().unwrap_or(1.0));
    (a + (b - a) * (at - step as f64), (b - a) * STEPS as f64)
}

pub(super) fn is_smooth(a: Vec2, b: Vec2) -> bool {
    turn(a, b).abs() < SMOOTH_DEGREES
}

fn turn(a: Vec2, b: Vec2) -> f64 {
    a.cross(b).atan2(a.dot(b)).to_degrees()
}

/// 0 up to `from`, 1 from `to` on, and evenly between them.
fn ramp(x: f64, from: f64, to: f64) -> f64 {
    ((x - from) / (to - from)).clamp(0.0, 1.0)
}

// ── The ink ─────────────────────────────────────────────────────────────────────────────────────

pub(super) struct Ink {
    paths: Vec<(BezPath, Rect, f64)>,
    edges: Vec<Edge>,
}

struct Edge {
    piece: Measured,
    hull: Rect,
    side: f64,
    ring: usize,
    segment: usize,
    /// Its part of the parameters of the segment.
    part: (f64, f64),
}

/// Where a ray leaves the ink.
pub(super) struct Hit {
    pub distance: f64,
    pub ring: usize,
    pub segment: usize,
    pub t: f64,
    /// The direction of the edge there, and its outward side.
    pub along: Vec2,
    pub k: f64,
}

impl Ink {
    /// The closed ones of `rings`; `sides` says on which side of each the fill is.
    pub fn of(rings: &[Ring], sides: &[f64]) -> Ink {
        let mut ink = Ink { paths: Vec::new(), edges: Vec::new() };
        for (at, (ring, side)) in rings.iter().zip(sides).enumerate().filter(|(_, (r, s))| r.closed && **s != 0.0) {
            let path = ring.to_bez();
            let bounds = path.bounding_box();
            ink.paths.push((path, bounds, *side));
            for segment in ring.segment_ends() {
                let pieces = ring.seg(segment).map(|s| s.measured()).unwrap_or_default();
                let count = pieces.len().max(1) as f64;
                for (i, piece) in pieces.into_iter().enumerate() {
                    if let Some(hull) = crossings::piece_hull(&piece) {
                        let part = (i as f64 / count, 1.0 / count);
                        ink.edges.push(Edge { piece, hull, side: *side, ring: at, segment, part });
                    }
                }
            }
        }
        ink
    }

    /// How often the point is covered.
    pub fn depth(&self, p: Point) -> f64 {
        self.paths.iter().filter(|(_, b, _)| b.contains(p)).map(|(path, _, side)| f64::from(path.winding(p)) * side).sum()
    }

    /// Where the ray from `p` along the unit vector `n` first gets to a place covered `most` times or less, no farther than `far`.
    pub fn leaves(&self, p: Point, n: Vec2, far: f64, most: f64) -> Option<Hit> {
        let ray = Line::new(p, p + n * far);
        let reach = Rect::from_points(ray.p0, ray.p1).inflate(1e-6, 1e-6);
        let mut hits: Vec<(f64, Hit)> = Vec::new();
        for Edge { piece, hull, side, ring, segment, part } in &self.edges {
            if hull.x0 > reach.x1 || hull.x1 < reach.x0 || hull.y0 > reach.y1 || hull.y1 < reach.y0 {
                continue;
            }
            for (t, u) in crossings::line_piece_crossings(piece, ray) {
                let Some(along) = unit(piece.eval((t + 1e-3).min(1.0)) - piece.eval((t - 1e-3).max(0.0))) else { continue };
                let step = if along.cross(n) > 0.0 { *side } else { -side };
                hits.push((step, Hit { distance: u * far, ring: *ring, segment: *segment, t: part.0 + t * part.1, along, k: -side }));
            }
        }
        hits.sort_by(|a, b| a.1.distance.total_cmp(&b.1.distance));
        let mut depth = self.depth(p);
        hits.into_iter()
            .find(|(step, _)| {
                depth += step;
                depth <= most
            })
            .map(|(_, hit)| hit)
    }
}

/// How far the edge at `hit` goes against the direction `n`, in which the ray came to it, with `share` of the offset.
pub(super) fn comes_nearer(hit: &Hit, n: Vec2, pen: Vec2, share: f64) -> f64 {
    let out = reach(hit.along, Vec2::new(1.0, 1.0), hit.k);
    // An edge along the ray would come nearer without limit.
    -reach(hit.along, pen, hit.k).dot(out) * share / out.dot(n).max(0.3)
}

// ── Shares ──────────────────────────────────────────────────────────────────────────────────────

/// A place on an outline, at a step of a segment.
struct Place {
    p: Point,
    along: Vec2,
    /// The unit vector away from the ink.
    out: Vec2,
    /// How far the whole offset takes the edge inward.
    takes: f64,
    share: f64,
}

/// The shares of the segments of each ring by their end nodes. `covered` says which segments lie inside other ink: they have none
/// of their own. `work`: box tests and curve comparisons for the crossings of the rings.
pub(super) fn shares(rings: &[Ring], sides: &[f64], covered: &[Vec<bool>], pen: Vec2, work: &mut usize) -> Vec<Vec<Share>> {
    let mut out: Vec<Vec<Share>> = rings.iter().map(|r| vec![ALL; r.len()]).collect();
    if (pen.x >= 0.0 && pen.y >= 0.0) || rings.iter().map(Ring::len).sum::<usize>() > MOST_MEASURED {
        return out;
    }
    let ink = Ink::of(rings, sides);
    let most = pen.x.abs().max(pen.y.abs());
    for (at, ((ring, side), out)) in rings.iter().zip(sides).zip(&mut out).enumerate().filter(|(_, ((r, s), _))| r.closed && **s != 0.0) {
        let is_covered = |j: usize| covered.get(at).and_then(|c| c.get(j)).copied().unwrap_or(false);
        // Inside other ink, edges that cross are not the two sides of one stroke: they belong to two that overlap, as in the notch
        // of a W.
        let apart = |p: &&SegmentCrossing| ring.next(p.a) != Some(p.b) && ring.next(p.b) != Some(p.a);
        let crossing: HashSet<(usize, usize)> = segment_crossing_pairs_within(&measured(ring), work)
            .map(|pairs| pairs.iter().filter(apart).flat_map(|p| [(p.a, p.b), (p.b, p.a)]).collect())
            .unwrap_or_default();
        let mut segments: Vec<Vec<Place>> = (0..ring.len()).map(|j| places(ring, j, pen, -side, is_covered)).collect();
        for (j, place) in segments.iter_mut().enumerate().flat_map(|(j, places)| places.iter_mut().map(move |place| (j, place))) {
            place.share = by_width(
                place,
                &ink,
                pen,
                most,
                |hit| hit.ring == at && crossing.contains(&(j, hit.segment)),
                |hit| hit.ring == at && (ring.next(j) == Some(hit.segment) || ring.next(hit.segment) == Some(j)),
            );
        }
        by_round_ends(ring, &mut segments, *side, most);
        let lines: Vec<bool> = (0..ring.len()).map(|j| ring.seg(j).is_some_and(|s| !s.is_curve())).collect();
        for _ in 0..3 {
            gradual(ring, &mut segments, most);
            for (places, _) in segments.iter_mut().zip(&lines).filter(|(_, line)| **line) {
                even(places);
            }
        }
        gradual(ring, &mut segments, most);
        for (out, places) in out.iter_mut().zip(&segments) {
            for (to, place) in out.iter_mut().zip(places) {
                *to = place.share;
            }
        }
    }
    out
}

/// How much the edge at the other side of node `j` takes off the edge that arrives there in the direction `a` and goes on in `b`: that
/// piece of it is gone, however thin it is.
fn taken_off(a: Vec2, b: Vec2, pen: Vec2, k: f64) -> f64 {
    let angle = turn(a, b) * -k;
    let takes = -reach(b, pen, k).dot(reach(b, Vec2::new(1.0, 1.0), k));
    takes.max(0.0) * ramp(angle, 30.0, 60.0) * ramp(180.0 - angle, 30.0, 60.0) / angle.to_radians().sin().max(0.5)
}

fn places(ring: &Ring, j: usize, pen: Vec2, k: f64, covered: impl Fn(usize) -> bool) -> Vec<Place> {
    let Some(seg) = ring.seg(j) else { return Vec::new() };
    let pieces = seg.measured();
    let count = pieces.len();
    let at = |t: f64| -> Option<(Point, Vec2)> {
        let at = t * count as f64;
        let piece = (at as usize).min(count.checked_sub(1)?);
        let (piece, t) = (pieces.get(piece)?, at - piece as f64);
        Some((piece.eval(t), unit(piece.eval((t + 0.01).min(1.0)) - piece.eval((t - 0.01).max(0.0)))?))
    };
    // Beside the nodes, where it is clear which edge a place is on, and past what the edges at the ends take off.
    let length = pieces.iter().map(|p| p.eval(0.0).distance(p.eval(0.5)) + p.eval(0.5).distance(p.eval(1.0))).sum::<f64>().max(1.0);
    let before = ring.prev(j).filter(|_| !covered(ring.prev(j).unwrap_or(j))).and_then(|i| ring.tangent_in(i).zip(ring.tangent_out(i)));
    let after = ring.next(j).filter(|next| !covered(*next)).and_then(|_| ring.tangent_in(j).zip(ring.tangent_out(j)));
    let from = before.map_or(0.0, |(a, b)| taken_off(-b, -a, pen, -k)) / length;
    let to = after.map_or(0.0, |(a, b)| taken_off(a, b, pen, k)) / length;
    let steps = (0..=STEPS).map(|i| (i as f64 / STEPS as f64).clamp(from.clamp(0.02, TAKEN_OFF), 1.0 - to.clamp(0.02, TAKEN_OFF)));
    let place = |t: f64| {
        let (p, along) = at(t).unwrap_or((seg.to, Vec2::ZERO));
        let out = reach(along, Vec2::new(1.0, 1.0), k);
        Place { p, along, out, takes: -reach(along, pen, k).dot(out), share: 1.0 }
    };
    steps.map(place).collect()
}

/// The share for which the ink is wide enough at a place; `crosses` and `at_node` say whether an edge crosses
/// that of the place, and whether it meets it in a node.
fn by_width(place: &Place, ink: &Ink, pen: Vec2, most: f64, crosses: impl Fn(&Hit) -> bool, at_node: impl Fn(&Hit) -> bool) -> f64 {
    if place.takes <= 0.0 {
        return 1.0;
    }
    // Inside other ink it is the stroke itself that counts.
    let outside = ink.depth(place.p + place.out * NEAR).max(0.0);
    let far = 2.0 * most / (1.0 - KEPT) / 0.7;
    let Some(hit) = ink.leaves(place.p - place.out * NEAR, -place.out, far, outside).filter(|hit| outside < 1.0 || !crosses(hit)) else { return 1.0 };
    let both = place.takes + comes_nearer(&hit, -place.out, pen, 1.0).max(0.0);
    let (from, to) = if at_node(&hit) { FACING_AT_NODE } else { FACING };
    let facing = 1.0 - ramp(turn(reach(hit.along, Vec2::new(1.0, 1.0), hit.k), -place.out).abs(), from, to);
    1.0 - facing * (1.0 - ((1.0 - KEPT) * (hit.distance + NEAR) / both).min(1.0))
}

/// Lowers the shares at the tips of round ends: the outline turns there, on both sides without a corner, by [`ROUND_END`].
fn by_round_ends(ring: &Ring, segments: &mut [Vec<Place>], side: f64, most: f64) {
    let count = segments.len();
    let corner = |j: usize| !ring.tangent_in(j).zip(ring.tangent_out(j)).is_some_and(|(a, b)| is_smooth(a, b));
    // The radius that an arc from the place has, as it goes in the direction `way`.
    let radius = |segments: &[Vec<Place>], j: usize, i: usize, forward: bool| -> Option<f64> {
        let start = segments.get(j)?.get(i)?;
        let (mut j, mut i) = (j, i);
        let (mut turned, mut way, mut before) = (0.0, 0.0, start);
        while way < 4.0 * most {
            (j, i) = match (forward, i) {
                (true, i) if i < STEPS => (j, i + 1),
                (true, _) if corner(j) => return None,
                (true, _) => ((j + 1) % count, 0),
                (false, i) if i > 0 => (j, i - 1),
                (false, _) if corner((j + count - 1) % count) => return None,
                (false, _) => ((j + count - 1) % count, STEPS),
            };
            let next = segments.get(j)?.get(i)?;
            let by = side * if forward { turn(before.along, next.along) } else { turn(next.along, before.along) };
            if turned + by >= ROUND_END {
                let end = before.p.lerp(next.p, (ROUND_END - turned) / by);
                return Some((start.p - end).dot(start.out).max(0.0) / (1.0 - ROUND_END.to_radians().cos()));
            }
            turned += by;
            way += before.p.distance(next.p).max(1e-3);
            before = next;
        }
        None
    };
    let mut limits: Vec<(usize, usize, f64)> = Vec::new();
    for (j, places) in segments.iter().enumerate() {
        for (i, place) in places.iter().enumerate().filter(|(_, place)| place.takes > 0.0) {
            if let (Some(a), Some(b)) = (radius(segments, j, i, true), radius(segments, j, i, false)) {
                limits.push((j, i, (1.0 - KEPT) * a.max(b) / place.takes));
            }
        }
    }
    for (j, i, limit) in limits {
        if let Some(place) = segments.get_mut(j).and_then(|places| places.get_mut(i)) {
            place.share = place.share.min(limit);
        }
    }
}

/// How far the shares on both sides of a node may be apart: where the edges are nearly parallel, the node would go far along them.
fn apart(ring: &Ring, j: usize) -> f64 {
    let Some(angle) = ring.tangent_in(j).zip(ring.tangent_out(j)).map(|(a, b)| turn(a, b).abs()) else { return 1.0 };
    if angle < SMOOTH_DEGREES { 0.0 } else { 0.5 * angle.min(90.0).to_radians().sin() + ramp(angle, 60.0, 85.0) }
}

/// Lowers the shares so that they change no faster than [`STEEPEST`] along the ring.
fn gradual(ring: &Ring, segments: &mut [Vec<Place>], most: f64) {
    let count = segments.len();
    let mut order: Vec<(usize, usize, f64)> = Vec::with_capacity(count * (STEPS + 1));
    let mut before: Option<Point> = None;
    for (j, places) in segments.iter().enumerate() {
        for (i, place) in places.iter().enumerate() {
            let step = if i == 0 { apart(ring, (j + count - 1) % count) } else { 0.0 };
            // The first place is as far from the last as the node between them allows.
            let way = if i == 0 { 0.0 } else { before.map_or(0.0, |b| b.distance(place.p)) };
            order.push((j, i, step + STEEPEST * way / most));
            before = Some(place.p);
        }
    }
    let mut values: Vec<f64> = segments.iter().flatten().map(|p| p.share).collect();
    let len = values.len();
    for at in 0..2 * len {
        let (at, last) = (at % len, (at + len - 1) % len);
        if let (Some(from), Some((_, _, step))) = (values.get(last).copied(), order.get(at))
            && let Some(to) = values.get_mut(at)
        {
            *to = to.min(from + step);
        }
    }
    for at in (0..2 * len).rev() {
        let (at, next) = (at % len, (at + 1) % len);
        if let (Some(from), Some((_, _, step))) = (values.get(next).copied(), order.get(next))
            && let Some(to) = values.get_mut(at)
        {
            *to = to.min(from + step);
        }
    }
    for (place, value) in segments.iter_mut().flatten().zip(values) {
        place.share = value;
    }
}

/// Makes the share change evenly along a line, as large as it can be without being too large anywhere.
fn even(places: &mut [Place]) {
    let last = places.len().saturating_sub(1).max(1) as f64;
    if places.iter().all(|p| p.share >= 1.0) {
        return;
    }
    // With the change `d` from end to end, the most that fits at the start.
    let start = |d: f64| places.iter().enumerate().map(|(i, p)| p.share - d * i as f64 / last).fold(1.0 - d.max(0.0), f64::min);
    let good = |d: f64| 2.0 * start(d) + d - 0.5 * d * d;
    // The best change: a concave function of it.
    let (mut low, mut high) = (-1.0, 1.0);
    for _ in 0..40 {
        let (a, b) = (low + (high - low) / 3.0, high - (high - low) / 3.0);
        if good(a) < good(b) { low = a } else { high = b }
    }
    let d = (low + high) / 2.0;
    let from = start(d);
    for (i, place) in places.iter_mut().enumerate() {
        place.share = (from + d * i as f64 / last).clamp(0.0, 1.0);
    }
}
