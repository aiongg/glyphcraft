//! Stem detection (M13.24; M13.19, M13.34, M13.35 and M13.36 use it).
//!
//! A stem is a pair of roughly parallel, opposite-facing straight or nearly straight stretches of
//! outline with ink between them: the vertical bars of `H`, the horizontal bar of `e`, the
//! diagonals of `V`. For curves the detector also reports the thickest horizontal and vertical
//! cross-sections (the sides of `o`), flagged as round.
//!
//! How stems are found:
//!
//! - **Straight stems.** Every line, and every curve whose control points lie within
//!   [`STRAIGHT_TOLERANCE`] of its chord, is an edge. Two edges within `angle_tolerance` of
//!   parallel form a stem when their stretches overlap by at least `min_length`, the distance
//!   between them is in range and no longer than the overlap (so the top and bottom of a tall bar
//!   are not a stem), the area between them is ink at nine sample points, and just outside each
//!   edge it is not. Edges of one stem split by a junction (the right side of `H`'s left bar,
//!   cut by the crossbar) give one stem.
//! - **Round stems.** At each point of a curve where the tangent is vertical (or horizontal), a
//!   ray goes into the ink at right angles to the tangent. The outline it meets first is the far
//!   side, if its tangent there is within [`ROUND_PARTNER_DEGREES`] of the near side's. The two
//!   measurements of one bowl side (from outside in and from inside out) give one stem, the
//!   thicker. A point where a curve continues a straight edge belongs to that edge's stem.
//!
//! Contours that overlap or touch are joined first ([`joined`]), so a letter made of overlapping shapes has the stems of
//! the same letter in one piece: a side of a stem is not lost where another shape lies over its middle. Only contours whose
//! boxes touch are joined with each other, at most [`MAX_JOINED`] points at once.
//!
//! Ink is the nonzero fill of the closed contours. Open contours have no inside, so they take no
//! part. The work is bounded: at most [`MAX_EDGES`] edges are paired (the longest), and the ink
//! tests stop after [`MAX_WORK`] segment visits, returning the stems found so far. A caller that
//! runs many detections (a filter over many glyphs) also passes its own budget, which every
//! detection and every join draws from.

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::{
    BezPath, CubicBez, Line, ParamCurve, ParamCurveExtrema, ParamCurveNearest, PathEl, PathSeg, Point, QuadBez, Rect, Shape, Vec2,
};
use kurbo::ParamCurveDeriv;

use crate::{Contour, OpenPaths, OverlapOptions, contours_from_bez, remove_overlap};

/// Most stems reported for one outline.
pub const MAX_STEMS: usize = 10_000;
/// Most straight edges paired with each other; beyond it the longest are kept.
pub const MAX_EDGES: usize = 4_096;
/// Most segment visits the ink tests and rays of one detection make.
pub const MAX_WORK: usize = 50_000_000;
/// A curve whose control points lie this close to its chord, in font units, is an edge.
pub const STRAIGHT_TOLERANCE: f64 = 1.0;
/// The far side of a round stem may lean this far from the near side, in degrees.
pub const ROUND_PARTNER_DEGREES: f64 = 30.0;
/// Most points of contours lying over each other that are joined before their stems are looked for. Joining takes far more
/// than twice as long for twice the points ([`join_cost`]).
pub const MAX_JOINED: usize = 600;
/// Most contours of an outline that is joined.
const MAX_JOINED_CONTOURS: usize = 2_000;
/// Boxes of contours this close, in font units, touch.
const TOUCHING: f64 = 0.01;
/// How far beside an edge the ink tests look, in font units.
const PROBE: f64 = 0.5;
/// A part this close to a stem's edge, in font units, carries it.
const ON_SIDE: f64 = 1.0;
/// Two widths this close, in font units, are the same stem's.
const SAME_WIDTH: f64 = 0.5;

/// Which way a stem runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StemDirection {
    /// Runs up and down: its width is measured horizontally.
    Vertical,
    /// Runs left and right: its width is measured vertically.
    Horizontal,
    /// Any other angle: its width is measured at right angles to it.
    Diagonal,
}

/// One stem.
#[derive(Clone, Debug, PartialEq)]
pub struct Stem {
    pub direction: StemDirection,
    /// The two edges, as the parts of the outline that face each other; `first` is the left (or
    /// lower) edge. A round stem's edges have no length: each is the point where the width was
    /// measured.
    pub first: Line,
    pub second: Line,
    /// The distance between the edges, in font units.
    pub width: f64,
    /// Measured across curves (the sides of `o`), not between straight edges.
    pub round: bool,
}

impl Stem {
    /// How far across the stem `p` lies, from 0 at the first edge to 1 at the second; `None` for a point that is not
    /// between the edges, and for a diagonal or a round stem.
    pub fn across(&self, p: Point) -> Option<f64> {
        if self.round || self.direction == StemDirection::Diagonal {
            return None;
        }
        // Along the stem, then across it.
        let turned = |q: Point| if self.direction == StemDirection::Horizontal { (q.x, q.y) } else { (q.y, q.x) };
        let (along, side) = turned(p);
        let ends = [self.first.p0, self.first.p1, self.second.p0, self.second.p1].map(|q| turned(q).0);
        let (low, high) = ends.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(*v), h.max(*v)));
        if !(low..=high).contains(&along) {
            return None;
        }
        let at = |edge: &Line| {
            let ((s0, v0), (s1, v1)) = (turned(edge.p0), turned(edge.p1));
            ((s1 - s0).abs() > 1e-9).then(|| v0 + (v1 - v0) * (along - s0) / (s1 - s0))
        };
        let (a, b) = (at(&self.first)?, at(&self.second)?);
        (a < side && side < b).then(|| (side - a) / (b - a))
    }
}

