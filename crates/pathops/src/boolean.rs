//! Union, difference, intersection and exclusion with the nonzero rule, on Bézier paths and on contours, and
//! the conversion of their results back to nodes (docs/plans/M3.md › M3.6, input rule 7).

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::{Affine, BezPath, PathEl, Point, Rect, Shape};
use linesweeper::topology::{BinaryWindingNumber, Topology};

use crate::bottoms::Bottoms;
use crate::contour::{Contour, Node, NodeKind, RNode, Ring, angle_degrees, dist_to_segment, round_to_grid};
use crate::{MAX_SEGMENTS, PathOpError, is_straight, merge_close_points, prepare, snap_point};

/// A result node with no input node at its place is smooth when its two directions are within
/// this many degrees (the Tidy up Paths rule).
pub const SMOOTH_MAX_DEGREES: f64 = 1.0;
/// A closed result contour with less area than this, in square units, is dropped, before and after
/// rounding.
const MIN_AREA: f64 = 1e-9;
/// An on-curve point between two quadratic pieces this close, in units, to the midpoint of their
/// off-curve points is an implied point of one spline: the engine's input has all three rounded to
/// 1 / [`crate::SNAP`] units.
const IMPLIED_EPSILON: f64 = 2.0 / crate::SNAP;
/// An input node keeps its smooth flag while the path turns there by at most this many degrees more
/// than it did in the input. Rounding turns a short handle by some degrees.
const MAX_SMOOTH_DRIFT: f64 = 15.0;
/// A point between two straight segments this close, in units, to the line through its neighbours
/// is on that line. Inputs are rounded to 1 / [`crate::SNAP`] units, which moves a point of one
/// contour off the edge of another by less than this.
const FLAT_DISTANCE: f64 = 2.0 / crate::SNAP;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolOp {
    Union,
    /// What is in the first set and not in the second.
    Difference,
    Intersection,
    /// What is in one of the two sets and not in both.
    Exclusion,
}

/// What Remove Overlap does with open paths and with paths of one node, which take no part in
/// the union.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpenPaths {
    /// Leave them as they are, after the merged contours.
    Keep,
    /// Delete them, as the handbook describes Remove Overlap.
    #[default]
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlapOptions {
    /// Result points are rounded to multiples of this many units; 0 leaves them unrounded.
    pub grid: f64,
    pub open_paths: OpenPaths,
}

impl Default for OverlapOptions {
    fn default() -> Self {
        Self { grid: 1.0, open_paths: OpenPaths::Remove }
    }
}

/// `op` applied to the closed contours of `a` and `b`, each set filled with the nonzero rule.
/// Each result contour is simple and ends with an explicit line back to its start before the
/// close; outer contours run counter-clockwise (y up), counters clockwise. A counter too narrow to
/// be more than the rounding of the input is filled.
///
/// When the engine's sweep reaches its step limit, or its winding numbers for the input do not fit
/// together (`windings_agree`), the operation runs again on the input turned by a tiny angle and
/// turns the result back; when no angle in `RETRY_ANGLES` helps, it fails with
/// [`PathOpError::Engine`] instead of looping. Each attempt has its own step limit, so all of them
/// together are bounded too.
pub fn binary(a: &[BezPath], b: &[BezPath], op: BoolOp) -> Result<Vec<BezPath>, PathOpError> {
    let pa = prepare(a)?;
    let pb = prepare(b)?;
    let segments = segment_count(&pa) + segment_count(&pb);
    if segments > MAX_SEGMENTS {
        return Err(PathOpError::TooManySegments(segments));
    }
    let empty_a = segment_count(&pa) == 0;
    let empty_b = segment_count(&pb) == 0;
    let nothing = match op {
        BoolOp::Union | BoolOp::Exclusion => empty_a && empty_b,
        BoolOp::Difference => empty_a,
        BoolOp::Intersection => empty_a || empty_b,
    };
    if nothing {
        return Ok(Vec::new());
    }
    let inside = move |w: &BinaryWindingNumber| {
        let (in_a, in_b) = (w.shape_a != 0, w.shape_b != 0);
        match op {
            BoolOp::Union => in_a || in_b,
            BoolOp::Difference => in_a && !in_b,
            BoolOp::Intersection => in_a && in_b,
            BoolOp::Exclusion => in_a != in_b,
        }
    };
    let bounds = pa.bounding_box().union(pb.bounding_box());
    let eps = engine_tolerance(bounds);
    if let Some(top) = topology(&pa, &pb, eps)?.filter(windings_agree) {
        return Ok(finished(top.contours(inside).into_contours().map(|c| c.path), [&pa, &pb], eps));
    }
    // Turning the input by a tiny angle removes the degenerate configuration (so far always one
    // with a horizontal segment); the result is turned back.
    for angle in RETRY_ANGLES {
        let turn = Affine::rotate_about(angle, bounds.center());
        if let Some(top) = topology(&(turn * pa.clone()), &(turn * pb.clone()), eps)?.filter(windings_agree) {
            let back = turn.inverse();
            return Ok(finished(top.contours(inside).into_contours().map(|c| turned_back(&c.path, back)), [&pa, &pb], eps));
        }
    }
    Err(PathOpError::Engine(UNRESOLVED.into()))
}

/// The engine's `contours` for the prepared `inputs`, put back together at the lowest points of
/// curves ([`Bottoms`]), without the points it returns twice and without contours that enclose
/// nothing.
fn finished(contours: impl Iterator<Item = BezPath>, inputs: [&BezPath; 2], eps: f64) -> Vec<BezPath> {
    let bottoms = Bottoms::new(&inputs, eps);
    contours.map(|c| merge_close_points(&bottoms.repair(&c).unwrap_or(c))).filter(encloses).collect()
}

/// Does the result contour `c` enclose anything? A point or a line there and back does not, and a
/// counter whose mean width is less than 2 / [`crate::SNAP`] units is a gap that rounding the input
/// left between pieces that touch.
fn encloses(c: &BezPath) -> bool {
    let area = c.area();
    // The perimeter of a narrow gap is twice its length.
    area >= MIN_AREA || -area >= MIN_AREA.max(c.perimeter(0.1) / crate::SNAP)
}