/// What [`detect_stems`] reports.
#[derive(Clone, Debug, PartialEq)]
pub struct StemOptions {
    /// Narrowest and widest stem, in font units.
    pub min_width: f64,
    pub max_width: f64,
    /// Shortest overlap of the two edges, in font units.
    pub min_length: f64,
    /// How far from parallel two edges may be, in degrees.
    pub angle_tolerance: f64,
    /// Report only stems running this way; `None`: every direction.
    pub direction: Option<StemDirection>,
}

impl Default for StemOptions {
    fn default() -> Self {
        Self { min_width: 1.0, max_width: 1_000.0, min_length: 10.0, angle_tolerance: 5.0, direction: None }
    }
}

/// The stems of `outline` (closed contours, resolved), widest overlap first, at most
/// [`MAX_STEMS`]. Round stems come after the straight ones, thickest first.
pub fn detect_stems(outline: &BezPath, options: &StemOptions) -> Vec<Stem> {
    let joined = joined(outline);
    let outline = joined.as_ref().unwrap_or(outline);
    let parts = parts_of_bez(outline);
    find(&parts, outline, options).into_iter().map(|f| f.stem).collect()
}

/// The closed subpaths of `outline` as one shape in which nothing overlaps or touches; `None` when they are that already,
/// and when they cannot be joined. Subpaths that lie over each other with more than [`MAX_JOINED`] points stay as they are.
pub fn joined(outline: &BezPath) -> Option<BezPath> {
    let (mut out, mut work) = (BezPath::new(), usize::MAX);
    for contour in join(&contours_from_bez(outline), &mut work)? {
        out.extend(contour.to_bez().ok()?);
    }
    Some(out)
}

/// What joining `points` points, handles included, takes from a work budget, in the segment visits of the ink tests. A
/// union follows and orders every line that is open at each point, so many points count with their cube. It is at least
/// what `what_a_unit_of_work_takes` measures for squares, meshes and ovals, and close to it for the slowest of them.
fn join_cost(points: usize) -> usize {
    points.saturating_mul(700).saturating_add(points.saturating_pow(3) / 30)
}

/// [`joined`] on contours. Each join is paid from `work` before it is made; `work` is left at 0 when it does not suffice.
pub(crate) fn join(contours: &[Contour], work: &mut usize) -> Option<Vec<Contour>> {
    let closed: Vec<&Contour> = contours.iter().filter(|c| c.closed && c.nodes.len() > 1).collect();
    if closed.len() > MAX_JOINED_CONTOURS {
        return None;
    }
    // A shape without overlaps comes back with the contours and the points it had. The points alone do not tell: a bar
    // that only touches two stems leaves the same ones.
    let points = |list: &[Contour]| {
        let mut keys: Vec<(i64, i64)> = list.iter().flat_map(|c| &c.nodes).map(|n| key(n.point)).collect();
        keys.sort_unstable();
        (list.len(), keys)
    };
    let mut out = Vec::with_capacity(closed.len());
    let mut changed = false;
    for group in touching(&closed) {
        let group: Vec<Contour> = group.into_iter().cloned().collect();
        let count: usize = group.iter().map(|c| c.nodes.len()).sum();
        if count > MAX_JOINED {
            out.extend(group);
            continue;
        }
        let Some(left) = work.checked_sub(join_cost(count)) else {
            *work = 0;
            return None;
        };
        *work = left;
        match remove_overlap(&group, OverlapOptions { grid: 0.0, open_paths: OpenPaths::Remove }) {
            Ok(one) if !one.is_empty() && points(&one) != points(&group) => {
                changed = true;
                out.extend(one);
            }
            _ => out.extend(group),
        }
    }
    changed.then_some(out)
}

/// `contours` in groups whose boxes touch, directly or through others: only those can lie over each other.
fn touching<'c>(contours: &[&'c Contour]) -> Vec<Vec<&'c Contour>> {
    let mut groups: Vec<(Rect, Vec<&'c Contour>)> = Vec::new();
    for &contour in contours {
        let Some(mut area) = glyphcraft_geom::bounds(contour.nodes.iter().map(|n| n.point)) else { continue };
        let mut members = Vec::new();
        // What a group brings in may reach a group looked at before.
        loop {
            let near =
                |b: &Rect| b.x0 <= area.x1 + TOUCHING && area.x0 <= b.x1 + TOUCHING && b.y0 <= area.y1 + TOUCHING && area.y0 <= b.y1 + TOUCHING;
            let Some(at) = groups.iter().position(|(b, _)| near(b)) else { break };
            let (b, more) = groups.swap_remove(at);
            area = area.union(b);
            members.extend(more);
        }
        members.push(contour);
        groups.push((area, members));
    }
    groups.into_iter().map(|(_, members)| members).collect()
}

/// The parts that carry the edge `edge` of a stem that was found on another drawing of the same shape.
pub(crate) fn sides_on(edge: &Line, round: bool, parts: &[Part]) -> Vec<Side> {
    if round {
        let near = parts.iter().enumerate().map(|(i, part)| (i, part.seg.nearest(edge.p0, 1e-3)));
        let best = near.min_by(|a, b| a.1.distance_sq.total_cmp(&b.1.distance_sq));
        return best.filter(|(_, n)| n.distance_sq <= ON_SIDE * ON_SIDE).map(|(i, n)| Side::At(i, n.t)).into_iter().collect();
    }
    let d = edge.p1 - edge.p0;
    let len = d.hypot();
    if len <= 0.0 {
        return Vec::new();
    }
    let u = d / len;
    let on = |part: &Part| {
        let (a, b) = (part.seg.start() - edge.p0, part.seg.end() - edge.p0);
        let (x, y) = (a.dot(u), b.dot(u));
        straight(&part.seg) && a.cross(u).abs() <= ON_SIDE && b.cross(u).abs() <= ON_SIDE && x.max(y).min(len) - x.min(y).max(0.0) > ON_SIDE
    };
    parts.iter().enumerate().filter(|(_, part)| on(part)).map(|(i, _)| Side::Edge(i)).collect()
}

/// One Bézier piece of an outline, with the outline's nodes at its ends when the caller knows
/// them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Part {
    pub seg: PathSeg,
    pub contour: usize,
    /// The node the piece starts and ends at; `None` for a point between the pieces of a
    /// quadratic spline, or when the outline came as a plain path.
    pub start: Option<usize>,
    pub end: Option<usize>,
}

/// Where one side of a stem lies on the outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Side {
    /// A whole straight part.
    Edge(usize),
    /// A point of a curved part, at parameter `t`.
    At(usize, f64),
}

/// A stem and the parts it was measured between: `sides[0]` holds `first`'s.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub stem: Stem,
    pub sides: [Vec<Side>; 2],
    /// The length over which the edges face each other; zero for a round stem.
    pub overlap: f64,
}

/// The pieces of the closed subpaths of `path`; nothing when a coordinate is not finite.
fn parts_of_bez(path: &BezPath) -> Vec<Part> {
    let mut out = Vec::new();
    let mut contour = 0usize;
    let mut started = false;
    let (mut first, mut last) = (Point::ZERO, Point::ZERO);
    let mut pending: Vec<PathSeg> = Vec::new();
    for el in path.elements() {
        if out.len() + pending.len() >= crate::MAX_SEGMENTS {
            break;
        }
        let seg = match *el {
            PathEl::MoveTo(p) => {
                // An open subpath has no inside: its pieces are dropped.
                pending.clear();
                if started {
                    contour += 1;
                }
                started = true;
                first = p;
                last = p;
                continue;
            }
            PathEl::LineTo(p) => PathSeg::Line(Line::new(last, p)),
            PathEl::QuadTo(a, p) => PathSeg::Quad(QuadBez::new(last, a, p)),
            PathEl::CurveTo(a, b, p) => PathSeg::Cubic(CubicBez::new(last, a, b, p)),
            PathEl::ClosePath => {
                if last.distance(first) > 0.0 {
                    pending.push(PathSeg::Line(Line::new(last, first)));
                }
                last = first;
                out.extend(pending.drain(..).map(|seg| Part { seg, contour, start: None, end: None }));
                continue;
            }
        };
        last = seg.end();
        pending.push(seg);
    }
    if out.iter().any(|p| !finite(&p.seg)) {
        return Vec::new();
    }
    out
}

fn finite(seg: &PathSeg) -> bool {
    let ok = |p: Point| p.x.is_finite() && p.y.is_finite();
    match seg {
        PathSeg::Line(l) => ok(l.p0) && ok(l.p1),
        PathSeg::Quad(q) => ok(q.p0) && ok(q.p1) && ok(q.p2),
        PathSeg::Cubic(c) => ok(c.p0) && ok(c.p1) && ok(c.p2) && ok(c.p3),
    }
}

/// Answers whether points are ink, within a budget of segment visits.
pub(crate) struct Ink<'a> {
    path: &'a BezPath,
    cost: usize,
    left: usize,
    /// A spend was refused: the budget ran out.
    short: bool,
}

impl<'a> Ink<'a> {
    /// The fill of `path`, for at most `left` segment visits.
    pub(crate) fn new(path: &'a BezPath, left: usize) -> Self {
        Self { path, cost: path.elements().len().max(1), left, short: false }
    }

    /// The segment visits that are left; 0 when one was refused.
    pub(crate) fn left(&self) -> usize {
        if self.short { 0 } else { self.left }
    }

    /// Whether `p` is ink; `None` once the budget is spent.
    pub(crate) fn at(&mut self, p: Point) -> Option<bool> {
        self.spend(self.cost)?;
        Some(self.path.winding(p) != 0)
    }

    pub(crate) fn spend(&mut self, n: usize) -> Option<()> {
        let left = self.left.checked_sub(n);
        self.short |= left.is_none();
        self.left = left?;
        Some(())
    }
}

/// A straight part.
#[derive(Clone, Copy, Debug)]
struct Edge {
    part: usize,
    a: Point,
    b: Point,
    /// The unit direction from `a` to `b`.
    u: Vec2,
    len: f64,
}

/// A straight stem before edges split by junctions are merged.
struct Pair {
    direction: StemDirection,
    /// The stem's run direction (unit) and its normal, pointing from the first edge to the
    /// second.
    u: Vec2,
    sides: [(usize, Line); 2],
    width: f64,
    overlap: f64,
}