/// What [`PathOpError::Engine`] says when the engine cannot work out how the outlines meet.
const UNRESOLVED: &str = "the outlines meet in a way the boolean engine cannot resolve";

/// Angles, in radians, the input is turned by when the engine's first topology is inconsistent or
/// its sweep does not finish.
/// At 1,000,000 units the largest turns a point by 19 units in the engine's frame; the result is
/// turned back, so only rounding error of about 1e-9 units remains.
const RETRY_ANGLES: [f64; 4] = [1e-6, -2.7e-6, 7.3e-6, -1.9e-5];

/// The engine's tolerance for paths within `bounds`, computed as `linesweeper::binary_op` does.
/// Within ±[`crate::MAX_COORDINATE`] it is the floor, 1e-6 units.
fn engine_tolerance(bounds: Rect) -> f64 {
    let m = bounds.min_x().min(bounds.min_y()).abs().max(bounds.max_x().max(bounds.max_y()).abs());
    (m * f64::EPSILON * 64.0).max(1e-6)
}

/// The engine's topology of `a` and `b`; `None` for an input on which its sweep would never
/// finish, which reaches the step limit.
fn topology(a: &BezPath, b: &BezPath, eps: f64) -> Result<Option<Topology<BinaryWindingNumber>>, PathOpError> {
    match Topology::from_paths_binary(a, b, eps) {
        Ok(top) => Ok(Some(top)),
        Err(linesweeper::Error::StepLimit) => Ok(None),
        Err(other) => Err(PathOpError::Engine(other.to_string())),
    }
}

/// Do the winding numbers around every point of the topology fit together?
///
/// No input is known that still fails this: the one the tests held stopped failing with the repairs of our copy of the
/// engine (`vendor/linesweeper/VENDORED.md`), and a random search found no other. The check and the retry stay, since that
/// does not show that none can. The retry for the step limit is another matter: `SWEEP_HANG` in the tests needs it.
///
/// Going round a point, the region counter-clockwise of one segment end is the region clockwise
/// of the next, so the clockwise and counter-clockwise winding numbers of the segment ends at a
/// point are the same multiset. linesweeper 0.5 as published sometimes computes windings that break this.
/// Building its contours then walks round such a point forever when every region there is inside
/// (docs/plans/M3.md › M3.6, spike result), or returns a wrong outline.
fn windings_agree(top: &Topology<BinaryWindingNumber>) -> bool {
    // (point, winding) → clockwise sides minus counter-clockwise sides.
    let mut balance: HashMap<(PointKey, (i32, i32)), i32> = HashMap::new();
    for idx in top.segment_indices() {
        for half in [idx.first_half(), idx.second_half()] {
            let p = top.point(half);
            let at = ((p.x + 0.0).to_bits(), (p.y + 0.0).to_bits());
            let cw = top.winding_clockwise(half);
            let ccw = top.winding_counter_clockwise(half);
            *balance.entry((at, (cw.shape_a, cw.shape_b))).or_default() += 1;
            *balance.entry((at, (ccw.shape_a, ccw.shape_b))).or_default() -= 1;
        }
    }
    balance.values().all(|&n| n == 0)
}

/// Does the engine's first topology for `a` and `b` fail [`windings_agree`]? For the random search.
#[cfg(test)]
pub(crate) fn windings_disagree(a: &[BezPath], b: &[BezPath]) -> bool {
    let (Ok(pa), Ok(pb)) = (prepare(a), prepare(b)) else { return false };
    topology(&pa, &pb, engine_tolerance(pa.bounding_box().union(pb.bounding_box()))).ok().flatten().is_some_and(|t| !windings_agree(&t))
}

/// A point's exact coordinates, as bits.
type PointKey = (u64, u64);

/// `path` transformed by `back`, with points that land within the engine's tolerance of the input
/// grid put on it, so input points come back exactly.
fn turned_back(path: &BezPath, back: Affine) -> BezPath {
    let place = |p: Point| {
        let q = back * p;
        let s = snap_point(q);
        if q.distance(s) < 1e-6 { s } else { q }
    };
    path.elements()
        .iter()
        .map(|el| match *el {
            PathEl::MoveTo(a) => PathEl::MoveTo(place(a)),
            PathEl::LineTo(a) => PathEl::LineTo(place(a)),
            PathEl::QuadTo(a, b) => PathEl::QuadTo(place(a), place(b)),
            PathEl::CurveTo(a, b, c) => PathEl::CurveTo(place(a), place(b), place(c)),
            PathEl::ClosePath => PathEl::ClosePath,
        })
        .collect()
}

/// What is in `a` and not in `b`, as [`binary`] gives it.
pub fn difference(a: &[BezPath], b: &[BezPath]) -> Result<Vec<BezPath>, PathOpError> {
    binary(a, b, BoolOp::Difference)
}

/// What is in both `a` and `b`, as [`binary`] gives it.
pub fn intersection(a: &[BezPath], b: &[BezPath]) -> Result<Vec<BezPath>, PathOpError> {
    binary(a, b, BoolOp::Intersection)
}

fn segment_count(path: &BezPath) -> usize {
    path.elements().iter().filter(|e| !matches!(e, PathEl::MoveTo(_) | PathEl::ClosePath)).count()
}

/// Does this contour take part in a boolean operation? Open paths and paths of a single node
/// (stray nodes) do not.
pub(crate) fn takes_part(c: &Contour) -> bool {
    c.closed && c.nodes.len() > 1
}

/// Remove Overlap on one layer's contours: the union of the closed ones, as nodes (rule 7), then
/// the open paths and stray nodes as `options.open_paths` says.
pub fn remove_overlap(contours: &[Contour], options: OverlapOptions) -> Result<Vec<Contour>, PathOpError> {
    let closed: Vec<&Contour> = contours.iter().filter(|c| takes_part(c)).collect();
    let mut out = combine(&closed, &[], BoolOp::Union, options.grid)?;
    if options.open_paths == OpenPaths::Keep {
        out.extend(contours.iter().filter(|c| !takes_part(c) && !c.nodes.is_empty()).cloned());
    }
    Ok(out)
}