/// The stems of the outline made of `parts`, whose ink is the nonzero fill of `ink`.
pub(crate) fn find(parts: &[Part], ink: &BezPath, options: &StemOptions) -> Vec<Found> {
    let mut work = usize::MAX;
    find_within(parts, ink, options, &mut work)
}

/// [`find`] drawing its segment visits from `work` as well (at most [`MAX_WORK`] of them). When
/// `work` runs out it is left at 0 and the stems found so far are returned.
pub(crate) fn find_within(parts: &[Part], ink: &BezPath, options: &StemOptions, work: &mut usize) -> Vec<Found> {
    find_short(parts, ink, options, 1.0, work)
}

/// [`find_within`] for stems whose two sides run beside each other for at least `ratio` times their width: a crossbar cuts
/// the side of a heavy stem into pieces shorter than the stem is wide.
pub(crate) fn find_short(parts: &[Part], ink: &BezPath, options: &StemOptions, ratio: f64, work: &mut usize) -> Vec<Found> {
    let start = (*work).min(MAX_WORK);
    let mut ink = Ink::new(ink, start);
    let found = find_with(parts, &mut ink, options, ratio);
    *work = if ink.short && start == *work { 0 } else { work.saturating_sub(start.saturating_sub(ink.left)) };
    found
}

fn find_with(parts: &[Part], ink: &mut Ink, options: &StemOptions, ratio: f64) -> Vec<Found> {
    let Some(o) = sane(options) else { return Vec::new() };
    let sin_tol = o.angle_tolerance.to_radians().sin();

    let mut edges: Vec<Edge> = parts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let (a, b) = (p.seg.start(), p.seg.end());
            let len = a.distance(b);
            (len >= o.min_length.max(1e-6) && straight(&p.seg)).then(|| Edge { part: i, a, b, u: (b - a) / len, len })
        })
        .collect();
    if edges.len() > MAX_EDGES {
        edges.sort_by(|x, y| y.len.total_cmp(&x.len));
        edges.truncate(MAX_EDGES);
    }

    let mut pairs = Vec::new();
    'outer: for (i, a) in edges.iter().enumerate() {
        for b in edges.iter().skip(i + 1) {
            match pair(a, b, &o, ratio, sin_tol, ink) {
                Ok(Some(p)) => pairs.push(p),
                Ok(None) => {}
                Err(()) => break 'outer,
            }
            if pairs.len() >= MAX_STEMS {
                break 'outer;
            }
        }
    }
    let mut found = merge(pairs);
    found.sort_by(|x, y| y.overlap.total_cmp(&x.overlap));

    let mut round = round_stems(parts, &edges, &o, sin_tol, ink);
    round.sort_by(|x, y| y.stem.width.total_cmp(&x.stem.width));
    found.extend(dedupe_round(round));
    found.truncate(MAX_STEMS);
    found
}

/// The options with finite values in order; `None` when they admit no stem.
fn sane(o: &StemOptions) -> Option<StemOptions> {
    let ok = [o.min_width, o.max_width, o.min_length, o.angle_tolerance].iter().all(|v| v.is_finite());
    let out = StemOptions {
        min_width: o.min_width.max(0.0),
        max_width: o.max_width.min(crate::MAX_COORDINATE * 2.0),
        min_length: o.min_length.max(0.0),
        angle_tolerance: o.angle_tolerance.clamp(0.0, 45.0),
        direction: o.direction,
    };
    (ok && out.min_width <= out.max_width).then_some(out)
}

/// Whether `seg` is a line or a curve that keeps within [`STRAIGHT_TOLERANCE`] of its chord.
pub(crate) fn straight(seg: &PathSeg) -> bool {
    let near = |a: Point, b: Point, ctrl: &[Point]| {
        let len = a.distance(b);
        if len <= 0.0 {
            return false;
        }
        let u = (b - a) / len;
        ctrl.iter().all(|c| {
            let v = *c - a;
            let along = v.dot(u);
            v.cross(u).abs() <= STRAIGHT_TOLERANCE && (-STRAIGHT_TOLERANCE..=len + STRAIGHT_TOLERANCE).contains(&along)
        })
    };
    match seg {
        PathSeg::Line(_) => true,
        PathSeg::Quad(q) => near(q.p0, q.p2, &[q.p1]),
        PathSeg::Cubic(c) => near(c.p0, c.p3, &[c.p1, c.p2]),
    }
}

fn classify(u: Vec2, sin_tol: f64) -> StemDirection {
    if u.x.abs() <= sin_tol {
        StemDirection::Vertical
    } else if u.y.abs() <= sin_tol {
        StemDirection::Horizontal
    } else {
        StemDirection::Diagonal
    }
}