/// `op` on the closed contours of `a` and `b`, as nodes (rule 7). Open paths and stray nodes of
/// both sets follow the result unchanged, those of `a` first.
pub fn boolean(a: &[Contour], b: &[Contour], op: BoolOp, grid: f64) -> Result<Vec<Contour>, PathOpError> {
    let ca: Vec<&Contour> = a.iter().filter(|c| takes_part(c)).collect();
    let cb: Vec<&Contour> = b.iter().filter(|c| takes_part(c)).collect();
    let mut out = combine(&ca, &cb, op, grid)?;
    out.extend(a.iter().chain(b).filter(|c| !takes_part(c) && !c.nodes.is_empty()).cloned());
    Ok(out)
}

fn combine(a: &[&Contour], b: &[&Contour], op: BoolOp, grid: f64) -> Result<Vec<Contour>, PathOpError> {
    let total: usize = a.iter().chain(b).map(|c| c.nodes.len()).sum();
    if total > crate::MAX_NODES {
        return Err(PathOpError::TooManyNodes(total));
    }
    let ra = a.iter().map(|c| Ring::from_contour(c)).collect::<Result<Vec<_>, _>>()?;
    let rb = b.iter().map(|c| Ring::from_contour(c)).collect::<Result<Vec<_>, _>>()?;
    let pa: Vec<BezPath> = ra.iter().map(Ring::to_bez).collect();
    let pb: Vec<BezPath> = rb.iter().map(Ring::to_bez).collect();
    let results = binary(&pa, &pb, op)?;
    let inputs: Vec<&Ring> = ra.iter().chain(&rb).collect();
    Ok(to_contours(&results, &inputs, grid))
}

/// The grid point an input or result point is compared on.
fn key(p: Point, grid: f64) -> (u64, u64) {
    let p = round_to_grid(snap_point(p), grid);
    ((p.x + 0.0).to_bits(), (p.y + 0.0).to_bits())
}

/// Input nodes by place, so result nodes that are input nodes get the input's exact point, tag
/// and smooth flag back.
struct InputNodes {
    on: HashMap<(u64, u64), Node>,
    off: HashMap<(u64, u64), Node>,
    /// The start point of each input contour, with the number of the first contour that starts there.
    starts: HashMap<(u64, u64), usize>,
    /// Where an input contour has a node on a straight line, or at an end of a straight curve.
    flat: HashSet<(u64, u64)>,
    /// The straight curves of the input contours, by their ends: the engine gets them as lines.
    straight: HashMap<(PointKey, PointKey), (NodeKind, Vec<Node>)>,
    /// How far the input path turns at each smooth node of `on`, in degrees.
    turns: HashMap<(u64, u64), f64>,
}

impl InputNodes {
    fn new(inputs: &[&Ring], grid: f64) -> Self {
        let mut on = HashMap::new();
        let mut off = HashMap::new();
        let mut starts = HashMap::with_capacity(inputs.len());
        let mut flat = HashSet::new();
        let mut straight = HashMap::new();
        let mut turns = HashMap::new();
        for (number, ring) in inputs.iter().enumerate() {
            if let Some(first) = ring.nodes.first() {
                starts.entry(key(first.node.point, grid)).or_insert(number);
            }
            for (j, r) in ring.nodes.iter().enumerate() {
                if is_flat(ring, j) {
                    flat.insert(key(r.node.point, grid));
                }
                if let Some(seg) = ring.seg(j).filter(|s| s.kind != NodeKind::Line && !s.ctrl.is_empty()) {
                    let ctrl: Vec<Point> = seg.ctrl.iter().map(|c| c.point).collect();
                    if is_straight(seg.from, &ctrl, seg.to) {
                        let ends = (key(seg.from, grid), key(seg.to, grid));
                        flat.insert(ends.0);
                        flat.insert(ends.1);
                        straight.entry(ends).or_insert((seg.kind, seg.ctrl.to_vec()));
                    }
                }
                on.entry(key(r.node.point, grid)).or_insert_with(|| {
                    if r.node.smooth
                        && let Some(turn) = turn_at(ring, j)
                    {
                        turns.insert(key(r.node.point, grid), turn);
                    }
                    r.node
                });
                for c in &r.ctrl {
                    off.entry(key(c.point, grid)).or_insert(*c);
                }
            }
        }
        Self { on, off, starts, flat, straight, turns }
    }
}

/// Rule 7: engine results as contours. The explicit closing line goes (the close draws it),
/// points are rounded to `grid`, nodes that are input nodes keep the input's point, tag and smooth
/// flag (unless the operation made a corner there: another contour passes through the node), and
/// each contour starts at the first input start point it passes through. Contours that
/// do are ordered by that input contour; the others follow in engine order. Quadratic pieces that
/// meet at the midpoint of their off-curve points become one spline again. A point the operation
/// left on a straight line goes; a node an input contour already had on a straight line stays, and
/// so does a contour's start.
pub(crate) fn to_contours(results: &[BezPath], inputs: &[&Ring], grid: f64) -> Vec<Contour> {
    let known = InputNodes::new(inputs, grid);
    let mut out: Vec<(usize, Contour)> = Vec::new();
    for path in results {
        for ring in rings_of(path) {
            if let Some((order, ring)) = settle(ring, &known, grid) {
                out.push((order, ring.to_contour()));
            }
        }
    }
    out.sort_by_key(|(order, _)| *order);
    out.into_iter().map(|(_, c)| c).collect()
}

/// The closed subpaths of an engine result as rings whose first node is the subpath's start.
fn rings_of(path: &BezPath) -> Vec<Ring> {
    let mut out = Vec::new();
    let mut start = None::<Point>;
    let mut current = Point::ZERO;
    let mut nodes: Vec<RNode> = Vec::new();
    let mut finish = |start: Point, current: Point, nodes: &mut Vec<RNode>| {
        if nodes.is_empty() {
            return;
        }
        if current != start {
            nodes.push(RNode::new(Node::new(start, NodeKind::Line), Vec::new()));
        }
        // The last segment ends at the start: it becomes the start node's incoming segment.
        nodes.rotate_right(1);
        out.push(Ring { closed: true, nodes: std::mem::take(nodes) });
    };
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                if let Some(s) = start {
                    finish(s, current, &mut nodes);
                }
                nodes.clear();
                start = Some(p);
                current = p;
            }
            PathEl::LineTo(p) => {
                nodes.push(RNode::new(Node::new(p, NodeKind::Line), Vec::new()));
                current = p;
            }
            PathEl::QuadTo(c, p) => {
                nodes.push(RNode::new(Node::new(p, NodeKind::QCurve), vec![Node::off(c)]));
                current = p;
            }
            PathEl::CurveTo(a, b, p) => {
                nodes.push(RNode::new(Node::new(p, NodeKind::Curve), vec![Node::off(a), Node::off(b)]));
                current = p;
            }
            PathEl::ClosePath => {
                if let Some(s) = start.take() {
                    finish(s, current, &mut nodes);
                }
                nodes.clear();
            }
        }
    }
    if let Some(s) = start {
        finish(s, current, &mut nodes);
    }
    out
}

/// One result ring as nodes, with its sort order; `None` when nothing is left after rounding.
fn settle(mut ring: Ring, known: &InputNodes, grid: f64) -> Option<(usize, Ring)> {
    let keys: Vec<(u64, u64)> = ring.nodes.iter().map(|r| key(r.node.point, grid)).collect();
    // Start where an input contour started, the earliest input first.
    let found = keys.iter().enumerate().filter_map(|(at, k)| known.starts.get(k).map(|i| (*i, at))).min();
    let order = match found {
        Some((i, at)) => {
            ring.nodes.rotate_left(at);
            i
        }
        None => {
            // Otherwise start at a node that is not an implied point of a spline.
            let at = (0..ring.len()).find(|&j| !implied(&ring, j, known, grid)).unwrap_or(0);
            ring.nodes.rotate_left(at);
            usize::MAX
        }
    };
    // Merge implied points of quadratic splines, never the start.
    let mut j = 1;
    while j < ring.len() {
        if implied(&ring, j, known, grid) {
            let gone = ring.nodes.remove(j);
            let len = ring.nodes.len().max(1);
            if let Some(next) = ring.nodes.get_mut(j % len) {
                let mut ctrl = gone.ctrl;
                ctrl.append(&mut next.ctrl);
                next.ctrl = ctrl;
            }
        } else {
            j += 1;
        }
    }
    // Points left on a straight line where contours met go, unless the line had a node there
    // before or the contour starts there.
    let mut j = usize::from(found.is_some());
    while j < ring.len() && ring.len() > 2 {
        let drawn = ring.nodes.get(j).is_some_and(|r| known.flat.contains(&key(r.node.point, grid)));
        if !drawn && is_flat(&ring, j) {
            ring.nodes.remove(j);
        } else {
            j += 1;
        }
    }
    // A line between the ends of a straight input curve is that curve again, with its off-curve
    // nodes reversed when the result runs the other way.
    for j in 0..ring.len() {
        let Some(p) = ring.prev(j).filter(|&p| p != j) else { continue };
        let (Some(a), Some(b)) = (ring.nodes.get(p), ring.nodes.get(j)) else { continue };
        if b.node.kind != NodeKind::Line {
            continue;
        }
        let (ka, kb) = (key(a.node.point, grid), key(b.node.point, grid));
        let restored = match (known.straight.get(&(ka, kb)), known.straight.get(&(kb, ka))) {
            (Some((kind, ctrl)), _) => Some((*kind, ctrl.clone())),
            (None, Some((kind, ctrl))) => Some((*kind, ctrl.iter().rev().copied().collect())),
            (None, None) => None,
        };
        if let (Some((kind, ctrl)), Some(r)) = (restored, ring.nodes.get_mut(j)) {
            r.node.kind = kind;
            r.ctrl = ctrl;
        }
    }
    // Input nodes come back as they were; every other point goes on the grid.
    let mut matched = Vec::with_capacity(ring.len());
    for r in &mut ring.nodes {
        let k = key(r.node.point, grid);
        match known.on.get(&k) {
            Some(n) => {
                r.node.point = n.point;
                r.node.smooth = n.smooth;
                r.node.tag = n.tag;
                matched.push(true);
            }
            None => {
                r.node.point = round_to_grid(r.node.point, grid);
                matched.push(false);
            }
        }
        for c in &mut r.ctrl {
            match known.off.get(&key(c.point, grid)) {
                Some(n) => {
                    c.point = n.point;
                    c.tag = n.tag;
                }
                None => c.point = round_to_grid(c.point, grid),
            }
        }
    }
    for (r, m) in ring.nodes.iter_mut().zip(&matched) {
        r.mark = !m;
    }
    ring.remove_zero_length(0.0, |_, _| true);
    for j in 0..ring.len() {
        if ring.nodes.get(j).is_some_and(|r| r.mark) {
            let smooth = ring.looks_smooth(j, SMOOTH_MAX_DEGREES).unwrap_or(false);
            if let Some(r) = ring.nodes.get_mut(j) {
                r.node.smooth = smooth;
            }
        } else if let Some(before) = ring.nodes.get(j).filter(|r| r.node.smooth).and_then(|r| known.turns.get(&key(r.node.point, grid)))
            && turn_at(&ring, j).is_some_and(|now| now > before + MAX_SMOOTH_DRIFT)
            && let Some(r) = ring.nodes.get_mut(j)
        {
            r.node.smooth = false;
        }
    }
    for r in &mut ring.nodes {
        r.mark = false;
    }
    if ring.nodes.is_empty() || ring.area().abs() < MIN_AREA {
        return None;
    }
    Some((order, ring))
}

/// How far the path turns at node `j`, in degrees.
fn turn_at(ring: &Ring, j: usize) -> Option<f64> {
    Some(angle_degrees(ring.tangent_in(j)?, ring.tangent_out(j)?))
}

/// Does node `j` lie on a straight line, between two straight segments that run the same way?
fn is_flat(ring: &Ring, j: usize) -> bool {
    let Some(next) = ring.next(j) else { return false };
    let (Some(into), Some(out)) = (ring.seg(j), ring.seg(next)) else { return false };
    if ring.len() < 3 || into.kind != NodeKind::Line || out.kind != NodeKind::Line || into.is_curve() || out.is_curve() {
        return false;
    }
    (into.to - into.from).dot(out.to - out.from) > 0.0 && dist_to_segment(into.to, into.from, out.to) <= FLAT_DISTANCE
}