/// The stem between edges `a` and `b`, if they make one. `Err` when the work budget is spent.
fn pair(a: &Edge, b: &Edge, o: &StemOptions, ratio: f64, sin_tol: f64, ink: &mut Ink) -> Result<Option<Pair>, ()> {
    if a.u.cross(b.u).abs() > sin_tol {
        return Ok(None);
    }
    let ub = if a.u.dot(b.u) >= 0.0 { b.u } else { -b.u };
    let sum = a.u + ub;
    let s = sum.hypot();
    if s <= 0.0 {
        return Ok(None);
    }
    let u = sum / s;
    let direction = classify(u, sin_tol);
    if o.direction.is_some_and(|d| d != direction) {
        return Ok(None);
    }
    let proj = |p: Point| p.to_vec2().dot(u);
    let span = |e: &Edge| {
        let (x, y) = (proj(e.a), proj(e.b));
        (x.min(y), x.max(y))
    };
    let ((a0, a1), (b0, b1)) = (span(a), span(b));
    let (lo, hi) = (a0.max(b0), a1.min(b1));
    let overlap = hi - lo;
    if overlap < o.min_length || overlap <= 0.0 {
        return Ok(None);
    }
    let at = |e: &Edge, s: f64| {
        let (p0, p1) = (proj(e.a), proj(e.b));
        let den = p1 - p0;
        if den.abs() < 1e-12 { e.a } else { e.a.lerp(e.b, (s - p0) / den) }
    };
    let n = Vec2::new(-u.y, u.x);
    let w0 = (at(b, lo) - at(a, lo)).dot(n);
    let w1 = (at(b, hi) - at(a, hi)).dot(n);
    if w0 * w1 <= 0.0 {
        return Ok(None);
    }
    let width = (w0.abs() + w1.abs()) / 2.0;
    if width < o.min_width || width > o.max_width || width * ratio > overlap {
        return Ok(None);
    }
    for f in [0.25, 0.5, 0.75] {
        let s = lo + overlap * f;
        let (pa, pb) = (at(a, s), at(b, s));
        for c in [0.25, 0.5, 0.75] {
            if !ink.at(pa.lerp(pb, c)).ok_or(())? {
                return Ok(None);
            }
        }
    }
    let mid = lo + overlap / 2.0;
    let (pa, pb) = (at(a, mid), at(b, mid));
    let across = (pb - pa) / width.max(1e-12);
    if ink.at(pa - across * PROBE).ok_or(())? || ink.at(pb + across * PROBE).ok_or(())? {
        return Ok(None);
    }
    let la = Line::new(at(a, lo), at(a, hi));
    let lb = Line::new(at(b, lo), at(b, hi));
    let (ma, mb) = (la.midpoint(), lb.midpoint());
    let a_first = match direction {
        StemDirection::Horizontal => ma.y < mb.y,
        StemDirection::Vertical | StemDirection::Diagonal => ma.x < mb.x || (ma.x == mb.x && ma.y < mb.y),
    };
    let sides = if a_first { [(a.part, la), (b.part, lb)] } else { [(b.part, lb), (a.part, la)] };
    Ok(Some(Pair { direction, u, sides, width, overlap }))
}

/// One stem for pairs of the same direction and width that share an edge on one side (an edge
/// split by a junction); the edges are joined along the stem.
fn merge(pairs: Vec<Pair>) -> Vec<Found> {
    // Each group: its first pair, the edges of both sides, and the lines along both sides.
    type Group = (Pair, Vec<Side>, Vec<Side>, Vec<Line>, Vec<Line>);
    let mut groups: Vec<Group> = Vec::new();
    for p in pairs {
        let [(fa, la), (fb, lb)] = p.sides;
        let joined = groups.iter_mut().find(|(g, s0, s1, ..)| {
            g.direction == p.direction && (g.width - p.width).abs() <= SAME_WIDTH && (s0.contains(&Side::Edge(fa)) || s1.contains(&Side::Edge(fb)))
        });
        match joined {
            Some((g, s0, s1, l0, l1)) => {
                g.overlap += p.overlap;
                for (list, part) in [(&mut *s0, fa), (&mut *s1, fb)] {
                    if !list.contains(&Side::Edge(part)) {
                        list.push(Side::Edge(part));
                    }
                }
                l0.push(la);
                l1.push(lb);
            }
            None => groups.push((p, vec![Side::Edge(fa)], vec![Side::Edge(fb)], vec![la], vec![lb])),
        }
    }
    groups
        .into_iter()
        .map(|(g, s0, s1, l0, l1)| Found {
            stem: Stem { direction: g.direction, first: span_of(&l0, g.u), second: span_of(&l1, g.u), width: g.width, round: false },
            sides: [s0, s1],
            overlap: g.overlap,
        })
        .collect()
}

/// The line from the earliest to the latest point of `lines` along `u`.
fn span_of(lines: &[Line], u: Vec2) -> Line {
    let points = || lines.iter().flat_map(|l| [l.p0, l.p1]);
    let key = |p: &Point| p.to_vec2().dot(u);
    let lo = points().min_by(|x, y| key(x).total_cmp(&key(y)));
    let hi = points().max_by(|x, y| key(x).total_cmp(&key(y)));
    match (lo, hi) {
        (Some(a), Some(b)) => Line::new(a, b),
        _ => Line::new(Point::ZERO, Point::ZERO),
    }
}

/// The unit tangent of `seg` at `t`, read a little way off where the derivative vanishes.
pub(crate) fn tangent(seg: &PathSeg, t: f64) -> Option<Vec2> {
    let c = seg.to_cubic();
    let d = c.deriv().eval(t).to_vec2();
    if d.hypot() > 1e-9 {
        return Some(d.normalize());
    }
    let (p, q) = if t < 0.5 { (c.eval(t), c.eval((t + 1e-3).min(1.0))) } else { (c.eval((t - 1e-3).max(0.0)), c.eval(t)) };
    let v = q - p;
    (v.hypot() > 1e-12).then(|| v.normalize())
}

/// A point rounded to hundredths, for finding points that coincide.
pub(crate) fn key(p: Point) -> (i64, i64) {
    ((p.x * 100.0).round() as i64, (p.y * 100.0).round() as i64)
}

fn round_stems(parts: &[Part], edges: &[Edge], o: &StemOptions, sin_tol: f64, ink: &mut Ink) -> Vec<Found> {
    let mut out = Vec::new();
    let sin_partner = ROUND_PARTNER_DEGREES.to_radians().sin();
    // The ends of straight edges, with their directions.
    let mut edge_ends: HashMap<(i64, i64), Vec<Vec2>> = HashMap::new();
    for e in edges {
        for p in [e.a, e.b] {
            edge_ends.entry(key(p)).or_default().push(e.u);
        }
    }
    let straight_parts: HashSet<usize> = edges.iter().map(|e| e.part).collect();
    let mut seen: HashSet<((i64, i64), bool)> = HashSet::new();
    let reach = o.max_width + 1.0;
    let directions: Vec<StemDirection> =
        [StemDirection::Vertical, StemDirection::Horizontal].into_iter().filter(|d| o.direction.is_none_or(|w| w == *d)).collect();
    for (i, part) in parts.iter().enumerate() {
        if matches!(part.seg, PathSeg::Line(_)) || straight_parts.contains(&i) || straight(&part.seg) {
            continue;
        }
        let mut ts = vec![0.0, 1.0];
        ts.extend(part.seg.extrema());
        for t in ts {
            let Some(tau) = tangent(&part.seg, t) else { continue };
            let p = part.seg.eval(t);
            for &direction in &directions {
                let vertical = direction == StemDirection::Vertical;
                let lean = if vertical { tau.x.abs() } else { tau.y.abs() };
                if lean > sin_tol || !seen.insert((key(p), vertical)) {
                    continue;
                }
                if edge_ends.get(&key(p)).is_some_and(|dirs| dirs.iter().any(|u| u.cross(tau).abs() <= sin_tol)) {
                    continue;
                }
                let axis = if vertical { Vec2::new(1.0, 0.0) } else { Vec2::new(0.0, 1.0) };
                let (Some(plus), Some(minus)) = (ink.at(p + axis * PROBE), ink.at(p - axis * PROBE)) else { return out };
                let ray = match (plus, minus) {
                    (true, false) => axis,
                    (false, true) => -axis,
                    _ => continue,
                };
                if ink.spend(parts.len()).is_none() {
                    return out;
                }
                let line = Line::new(p, p + ray * reach);
                let mut best: Option<(usize, f64, f64)> = None;
                for (k, other) in parts.iter().enumerate() {
                    for hit in other.seg.intersect_line(line) {
                        let d = hit.line_t * reach;
                        if d > PROBE && best.is_none_or(|(_, _, b)| d < b) {
                            best = Some((k, hit.segment_t.clamp(0.0, 1.0), d));
                        }
                    }
                }
                let Some((k, tk, width)) = best else { continue };
                if width < o.min_width || width > o.max_width {
                    continue;
                }
                let Some(far) = parts.get(k) else { continue };
                let q = far.seg.eval(tk);
                let Some(tau_q) = tangent(&far.seg, tk) else { continue };
                if tau.cross(tau_q).abs() > sin_partner {
                    continue;
                }
                let Some(beyond) = ink.at(q + ray * PROBE) else { return out };
                if beyond {
                    continue;
                }
                let near = (Line::new(p, p), Side::At(i, t));
                let far = (Line::new(q, q), Side::At(k, tk));
                let ((l0, s0), (l1, s1)) = if ray.x + ray.y > 0.0 { (near, far) } else { (far, near) };
                out.push(Found { stem: Stem { direction, first: l0, second: l1, width, round: true }, sides: [vec![s0], vec![s1]], overlap: 0.0 });
                if out.len() >= MAX_STEMS {
                    return out;
                }
            }
        }
    }
    out
}