/// Is node `j` an implied on-curve point between two quadratic pieces, and not an input node?
fn implied(ring: &Ring, j: usize, known: &InputNodes, grid: f64) -> bool {
    let Some(r) = ring.nodes.get(j) else { return false };
    let Some(next) = ring.next(j).and_then(|n| ring.nodes.get(n)) else { return false };
    if ring.len() < 2 || r.node.kind != NodeKind::QCurve || next.node.kind != NodeKind::QCurve {
        return false;
    }
    let (Some(a), Some(b)) = (r.ctrl.last(), next.ctrl.first()) else { return false };
    r.node.point.distance(a.point.midpoint(b.point)) < IMPLIED_EPSILON && !known.on.contains_key(&key(r.node.point, grid))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::coverage_difference;
    use crate::fixtures::rect;
    use glyphcraft_geom::Shape;

    fn bez(cs: &[Contour]) -> Vec<BezPath> {
        cs.iter().map(|c| c.to_bez().unwrap()).collect()
    }

    #[test]
    fn two_overlapping_squares_merge_and_keep_the_first_start() {
        let a = rect(0.0, 0.0, 100.0, 100.0).tagged();
        let b = rect(50.0, 50.0, 150.0, 150.0);
        let out = remove_overlap(&[a.clone(), b.clone()], OverlapOptions::default()).unwrap();
        assert_eq!(out.len(), 1);
        let c = &out[0];
        assert!(c.closed);
        // Six corners, no node repeated at the start, starting where the first square started.
        assert_eq!(c.nodes.len(), 8);
        assert_eq!(c.nodes[0].point, Point::new(0.0, 0.0));
        assert_eq!(c.nodes[0].tag, Some(0));
        assert!(c.nodes.iter().all(|n| n.kind == NodeKind::Line && !n.smooth));
        assert!((c.to_bez().unwrap().area() - 17_500.0).abs() < 1e-6);
        // The intersections are on the grid.
        assert!(c.nodes.iter().any(|n| n.point == Point::new(100.0, 50.0)));
    }

    #[test]
    fn points_a_merge_leaves_on_a_straight_line_go() {
        // A descender under a stem of the same width: its top corners end up on the stem's sides.
        // The node drawn on the stem's right side stays.
        let mut stem = rect(0.0, 0.0, 100.0, 500.0);
        stem.nodes.insert(2, Node::new(Point::new(100.0, 300.0), NodeKind::Line));
        let tail = rect(0.0, -200.0, 100.0, 50.0);
        let out = remove_overlap(&[tail, stem], OverlapOptions::default()).unwrap();
        let points: Vec<(f64, f64)> = out.iter().flat_map(|c| &c.nodes).map(|n| (n.point.x, n.point.y)).collect();
        assert_eq!(points, vec![(0.0, -200.0), (100.0, -200.0), (100.0, 300.0), (100.0, 500.0), (0.0, 500.0)]);
        // A slanted edge, whose meeting points are not on the grid: nothing is left on it, and
        // the contour keeps its start although the merge puts that on a straight line.
        let lower = Contour::new(true, rect(0.0, 0.0, 100.0, 100.0).nodes.into_iter().map(|n| slant(n, 0.1)).collect());
        let upper = Contour::new(true, rect(0.0, 100.0, 100.0, 333.0).nodes.into_iter().map(|n| slant(n, 0.1)).collect());
        let out = remove_overlap(&[lower.clone(), upper.clone()], OverlapOptions { grid: 0.0, ..OverlapOptions::default() }).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].nodes.len(), 4, "{out:?}");
        // The upper contour starts at a corner that ends up on the left edge, and keeps that start.
        let out = remove_overlap(&[upper, lower], OverlapOptions { grid: 0.0, ..OverlapOptions::default() }).unwrap();
        assert_eq!(out[0].nodes[0].point, Point::new(10.0, 100.0));
        assert_eq!(out[0].nodes.len(), 5, "{out:?}");
    }

    fn slant(mut n: Node, by: f64) -> Node {
        n.point.x += by * n.point.y;
        n
    }

    #[test]
    fn subtract_and_intersect_two_squares() {
        let a = rect(0.0, 0.0, 100.0, 100.0);
        let b = rect(50.0, 50.0, 150.0, 150.0);
        let d = boolean(std::slice::from_ref(&a), std::slice::from_ref(&b), BoolOp::Difference, 1.0).unwrap();
        assert_eq!(d.len(), 1);
        assert!((d[0].to_bez().unwrap().area() - 7_500.0).abs() < 1e-6);
        let i = boolean(&[a], &[b], BoolOp::Intersection, 1.0).unwrap();
        assert_eq!(i.len(), 1);
        assert!((i[0].to_bez().unwrap().area() - 2_500.0).abs() < 1e-6);
        // A square inside another, subtracted, punches a clockwise counter.
        let outer = rect(0.0, 0.0, 300.0, 300.0);
        let inner = rect(100.0, 100.0, 200.0, 200.0);
        let o = boolean(&[outer], &[inner], BoolOp::Difference, 1.0).unwrap();
        assert_eq!(o.len(), 2);
        let mut areas: Vec<f64> = o.iter().map(|c| c.to_bez().unwrap().area()).collect();
        areas.sort_by(f64::total_cmp);
        assert_eq!(areas, vec![-10_000.0, 90_000.0]);
    }

    #[test]
    fn a_figure_eight_becomes_two_lobes() {
        // One contour crossing itself once: with the nonzero rule both lobes are filled, one
        // drawn each way.
        let eight = crate::contour::contours_from_bez(&BezPath::from_svg("M0,0 L100,100 L100,0 L0,100 Z").unwrap());
        let out = remove_overlap(&eight, OverlapOptions::default()).unwrap();
        assert_eq!(out.iter().map(|c| c.nodes.len()).sum::<usize>(), 6);
        for c in &out {
            assert!(c.to_bez().unwrap().area() > 0.0, "every lobe is outer, so counter-clockwise");
        }
        let d = coverage_difference(&bez(&eight), &bez(&out)).unwrap();
        assert!(d.max_pixel < 1e-9, "{d:?}");
    }

    #[test]
    fn open_paths_and_stray_nodes_follow_the_option() {
        let open = Contour::new(false, vec![Node::new(Point::new(0.0, 0.0), NodeKind::Line), Node::new(Point::new(10.0, 0.0), NodeKind::Line)]);
        let stray = Contour::new(true, vec![Node::new(Point::new(5.0, 5.0), NodeKind::Line)]);
        let square = rect(0.0, 0.0, 10.0, 10.0);
        let input = [open.clone(), square, stray.clone()];
        let kept = remove_overlap(&input, OverlapOptions { grid: 1.0, open_paths: OpenPaths::Keep }).unwrap();
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[1], open);
        assert_eq!(kept[2], stray);
        let removed = remove_overlap(&input, OverlapOptions::default()).unwrap();
        assert_eq!(removed.len(), 1);
        assert!(removed[0].closed);
    }

    #[test]
    fn a_contour_without_overlaps_comes_back_unchanged() {
        let mut c = crate::contour::contours_from_bez(&BezPath::from_svg("M0,0 L100,0 C150,0 200,50 200,100 L0,100 Z").unwrap()).remove(0);
        c.nodes[1].smooth = true;
        let c = c.tagged();
        let out = remove_overlap(std::slice::from_ref(&c), OverlapOptions::default()).unwrap();
        assert_eq!(out, vec![c]);
        // The same without a grid: input points are restored exactly.
        let mut d = rect(0.25, 0.0, 10.0, 10.0);
        d.nodes[1].point.x = 10.000_01;
        let out = remove_overlap(std::slice::from_ref(&d), OverlapOptions { grid: 0.0, open_paths: OpenPaths::Keep }).unwrap();
        assert_eq!(out, vec![d]);
    }

    #[test]
    fn a_sliver_thinner_than_the_grid_rounds_away() {
        // A slanted bar and its copy moved 37 units right and up overlap in a sliver about a
        // tenth of a unit wide. On the grid nothing is left of it, not a contour of zero area;
        // without the grid the sliver is there.
        let bar = |dx: f64, dy: f64| {
            let path = BezPath::from_svg(&format!(
                "M{},{} L{},{} L{},{} L{},{} Z",
                259.0 + dx,
                dy,
                307.0 + dx,
                dy,
                69.0 + dx,
                810.0 + dy,
                21.0 + dx,
                810.0 + dy
            ))
            .unwrap();
            crate::contour::contours_from_bez(&path)
        };
        let on_grid = boolean(&bar(0.0, 0.0), &bar(37.0, 37.0), BoolOp::Intersection, 1.0).unwrap();
        assert!(on_grid.is_empty(), "{on_grid:?}");
        let exact = boolean(&bar(0.0, 0.0), &bar(37.0, 37.0), BoolOp::Intersection, 0.0).unwrap();
        assert_eq!(exact.len(), 1);
        assert!(exact[0].to_bez().unwrap().area() > 1.0);
    }

    #[test]
    fn a_difference_that_misses_leaves_a_quadratic_spline_whole() {
        // The reference engine splits such a spline at points no other contour touches; the
        // operation keeps the spline's three on-curve points.
        let path = BezPath::from_svg("M10,20 Q10,10 20,15 Q30,20 20,25 Q10,30 10,20 Z").unwrap();
        let a = crate::contour::contours_from_bez(&path);
        let b = crate::contour::contours_from_bez(&(glyphcraft_geom::Affine::translate((37.0, 37.0)) * path));
        let out = boolean(&a, &b, BoolOp::Difference, 1.0).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].nodes.iter().filter(|n| n.on_curve()).count(), 3, "{out:?}");
        let d = coverage_difference(&bez(&a), &bez(&out)).unwrap();
        assert!(d.max_pixel < 1e-9, "{d:?}");
    }

    #[test]
    fn a_smooth_node_that_becomes_a_corner_is_no_longer_smooth() {
        // A circle whose right node lies on the top edge of a block: the merged outline turns there.
        let svg = "M100,50 C100,78 78,100 50,100 C22,100 0,78 0,50 C0,22 22,0 50,0 C78,0 100,22 100,50 Z";
        let mut circle = crate::contour::contours_from_bez(&BezPath::from_svg(svg).unwrap()).remove(0);
        for n in circle.nodes.iter_mut().filter(|n| n.on_curve()) {
            n.smooth = true;
        }
        let out = remove_overlap(&[circle, rect(60.0, -100.0, 200.0, 50.0)], OverlapOptions::default()).unwrap();
        assert_eq!(out.len(), 1);
        let smooth = |x: f64, y: f64| out[0].nodes.iter().find(|n| n.on_curve() && n.point == Point::new(x, y)).map(|n| n.smooth);
        assert_eq!(smooth(100.0, 50.0), Some(false));
        assert_eq!((smooth(50.0, 100.0), smooth(0.0, 50.0), smooth(50.0, 0.0)), (Some(true), Some(true), Some(true)));
    }

    #[test]
    fn identical_curves_keep_their_nodes_at_the_bottom() {
        // The lowest point lies within a curve, on a node of an oval, and between two curves that
        // rise differently.
        for svg in ["M0,75 C0,-25 100,-25 100,75 Z", "M0,50 C0,22 22,0 50,0 C78,0 100,22 100,50 Z", "M0,75 C0,30 40,0 50,0 C70,0 100,30 100,75 Z"] {
            let one = crate::contour::contours_from_bez(&BezPath::from_svg(svg).unwrap()).remove(0);
            let both = [one.clone(), one.clone()];
            let out = remove_overlap(&both, OverlapOptions { grid: 0.0, ..OverlapOptions::default() }).unwrap();
            assert_eq!(out.len(), 1, "{svg}: {out:?}");
            assert_eq!(out[0].nodes.len(), one.nodes.len(), "{svg}: {out:?}");
            let left = boolean(&both[..1], &both[1..], BoolOp::Difference, 0.0).unwrap();
            assert!(left.is_empty(), "{svg}: {left:?}");
        }
    }

    #[test]
    fn a_gap_that_rounding_left_encloses_nothing() {
        let slit = |width: f64| BezPath::from_svg(&format!("M0,0 L0,{width} L40,{width} L40,0 Z")).unwrap();
        assert!(!encloses(&slit(0.001)) && encloses(&slit(0.01)));
        // Drawn the other way round it is a shape, however thin.
        assert!(encloses(&slit(0.001).reverse_subpaths()));
        assert!(!encloses(&BezPath::from_svg("M5,5 Z").unwrap()) && !encloses(&BezPath::from_svg("M0,0 L9,5 Z").unwrap()));
    }

    #[test]
    fn a_spline_off_the_grid_stays_a_spline() {
        // Coordinates in thirds, as interpolation gives them: rounding the engine's input moves the
        // implied points off the midpoints.
        let third = |x: i32, y: i32| Point::new(f64::from(x) / 3.0, f64::from(y) / 3.0);
        let mut nodes = vec![Node::new(third(301, 0), NodeKind::QCurve)];
        let off = [(301, 125), (125, 301), (-125, 301), (-301, 125), (-301, -125), (-125, -301), (125, -301), (301, -125)];
        nodes.extend(off.map(|(x, y)| Node::off(third(x, y))));
        let round = Contour::new(true, nodes);
        let out = remove_overlap(std::slice::from_ref(&round), OverlapOptions { grid: 0.0, ..OverlapOptions::default() }).unwrap();
        assert_eq!(out, vec![round]);
    }

    #[test]
    fn quadratic_splines_stay_splines() {
        let o = |x, y| Node::off(Point::new(x, y));
        let q = Node::new(Point::new(0.0, 0.0), NodeKind::QCurve);
        // One on-curve node and four off-curve nodes: three implied on-curve points.
        let spline = Contour::new(true, vec![q, o(100.0, 0.0), o(100.0, 100.0), o(-100.0, 100.0), o(-100.0, 0.0)]);
        let out = remove_overlap(std::slice::from_ref(&spline), OverlapOptions::default()).unwrap();
        assert_eq!(out, vec![spline]);
    }
}

/// Inputs on which linesweeper 0.5 as published never finishes: it computes inconsistent windings
/// and circles a point building contours from them, or its sweep repeats itself. Each must finish
/// inside the time limit, with a result or a refusal.
#[cfg(test)]
mod hangs {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::coverage_difference;
    use std::time::Duration;

    /// The spike's smallest case: two contours, whole units, one horizontal line.
    pub(crate) const SPIKE: &str = "M648,-423 C162,713 -615,-1 983,-825 C-978,621 216,-353 -245,468 Q493,57 -673,-576 Z \
        M-902,239 C-219,-93 -41,59 169,-315 L254,-315 Q-374,-844 273,247 Z";

    /// The spike's case with the horizontal line tilted by one unit.
    const SPIKE_TILTED: &str = "M648,-423 C162,713 -615,-1 983,-825 C-978,621 216,-353 -245,468 Q493,57 -673,-576 Z \
        M-902,239 C-219,-93 -41,59 169,-315 L254,-314 Q-374,-844 273,247 Z";

    /// Every operation on `svg` (alone, and against a moved copy) returns within a second.
    fn finishes(svg: &str) -> Vec<BezPath> {
        let paths = vec![BezPath::from_svg(svg).unwrap()];
        let input = paths.clone();
        let out = crate::run_with_time_limit(Duration::from_secs(1), move || crate::union(&input)).unwrap().unwrap();
        let (a, b) = (paths.clone(), vec![glyphcraft_geom::Affine::translate((37.0, 11.0)) * paths[0].clone()]);
        for op in [BoolOp::Union, BoolOp::Difference, BoolOp::Intersection, BoolOp::Exclusion] {
            let (a, b) = (a.clone(), b.clone());
            crate::run_with_time_limit(Duration::from_secs(1), move || binary(&a, &b, op)).unwrap().unwrap();
        }
        out
    }