/// Of round stems measured across the same part of a bowl, the thickest; `list` comes thickest
/// first. At most [`MAX_EDGES`] are compared.
fn dedupe_round(list: Vec<Found>) -> Vec<Found> {
    let mut kept: Vec<Found> = Vec::new();
    for f in list.into_iter().take(MAX_EDGES) {
        let vertical = f.stem.direction == StemDirection::Vertical;
        let across = |s: &Stem| if vertical { (s.first.p0.x, s.second.p0.x) } else { (s.first.p0.y, s.second.p0.y) };
        let along = |s: &Stem| if vertical { (s.first.p0.y + s.second.p0.y) / 2.0 } else { (s.first.p0.x + s.second.p0.x) / 2.0 };
        let same = kept.iter().any(|k| {
            let (a0, a1) = across(&k.stem);
            let (b0, b1) = across(&f.stem);
            k.stem.direction == f.stem.direction && a0 < b1 && b0 < a1 && (along(&k.stem) - along(&f.stem)).abs() <= k.stem.width.max(f.stem.width)
        });
        if !same {
            kept.push(f);
        }
    }
    kept
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn polygon(path: &mut BezPath, points: &[(f64, f64)]) {
        for (i, &(x, y)) in points.iter().enumerate() {
            if i == 0 {
                path.move_to((x, y));
            } else {
                path.line_to((x, y));
            }
        }
        path.close_path();
    }

    /// An oval as four cubics, counter-clockwise, or clockwise with `reverse`.
    fn oval(path: &mut BezPath, cx: f64, cy: f64, rx: f64, ry: f64, reverse: bool) {
        let k = 0.5523;
        let quarter = |sx: f64, sy: f64, ex: f64, ey: f64| (Point::new(cx + sx, cy + sy), Point::new(cx + ex, cy + ey));
        let mut corners = [(rx, 0.0), (0.0, ry), (-rx, 0.0), (0.0, -ry), (rx, 0.0)];
        if reverse {
            corners.reverse();
        }
        path.move_to((cx + corners[0].0, cy + corners[0].1));
        for w in corners.windows(2) {
            let ((sx, sy), (ex, ey)) = (w[0], w[1]);
            let (s, e) = quarter(sx, sy, ex, ey);
            // The handles run along the tangents: horizontal at the top and bottom, vertical at
            // the sides.
            let c1 = if sx == 0.0 { Point::new(s.x + ex * k, s.y) } else { Point::new(s.x, s.y + ey * k) };
            let c2 = if ex == 0.0 { Point::new(e.x + sx * k, e.y) } else { Point::new(e.x, e.y + sy * k) };
            path.curve_to(c1, c2, e);
        }
        path.close_path();
    }

    pub(crate) fn letter_h() -> BezPath {
        let mut p = BezPath::new();
        polygon(
            &mut p,
            &[
                (0.0, 0.0),
                (80.0, 0.0),
                (80.0, 300.0),
                (520.0, 300.0),
                (520.0, 0.0),
                (600.0, 0.0),
                (600.0, 700.0),
                (520.0, 700.0),
                (520.0, 360.0),
                (80.0, 360.0),
                (80.0, 700.0),
                (0.0, 700.0),
            ],
        );
        p
    }

    pub(crate) fn letter_n() -> BezPath {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((80.0, 0.0));
        p.line_to((80.0, 380.0));
        p.curve_to((100.0, 420.0), (160.0, 440.0), (240.0, 440.0));
        p.curve_to((320.0, 440.0), (400.0, 420.0), (400.0, 380.0));
        p.line_to((400.0, 0.0));
        p.line_to((480.0, 0.0));
        p.line_to((480.0, 380.0));
        p.curve_to((480.0, 470.0), (380.0, 520.0), (240.0, 520.0));
        p.curve_to((160.0, 520.0), (100.0, 490.0), (80.0, 450.0));
        p.line_to((80.0, 500.0));
        p.line_to((0.0, 500.0));
        p.close_path();
        p
    }

    pub(crate) fn letter_o() -> BezPath {
        let mut p = BezPath::new();
        oval(&mut p, 250.0, 260.0, 250.0, 260.0, false);
        oval(&mut p, 250.0, 260.0, 170.0, 190.0, true);
        p
    }

    fn widths(stems: &[Stem], direction: StemDirection, round: bool) -> Vec<f64> {
        stems.iter().filter(|s| s.direction == direction && s.round == round).map(|s| (s.width * 100.0).round() / 100.0).collect()
    }

    /// Joining is paid for before it is made, group by group, and shapes that lie apart are never joined with each other.
    #[test]
    fn joining_stops_at_its_budget_and_leaves_what_does_not_touch() {
        let bar = |x: f64, y: f64, w: f64, h: f64| {
            let mut p = BezPath::new();
            polygon(&mut p, &[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]);
            contours_from_bez(&p)
        };
        let cross = |x: f64| [bar(x, 40.0, 100.0, 20.0), bar(x + 40.0, 0.0, 20.0, 100.0)].concat();
        let two = [cross(0.0), cross(500.0), bar(1_000.0, 0.0, 50.0, 50.0)].concat();
        let one_join = join_cost(8);
        // (the budget, the contours of the result, what is left)
        for (budget, count, left) in [(2 * one_join + join_cost(4) + 7, Some(3), 7), (2 * one_join, None, 0), (one_join - 1, None, 0)] {
            let mut work = budget;
            let found = join(&two, &mut work).map(|c| c.len());
            assert_eq!((found, work), (count, left), "{budget}");
        }
        // A mesh with more points than are joined at once stays as it is, and costs nothing.
        let at = |i: i32| f64::from(i) * 20.0;
        let mesh: Vec<Contour> = (0..80).flat_map(|i| [bar(0.0, at(i), 1_600.0, 10.0), bar(at(i), 0.0, 10.0, 1_600.0)].concat()).collect();
        let mut work = 5;
        assert!(join(&mesh, &mut work).is_none());
        assert_eq!(work, 5);
        // Squares that lie apart are each looked at alone.
        let apart: Vec<Contour> = (0..80).flat_map(|i| bar(at(i), 0.0, 10.0, 10.0)).collect();
        let mut work = 80 * join_cost(4);
        assert!(join(&apart, &mut work).is_none());
        assert_eq!(work, 0);
    }

    /// What a unit of the work budget takes: one segment visit of the ink tests, and a unit of [`join_cost`], which is meant
    /// to take as long. Run by hand:
    /// `cargo test --profile measure -p glyphcraft-pathops stems::tests::what_a_unit_of_work_takes -- --ignored --nocapture`.
    #[test]
    #[ignore = "prints times"]
    fn what_a_unit_of_work_takes() {
        use std::time::Instant;

        let bar = |path: &mut BezPath, x: f64, y: f64, w: f64, h: f64| polygon(path, &[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]);
        // Squares with one corner in common, a mesh of bars, and a row of ovals over each other, each of four points.
        for what in ["squares", "mesh", "ovals"] {
            for points in [8, 40, 100, 200, 400, MAX_JOINED] {
                let mut path = BezPath::new();
                for i in 0..points / 4 {
                    let (row, col) = ((i / 20) as f64 * 20.0, (i % 20) as f64 * 20.0);
                    let at = (i / 2) as f64 * 20.0;
                    match what {
                        "squares" => bar(&mut path, col, row, 10.0 - col, 10.0 - row),
                        "mesh" if i % 2 == 0 => bar(&mut path, 0.0, at, 3_000.0, 10.0),
                        "mesh" => bar(&mut path, at, 0.0, 10.0, 3_000.0),
                        _ => oval(&mut path, i as f64 * 20.0, 0.0, 100.0, 80.0, false),
                    }
                }
                let contours = contours_from_bez(&path);
                let nodes: usize = contours.iter().map(|c| c.nodes.len()).sum();
                let from = Instant::now();
                let joined = join(&contours, &mut usize::MAX.clone()).is_some();
                let join_time = from.elapsed().as_secs_f64();
                let (parts, mut work) = (parts_of_bez(&path), MAX_WORK);
                let from = Instant::now();
                find_within(&parts, &path, &StemOptions::default(), &mut work);
                let visits = MAX_WORK - work;
                println!(
                    "{what}, {points} points, {nodes} with handles: join {:.2} ms, {:.2} ns a unit (joined: {joined}); {visits} visits, {:.2} ns each",
                    join_time * 1e3,
                    join_time * 1e9 / join_cost(nodes) as f64,
                    from.elapsed().as_secs_f64() * 1e9 / visits.max(1) as f64,
                );
            }
        }
    }

    #[test]
    fn the_stems_of_h_n_and_o() {
        let o = StemOptions::default();
        let h = detect_stems(&letter_h(), &o);
        assert_eq!(widths(&h, StemDirection::Vertical, false), vec![80.0, 80.0], "{h:?}");
        assert_eq!(widths(&h, StemDirection::Horizontal, false), vec![60.0], "{h:?}");
        assert!(h.iter().all(|s| !s.round), "{h:?}");
        let left = h.iter().find(|s| s.direction == StemDirection::Vertical && s.first.p0.x == 0.0).unwrap();
        assert_eq!((left.first.p0.x, left.second.p0.x), (0.0, 80.0), "first is the left edge");
        assert_eq!((left.first.p0.y.min(left.first.p1.y), left.first.p0.y.max(left.first.p1.y)), (0.0, 700.0), "the split edge gives one stem");
        let bar = h.iter().find(|s| s.direction == StemDirection::Horizontal).unwrap();
        assert_eq!((bar.first.p0.y, bar.second.p0.y), (300.0, 360.0), "first is the lower edge");

        let n = detect_stems(&letter_n(), &o);
        assert_eq!(widths(&n, StemDirection::Vertical, false), vec![80.0, 80.0], "{n:?}");
        assert_eq!(widths(&n, StemDirection::Horizontal, true), vec![80.0], "the arch, {n:?}");
        assert!(widths(&n, StemDirection::Vertical, true).is_empty(), "the arch's ends belong to the straight stems, {n:?}");

        let round = detect_stems(&letter_o(), &o);
        assert_eq!(widths(&round, StemDirection::Vertical, true), vec![80.0, 80.0], "{round:?}");
        assert_eq!(widths(&round, StemDirection::Horizontal, true), vec![70.0, 70.0], "{round:?}");
        assert!(round.iter().all(|s| s.round));

        let only = detect_stems(&letter_h(), &StemOptions { direction: Some(StemDirection::Horizontal), ..o.clone() });
        assert_eq!(widths(&only, StemDirection::Horizontal, false), vec![60.0]);
        assert_eq!(only.len(), 1);
    }

    #[test]
    fn diagonals_are_measured_at_right_angles_and_bad_input_gives_nothing() {
        // A bar leaning 45 degrees, 100 units wide across.
        let mut p = BezPath::new();
        let d = 100.0 / 2f64.sqrt();
        polygon(&mut p, &[(0.0, 0.0), (2.0 * d, 0.0), (2.0 * d + 500.0, 500.0), (500.0, 500.0)]);
        let stems = detect_stems(&p, &StemOptions::default());
        let diagonal: Vec<&Stem> = stems.iter().filter(|s| s.direction == StemDirection::Diagonal).collect();
        assert_eq!(diagonal.len(), 1, "{stems:?}");
        assert!((diagonal[0].width - 100.0).abs() < 1e-6);

        let mut bad = BezPath::new();
        polygon(&mut bad, &[(0.0, 0.0), (f64::NAN, 0.0), (10.0, 10.0)]);
        assert!(detect_stems(&bad, &StemOptions::default()).is_empty());
        assert!(detect_stems(&letter_h(), &StemOptions { min_width: f64::INFINITY, ..StemOptions::default() }).is_empty());
        assert!(detect_stems(&BezPath::new(), &StemOptions::default()).is_empty());
    }
}