    #[test]
    fn self_crossing_curves_beside_a_horizontal_line_finish() {
        let out = finishes(SPIKE);
        // The result is as close to its input as the tilted case's is to its input. (Both differ by
        // about 2.7% of the ink, from the first contour's self-crossing cubics.)
        let d = coverage_difference(&[BezPath::from_svg(SPIKE).unwrap()], &out).unwrap();
        let tilted = [BezPath::from_svg(SPIKE_TILTED).unwrap()];
        let t = coverage_difference(&tilted, &crate::union(&tilted).unwrap()).unwrap();
        assert!(d.total < t.total + 50.0, "{d:?} {t:?}");
    }

    /// Reduced from random case seed 0xff791d6c53d4bf30: the quadratic from (100,400) ends where
    /// it starts, and split in two it is a pair of straight curves on top of each other that the
    /// other curves cross. linesweeper never finished building the topology.
    const STACKED_STRAIGHT: &str = "M100,400 Q300,0,100,400 L200,400 Q0,400,400,0 Z M0,0 C400,400,100,0,100,400 L200,400 Z";
    /// The same with the pair written out as two straight quadratics and as two straight cubics.
    const STACKED_QUADS: &str = "M100,400 Q150,300,200,200 Q150,300,100,400 L200,400 Q0,400,400,0 Z M0,0 C400,400,100,0,100,400 L200,400 Z";
    const STACKED_CUBICS: &str =
        "M100,400 C130,340,170,260,200,200 C170,260,130,340,100,400 L200,400 Q0,400,400,0 Z M0,0 C400,400,100,0,100,400 L200,400 Z";
    /// The whole random case.
    const RANDOM_CASE: &str = "M100,400 C100,400 300,0 100,400 L100,400 C0,400 100,0 0,400 C200,100 400,0 200,100 Q200,200 100,400 L0,200 Q200,100 0,400 L100,100 C300,0 200,100 0,200 Q400,100 200,200 Q100,0 200,300 L400,400 Q300,0 100,400 Q300,100 200,100 L200,200 L200,400 L400,300 C200,400 0,0 300,100 C200,400 0,400 400,100 C400,100 100,200 100,400 Q300,400 400,200 L100,100 L400,100 C0,100 0,300 400,300 Q100,400 200,400 Q0,400 400,0 Q400,400 100,100 L200,300 C300,300 300,400 200,300 L200,100 Q0,300 0,300 Z M400,200 L400,100 L400,100 C400,400 100,300 0,300 L300,200 L300,400 C0,300 100,200 0,300 C400,100 300,400 200,200 C300,400 400,0 200,400 C0,300 0,200 0,200 Q400,100 400,100 Z M0,0 Q100,200 200,0 L100,400 L300,400 C100,100 0,0 100,400 Q200,300 200,300 C100,200 300,0 400,100 C300,300 200,400 300,0 L300,300 L300,300 C400,400 100,0 100,400 Q200,200 100,300 Q300,0 200,400 Z M0,200 C100,300 100,400 100,300 C200,0 300,300 200,200 L200,200 C200,0 400,0 0,100 C100,200 100,400 100,0 C400,400 100,200 100,200 Z";

    #[test]
    fn straight_curves_on_top_of_each_other_finish() {
        for svg in [STACKED_STRAIGHT, STACKED_QUADS, STACKED_CUBICS, RANDOM_CASE] {
            let paths = vec![BezPath::from_svg(svg).unwrap()];
            let input = paths.clone();
            let out = crate::run_with_time_limit(Duration::from_secs(1), move || crate::union(&input)).unwrap().unwrap();
            let d = coverage_difference(&paths, &out).unwrap();
            assert!(d.within(0.5, 0.005), "{svg}: {d:?}");
            let contours = crate::contours_from_bez(&paths[0]);
            crate::run_with_time_limit(Duration::from_secs(1), move || remove_overlap(&contours, OverlapOptions::default())).unwrap().unwrap();
        }
    }

    #[test]
    fn a_straight_curve_keeps_its_handles() {
        // The right edge of the first square is a cubic with its handles on the edge; the second
        // square overlaps the left half. The edge goes to the engine as a line and comes back
        // as the curve, with the same off-curve nodes.
        let edge = crate::contours_from_bez(&BezPath::from_svg("M0,0 L100,0 C100,30 100,70 100,100 L0,100 Z").unwrap());
        let other = crate::fixtures::rect(-50.0, 20.0, 50.0, 80.0);
        let out = remove_overlap(&[edge[0].clone(), other], OverlapOptions::default()).unwrap();
        assert_eq!(out.len(), 1);
        let offs: Vec<Point> = out[0].nodes.iter().filter(|n| !n.on_curve()).map(|n| n.point).collect();
        assert_eq!(offs, vec![Point::new(100.0, 30.0), Point::new(100.0, 70.0)], "{out:?}");
        // Drawn the other way round, the handles come back in the other order.
        let reversed = crate::contours_from_bez(&BezPath::from_svg("M0,0 L0,100 L100,100 C100,70 100,30 100,0 Z").unwrap());
        let out = remove_overlap(&reversed, OverlapOptions::default()).unwrap();
        let offs: Vec<Point> = out[0].nodes.iter().filter(|n| !n.on_curve()).map(|n| n.point).collect();
        assert_eq!(offs.len(), 2, "{out:?}");
        assert!((out[0].to_bez().unwrap().area() - 10_000.0).abs() < 1e-6);
    }

    /// Reduced from random case seed 0x6645dc1e4cf59b34. Two quadratics meet at (400,100), both
    /// tangent to the vertical there, a horizontal line starts at that point and a cubic has a
    /// control point on it. The sweep of linesweeper 0.5 as published never finishes on it, and its
    /// memory grows while it runs. No check before the engine catches it; the step limit of our
    /// copy (`vendor/linesweeper`) does, and a turned input finishes. When a new release resolves
    /// the case, this test fails: see `VENDORED.md` there.
    const SWEEP_HANG: &str = "M200,0 L0,0 Q400,200,400,100 Z M300,200 L100,300 Q400,0,400,100 L0,100 C300,100,400,100,300,300 L300,0 Z";

    #[test]
    fn a_sweep_without_end_stops_and_runs_again_on_the_turned_input() {
        let path = BezPath::from_svg(SWEEP_HANG).unwrap();
        let (paths, unprepared) = (vec![path.clone()], crate::prepare(std::slice::from_ref(&path)).unwrap());
        let first =
            crate::run_with_time_limit(crate::TIME_LIMIT, move || topology(&unprepared, &BezPath::new(), 1e-6).map(|top| top.is_some())).unwrap();
        assert_eq!(first, Ok(false), "the first sweep reaches its step limit");
        let out = crate::run_with_time_limit(crate::TIME_LIMIT, move || crate::union(&paths)).unwrap().unwrap();
        assert!(crate::coverage_difference(&[path], &out).unwrap().within(0.5, 0.005), "{out:?}");
    }

    /// The straight curves that `prepare` turns into lines, given to the engine as they are: its
    /// sweep has to end by itself, with a topology or at the step limit.
    #[test]
    fn the_engine_ends_on_stacked_curves_without_preparation() {
        for svg in [STACKED_QUADS, STACKED_CUBICS] {
            let path = BezPath::from_svg(svg).unwrap();
            let out = crate::run_with_time_limit(crate::TIME_LIMIT, move || topology(&path, &BezPath::new(), 1e-6).map(|_| ()));
            assert!(matches!(out, Ok(Ok(()) | Err(PathOpError::Engine(_)))), "{svg}: {out:?}");
        }
    }

    /// The step limit leaves room for real work: the edges of 40 slanted bars cross those of 40
    /// others 6,400 times.
    #[test]
    fn many_crossings_stay_inside_the_step_limit() {
        let bar = |x: f64| BezPath::from_svg(&format!("M{x},0 L{},1 L{},2001 L{},2000 Z", x + 20.0, x + 27.0, x + 7.0)).unwrap();
        let down: Vec<BezPath> = (0..40).map(|i| bar(f64::from(i) * 50.0)).collect();
        let across: Vec<BezPath> = down.iter().map(|p| Affine::new([0.0, 1.0, -1.0, 0.0, 2000.0, 0.0]) * p.clone()).collect();
        let out = crate::run_with_time_limit(crate::TIME_LIMIT, move || binary(&down, &across, BoolOp::Intersection)).unwrap().unwrap();
        assert!(out.len() > 1_400, "{}", out.len());
    }

    #[test]
    fn a_turned_result_comes_back_on_the_input_points() {
        let paths = vec![BezPath::from_svg(SPIKE).unwrap()];
        let input: HashSet<(u64, u64)> = paths[0].elements().iter().filter_map(|e| e.end_point()).map(|p| (p.x.to_bits(), p.y.to_bits())).collect();
        let out = crate::union(&paths).unwrap();
        let kept =
            out.iter().flat_map(|p| p.elements()).filter_map(|e| e.end_point()).filter(|p| input.contains(&(p.x.to_bits(), p.y.to_bits()))).count();
        assert!(kept >= 3, "{out:?}");
    }
}
