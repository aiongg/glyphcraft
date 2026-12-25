//! Cut with Line, the Knife tool's operation (`path.cutWithLine`, docs/spec/03a › Knife).

use std::collections::HashMap;

use glyphcraft_geom::{CutAxis, CutPlace, Line, Point, Vec2, carry_cut};

use crate::contour::{Contour, Piece, RNode, Ring, SplitSegment, round_to_grid, split_segment, unit_roots};
use crate::graph::{Graph, Rewired, assemble};
use crate::{MERGE_DISTANCE, PathOpError, check};

/// A crossing this close to the end of a piece's parameter range, and within [`MERGE_DISTANCE`] of
/// the point there, is at that point. Where the line is tangent to the curve at the point, rounding
/// moves the crossing by the square root of the error in the coordinates, about 1e-8.
const T_NODE: f64 = 1e-6;
/// Bisection steps when locating a crossing; 2⁻⁶⁰ of a segment is far below any unit.
const BISECTION_STEPS: usize = 60;

/// Where a crossing lies on its contour.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    /// At a ring node.
    Node(usize),
    /// Inside the segment that ends at a ring node: piece and parameter. At the implied point where
    /// two pieces of a spline meet it is parameter 1 of the first of them.
    Inside { seg: usize, piece: usize, t: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Crossing {
    contour: usize,
    closed: bool,
    at: At,
    /// +1 where the contour crosses from the right of the line to its left, −1 the other way.
    sign: i32,
    /// Position along the cut: 0 at `from`, 1 at `to`.
    s: f64,
}

/// Cut with Line on one layer's contours: the segment from `from` to `to` cuts every contour it
/// crosses. Along the line, the crossings with closed contours are walked in order, counting the
/// nonzero winding; each stretch that goes inside and comes back out pairs every entry with an
/// exit ([`pair_run`]), and each pair is joined by straight segments along the cut, so the pieces
/// close along the line, each on one side of it, and pieces of overlapping contours join one
/// another. A stretch that starts or ends inside a shape (the cut stops inside it) is not cut. An open contour is split where the line
/// crosses it. New points are rounded to `grid`. Points where the line only touches a contour
/// are not crossings.
pub fn cut_with_line(contours: &[Contour], from: Point, to: Point, grid: f64) -> Result<Rewired, PathOpError> {
    cut_at(contours, &find_cuts(contours, from, to)?, grid)
}

/// Where a line cuts contours: places on their segments, which [`cut_at`] cuts at on these contours or on others with
/// the same node types.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cuts {
    /// Crossings of closed contours, joined along the line.
    pairs: Vec<(Crossing, Crossing)>,
    /// Crossings of open contours, which are split there.
    splits: Vec<Crossing>,
}

impl Cuts {
    /// These cuts, which the line from `line.0` to `line.1` makes in `here`, for `there`: contours with the same node types,
    /// such as those of another master. A level or upright cut stays so ([`carry_cut`]); the error is the way it runs, when it
    /// can't.
    pub fn carried(&self, line: (Point, Point), here: &[Contour], there: &[Contour], grid: f64) -> Result<Result<Cuts, CutAxis>, PathOpError> {
        let rings = |contours: &[Contour]| contours.iter().map(Ring::from_contour).collect::<Result<Vec<_>, _>>();
        let (here, there) = (rings(here)?, rings(there)?);
        let mut crossings: Vec<Crossing> = self.pairs.iter().flat_map(|(a, b)| [*a, *b]).chain(self.splits.iter().copied()).collect();
        // A crossing without a place there is left out by [`cut_at`].
        let Some(places) = crossings.iter().map(|x| place(x, &here, &there)).collect::<Option<Vec<_>>>() else { return Ok(Ok(self.clone())) };
        let ts = match carry_cut(line, &places, grid) {
            Ok(ts) => ts,
            Err(axis) => return Ok(Err(axis)),
        };
        for ((x, place), carried) in crossings.iter_mut().zip(&places).zip(ts) {
            if let (At::Inside { t, .. }, CutPlace::Inside { .. }) = (&mut x.at, place) {
                *t = carried;
            }
        }
        let (paired, splits) = crossings.split_at(self.pairs.len().saturating_mul(2));
        let pairs = paired.chunks_exact(2).filter_map(|pair| if let [a, b] = pair { Some((*a, *b)) } else { None }).collect();
        Ok(Ok(Cuts { pairs, splits: splits.to_vec() }))
    }
}

/// Where the crossing `x` of `here` is on both drawings.
fn place(x: &Crossing, here: &[Ring], there: &[Ring]) -> Option<CutPlace> {
    let (here, there) = (here.get(x.contour)?, there.get(x.contour)?);
    match x.at {
        At::Node(k) => Some(CutPlace::Fixed(here.nodes.get(k)?.node.point, there.nodes.get(k)?.node.point)),
        At::Inside { seg, piece, t } => {
            let of = |ring: &Ring| ring.seg(seg)?.pieces().get(piece).copied();
            let (a, b) = (of(here)?, of(there)?);
            // At a point between two pieces no node is added, so the cut has to go through that point there too.
            if t >= 1.0 {
                return Some(CutPlace::Fixed(a.end(), b.end()));
            }
            Some(CutPlace::Inside { on: (x.contour, seg, piece), here: a.into(), there: b.into(), t })
        }
    }
}

impl From<Piece> for glyphcraft_geom::Piece {
    fn from(piece: Piece) -> Self {
        match piece {
            Piece::Line(a, b) => glyphcraft_geom::Piece::Line(Line::new(a, b)),
            Piece::Quad(q) => glyphcraft_geom::Piece::Quad(q),
            Piece::Cubic(c) => glyphcraft_geom::Piece::Cubic(c),
        }
    }
}

/// The cuts of [`cut_with_line`].
pub fn find_cuts(contours: &[Contour], from: Point, to: Point) -> Result<Cuts, PathOpError> {
    for v in [from.x, from.y, to.x, to.y] {
        check(v)?;
    }
    let total: usize = contours.iter().map(|c| c.nodes.len()).sum();
    if total > crate::MAX_NODES {
        return Err(PathOpError::TooManyNodes(total));
    }
    let dir = to - from;
    let len2 = dir.hypot2();
    if len2 < 1e-12 {
        return Ok(Cuts::default());
    }
    let rings = contours.iter().map(Ring::from_contour).collect::<Result<Vec<_>, _>>()?;
    let side = |p: Point| dir.cross(p - from);
    let mut crossings = Vec::new();
    for (ci, ring) in rings.iter().enumerate() {
        for j in ring.segment_ends() {
            let Some(seg) = ring.seg(j) else { continue };
            let pieces = seg.pieces();
            let last = pieces.len().saturating_sub(1);
            for (pi, piece) in pieces.iter().enumerate() {
                for (t, sign) in piece_crossings(piece, dir, &side) {
                    let near = |p: Point| piece.eval(t).distance(p) <= MERGE_DISTANCE;
                    let at_start = t <= T_NODE && near(piece.start());
                    let at_end = t >= 1.0 - T_NODE && near(piece.end());
                    let at = if pi == 0 && at_start {
                        At::Node(ring.prev(j).unwrap_or(j))
                    } else if pi == last && at_end {
                        At::Node(j)
                    } else if at_start {
                        At::Inside { seg: j, piece: pi.saturating_sub(1), t: 1.0 }
                    } else if at_end {
                        At::Inside { seg: j, piece: pi, t: 1.0 }
                    } else {
                        At::Inside { seg: j, piece: pi, t }
                    };
                    let s = (piece.eval(t) - from).dot(dir) / len2;
                    crossings.push(Crossing { contour: ci, closed: ring.closed, at, sign, s });
                }
            }
        }
    }
    cancel_touches(&mut crossings);

    // Pairs of crossings of closed contours, and lone crossings of open ones.
    let mut closed: Vec<&Crossing> = crossings.iter().filter(|x| x.closed).collect();
    closed.sort_by(|a, b| a.s.total_cmp(&b.s));
    let mut pairs: Vec<(Crossing, Crossing)> = Vec::new();
    let mut winding = 0i32;
    let mut run: Vec<Crossing> = Vec::new();
    let mut in_run = false;
    for x in closed {
        if x.s < 0.0 {
            winding += x.sign;
            continue;
        }
        if x.s > 1.0 {
            break;
        }
        let before = winding;
        winding += x.sign;
        if before == 0 && winding != 0 {
            run.clear();
            run.push(*x);
            in_run = true;
        } else if in_run {
            run.push(*x);
            if winding == 0 {
                pairs.extend(pair_run(&run));
                in_run = false;
            }
        }
    }
    let splits: Vec<Crossing> = crossings.iter().filter(|x| !x.closed && (0.0..=1.0).contains(&x.s)).copied().collect();
    Ok(Cuts { pairs, splits })
}

/// Pairs the crossings of one stretch: each exit with the last entry still open, an entry being a crossing that raises
/// the depth of the filled area. Joining an entry with an exit leaves the paths on either side of the line; joining two
/// entries would take both across it.
fn pair_run(run: &[Crossing]) -> Vec<(Crossing, Crossing)> {
    let Some(enters) = run.first().map(|x| x.sign) else { return Vec::new() };
    let mut open = Vec::new();
    let mut pairs = Vec::with_capacity(run.len() / 2);
    for x in run {
        if x.sign == enters {
            open.push(*x);
        } else if let Some(entry) = open.pop() {
            pairs.push((entry, *x));
        }
    }
    pairs
}

/// Cuts `contours` at `cuts`, found on them or on contours with the same node types. New points are rounded to `grid`.
/// A cut that has no place on them is left out.
pub fn cut_at(contours: &[Contour], cuts: &Cuts, grid: f64) -> Result<Rewired, PathOpError> {
    let total: usize = contours.iter().map(|c| c.nodes.len()).sum();
    if total > crate::MAX_NODES {
        return Err(PathOpError::TooManyNodes(total));
    }
    let Cuts { pairs, splits } = cuts;
    let rings = contours.iter().map(Ring::from_contour).collect::<Result<Vec<_>, _>>()?;
    if pairs.is_empty() && splits.is_empty() {
        return Ok(Rewired::unchanged(contours));
    }

    // New nodes where the used crossings lie inside segments.
    let used: Vec<Crossing> = pairs.iter().flat_map(|(a, b)| [*a, *b]).chain(splits.iter().copied()).collect();
    let mut involved = vec![false; contours.len()];
    for x in &used {
        if let Some(v) = involved.get_mut(x.contour) {
            *v = true;
        }
    }
    let mut graph = Graph::default();
    let mut ids: HashMap<(usize, usize), usize> = HashMap::new();
    let mut inside_ids: HashMap<(usize, usize, usize, u64), usize> = HashMap::new();
    for (ci, ring) in rings.iter().enumerate() {
        if !involved.get(ci).copied().unwrap_or(false) {
            continue;
        }
        let cuts: Vec<(usize, usize, f64)> = used
            .iter()
            .filter(|x| x.contour == ci)
            .filter_map(|x| match x.at {
                At::Inside { seg, piece, t } => Some((seg, piece, t)),
                At::Node(_) => None,
            })
            .collect();
        let (cut_ring, old_index, new_index) = insert_cuts(ring, &cuts, grid);
        let base = graph.add_ring(ci, &cut_ring);
        for (old, new) in old_index.iter().enumerate() {
            ids.insert((ci, old), base + new);
        }
        for ((seg, piece, t), new) in new_index {
            inside_ids.insert((ci, seg, piece, t), base + new);
        }
    }
    let id_of = |x: &Crossing| match x.at {
        At::Node(k) => ids.get(&(x.contour, k)).copied(),
        At::Inside { seg, piece, t } => inside_ids.get(&(x.contour, seg, piece, t.to_bits())).copied(),
    };
    for x in &used {
        if let Some(g) = id_of(x).and_then(|id| graph.get_mut(id)) {
            g.r.mark = true;
        }
    }
    for (a, b) in pairs {
        if let (Some(a), Some(b)) = (id_of(a), id_of(b)) {
            graph.rewire(a, b);
        }
    }
    for x in splits {
        if let Some(id) = id_of(x) {
            graph.split(id);
        }
    }
    Ok(assemble(contours, &involved, graph.trace()))
}

/// Parameters where `piece` crosses the line, with the sign of each crossing. A point on the line
/// counts as left of it, so each change of side is found once, at a node or inside one piece. Two
/// opposite crossings within [`MERGE_DISTANCE`] of each other are a touch, and left out.
fn piece_crossings(piece: &Piece, dir: Vec2, side: &impl Fn(Point) -> f64) -> Vec<(f64, i32)> {
    let (a, b, c) = piece.deriv_coeffs();
    let mut ts = vec![0.0];
    ts.extend(unit_roots(dir.cross(a), dir.cross(b), dir.cross(c)));
    ts.push(1.0);
    let value = |t: f64| {
        if t <= 0.0 {
            side(piece.start())
        } else if t >= 1.0 {
            side(piece.end())
        } else {
            side(piece.eval(t))
        }
    };
    let mut out: Vec<(f64, i32)> = Vec::new();
    for w in ts.windows(2) {
        let [t0, t1] = w else { continue };
        let (left0, left1) = (value(*t0) >= 0.0, value(*t1) >= 0.0);
        if left0 == left1 {
            continue;
        }
        let (mut lo, mut hi) = (*t0, *t1);
        for _ in 0..BISECTION_STEPS {
            let mid = 0.5 * (lo + hi);
            if (value(mid) >= 0.0) == left0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let (t, sign) = (0.5 * (lo + hi), if left1 { 1 } else { -1 });
        if out.last().is_some_and(|&(u, s)| s != sign && piece.eval(u).distance(piece.eval(t)) <= MERGE_DISTANCE) {
            out.pop();
        } else {
            out.push((t, sign));
        }
    }
    out
}

/// Removes pairs of opposite crossings at the same node or implied point: the contour touches the
/// line there and goes back.
fn cancel_touches(crossings: &mut Vec<Crossing>) {
    // By contour, node, and for an implied point the piece that ends there.
    let mut at_node: HashMap<(usize, usize, Option<usize>), Vec<usize>> = HashMap::new();
    for (i, x) in crossings.iter().enumerate() {
        let place = match x.at {
            At::Node(k) => (x.contour, k, None),
            At::Inside { seg, piece, t } if t >= 1.0 => (x.contour, seg, Some(piece)),
            At::Inside { .. } => continue,
        };
        at_node.entry(place).or_default().push(i);
    }
    let mut gone = vec![false; crossings.len()];
    for list in at_node.values() {
        let (mut ups, mut downs): (Vec<usize>, Vec<usize>) = list.iter().copied().partition(|&i| crossings.get(i).is_some_and(|x| x.sign > 0));
        while let (Some(u), Some(d)) = (ups.pop(), downs.pop()) {
            for i in [u, d] {
                if let Some(g) = gone.get_mut(i) {
                    *g = true;
                }
            }
        }
    }
    let mut i = 0;
    crossings.retain(|_| {
        let keep = !gone.get(i).copied().unwrap_or(false);
        i += 1;
        keep
    });
}

/// `ring` with a node at each cut (segment, piece, parameter), rounded to `grid`. Returns the new
/// ring, the new index of each old node, and the new index of each cut, keyed by the cut with
/// its parameter's bits.
#[allow(clippy::type_complexity)]
fn insert_cuts(ring: &Ring, cuts: &[(usize, usize, f64)], grid: f64) -> (Ring, Vec<usize>, Vec<((usize, usize, u64), usize)>) {
    let mut out: Vec<RNode> = Vec::with_capacity(ring.len() + cuts.len());
    let mut old_index = Vec::with_capacity(ring.len());
    let mut new_index = Vec::with_capacity(cuts.len());
    let mut tail: Vec<RNode> = Vec::new();
    let mut tail_cuts: Vec<(usize, (usize, usize, u64))> = Vec::new();
    // In segment order, so that each segment's cuts are the next ones.
    let mut cuts = cuts.to_vec();
    cuts.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)));
    let mut next = cuts.iter().copied().peekable();
    for j in 0..ring.len() {
        let mut here: Vec<(usize, f64)> = Vec::new();
        while let Some((_, piece, t)) = next.next_if(|(segment, _, _)| *segment == j) {
            here.push((piece, t));
        }
        here.dedup();
        let split = if here.is_empty() { None } else { split_segment(ring, j, &here) };
        let Some(SplitSegment { mut nodes, at }) = split else {
            old_index.push(out.len());
            if let Some(r) = ring.nodes.get(j) {
                out.push(r.clone());
            }
            continue;
        };
        let new = nodes.len().saturating_sub(1);
        for (i, r) in nodes.iter_mut().enumerate() {
            for c in &mut r.ctrl {
                c.point = round_to_grid(c.point, grid);
            }
            if i < new {
                r.node.point = round_to_grid(r.node.point, grid);
            }
        }
        // Each cut with the place of its node among `nodes`.
        let made: Vec<(usize, (usize, usize, u64))> = here.iter().zip(at).filter_map(|((p, t), i)| Some((i?, (j, *p, t.to_bits())))).collect();
        if j == 0 && ring.closed {
            // The start stays first; the closing segment's new nodes go at the end.
            let end = nodes.pop();
            old_index.push(out.len());
            out.extend(end);
            (tail, tail_cuts) = (nodes, made);
        } else {
            let base = out.len();
            old_index.push(base + new);
            new_index.extend(made.into_iter().map(|(i, cut)| (cut, base + i)));
            out.extend(nodes);
        }
    }
    let base = out.len();
    new_index.extend(tail_cuts.into_iter().map(|(i, cut)| (cut, base + i)));
    out.extend(tail);
    (Ring { closed: ring.closed, nodes: out }, old_index, new_index)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::contour::contours_from_bez;
    use crate::coverage_difference;
    use crate::fixtures::rect;
    use glyphcraft_geom::{BezPath, Shape};

    fn bez(cs: &[Contour]) -> Vec<BezPath> {
        cs.iter().map(|c| c.to_bez().unwrap()).collect()
    }

    #[test]
    fn a_cut_through_an_o_gives_two_closed_halves() {
        // An O: a circle-like outer contour and a counter drawn the other way.
        let svg = "M0,-100 C55,-100 100,-55 100,0 C100,55 55,100 0,100 C-55,100 -100,55 -100,0 C-100,-55 -55,-100 0,-100 Z \
                   M0,-50 C-28,-50 -50,-28 -50,0 C-50,28 -28,50 0,50 C28,50 50,28 50,0 C50,-28 28,-50 0,-50 Z";
        let o = contours_from_bez(&BezPath::from_svg(svg).unwrap());
        let out = cut_with_line(&o, Point::new(10.0, -150.0), Point::new(10.0, 150.0), 1.0).unwrap();
        assert_eq!(out.contours.len(), 2);
        assert!(out.contours.iter().all(|c| c.closed));
        for c in &out.contours {
            assert!(c.to_bez().unwrap().area() > 0.0);
        }
        // Four crossings, each a node on both sides of the cut.
        assert_eq!(out.selection.len(), 8);
        let d = coverage_difference(&bez(&o), &bez(&out.contours)).unwrap();
        assert!(d.within(0.5, 0.005), "{d:?}");
    }

    /// A round shape drawn as one quadratic spline: an on-curve node at the right and off-curve nodes
    /// at the corners of an octagon, so its implied points are on the axes and the diagonals.
    fn quadratic_round() -> Contour {
        use crate::contour::{Node, NodeKind};
        let off = [(100.0, 40.0), (40.0, 100.0), (-40.0, 100.0), (-100.0, 40.0), (-100.0, -40.0), (-40.0, -100.0), (40.0, -100.0), (100.0, -40.0)];
        let mut nodes = vec![Node { smooth: true, ..Node::new(Point::new(100.0, 0.0), NodeKind::QCurve) }];
        nodes.extend(off.iter().map(|&(x, y)| Node::off(Point::new(x, y))));
        Contour::new(true, nodes)
    }

    #[test]
    fn a_cut_through_a_quadratic_spline_keeps_the_whole_shape() {
        let round = [quadratic_round()];
        // Through the inside of two pieces, then through the implied points at the top and bottom.
        for x in [20.0, 0.0] {
            let out = cut_with_line(&round, Point::new(x, -150.0), Point::new(x, 150.0), 1.0).unwrap();
            assert_eq!(out.contours.len(), 2, "x = {x}: {:?}", out.contours);
            assert!(out.contours.iter().all(|c| c.closed && c.to_bez().unwrap().area() > 0.0));
            let d = coverage_difference(&bez(&round), &bez(&out.contours)).unwrap();
            assert!(d.within(0.6, 0.01), "x = {x}: {d:?}");
        }
        // A line that touches the shape at the implied point at its top changes nothing.
        let touch = cut_with_line(&round, Point::new(-150.0, 100.0), Point::new(150.0, 100.0), 1.0).unwrap();
        assert_eq!(touch.contours, round.to_vec());
    }

    #[test]
    fn a_line_along_the_top_of_a_round_shape_only_touches_it() {
        // The node at the top is smooth, and stays so.
        let svg = "M0,-100 C55,-100 100,-55 100,0 C100,55 55,100 0,100 C-55,100 -100,55 -100,0 C-100,-55 -55,-100 0,-100 Z";
        let mut round = contours_from_bez(&BezPath::from_svg(svg).unwrap());
        for n in round[0].nodes.iter_mut().filter(|n| n.on_curve()) {
            n.smooth = true;
        }
        for y in [100.0, -100.0] {
            let out = cut_with_line(&round, Point::new(-150.0, y), Point::new(150.0, y), 1.0).unwrap();
            assert_eq!(out.contours, round, "y = {y}");
            assert!(out.selection.is_empty());
        }
    }

    #[test]
    fn a_square_cut_in_two() {
        let out = cut_with_line(&[rect(0.0, 0.0, 100.0, 100.0)], Point::new(40.0, -10.0), Point::new(40.0, 110.0), 1.0).unwrap();
        assert_eq!(out.contours.len(), 2);
        assert_eq!(out.sources, vec![0, 0]);
        let mut areas: Vec<f64> = out.contours.iter().map(|c| c.to_bez().unwrap().area()).collect();
        areas.sort_by(f64::total_cmp);
        assert_eq!(areas, vec![4_000.0, 6_000.0]);
        assert!(out.contours.iter().all(|c| c.nodes.len() == 4));
    }

    /// The signed areas of the pieces left of x = `at` and right of it, sorted. Every piece must lie on one side.
    fn sides(cs: &[Contour], at: f64) -> (Vec<f64>, Vec<f64>) {
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for path in bez(cs) {
            let b = path.bounding_box();
            assert!(b.x1 <= at || b.x0 >= at, "a piece crosses the cut: {b:?}");
            if b.x1 <= at { left.push(path.area()) } else { right.push(path.area()) }
        }
        left.sort_by(f64::total_cmp);
        right.sort_by(f64::total_cmp);
        (left, right)
    }

    #[test]
    fn the_pieces_of_overlapping_paths_lie_on_either_side_of_the_cut() {
        // The cut enters a, then b, leaves a, then b. The pieces on each side are joined into one path, whose area
        // counts the overlap twice.
        let (a, b) = (rect(0.0, 0.0, 100.0, 100.0), rect(20.0, 50.0, 180.0, 200.0));
        for cs in [[a.clone(), b.clone()], [b.clone(), a.clone()]] {
            for (from, to) in [(-10.0, 210.0), (210.0, -10.0)] {
                let out = cut_with_line(&cs, Point::new(40.0, from), Point::new(40.0, to), 1.0).unwrap();
                assert_eq!(sides(&out.contours, 40.0), (vec![7_000.0], vec![27_000.0]));
                let d = coverage_difference(&bez(&cs), &bez(&out.contours)).unwrap();
                assert!(d.within(0.5, 0.005), "{d:?}");
            }
        }
        // Both drawn clockwise: the winding is negative all along the cut.
        let turned = [a.reversed().unwrap(), b.reversed().unwrap()];
        let out = cut_with_line(&turned, Point::new(40.0, -10.0), Point::new(40.0, 210.0), 1.0).unwrap();
        assert_eq!(sides(&out.contours, 40.0), (vec![-7_000.0], vec![-27_000.0]));
        // One inside the other: each is cut on its own.
        let inside = [a, rect(20.0, 20.0, 80.0, 60.0)];
        let out = cut_with_line(&inside, Point::new(40.0, -10.0), Point::new(40.0, 210.0), 1.0).unwrap();
        assert_eq!(sides(&out.contours, 40.0), (vec![800.0, 4_000.0], vec![1_600.0, 6_000.0]));
    }

    #[test]
    fn a_path_over_a_counter_is_cut_with_the_o() {
        // The bar starts in the lower stroke of the O and ends above the O, so the counter's crossings lie inside it.
        let o = [rect(0.0, 0.0, 300.0, 300.0), rect(100.0, 100.0, 200.0, 200.0).reversed().unwrap()];
        let bar = rect(140.0, 50.0, 160.0, 400.0);
        for cs in [[o[0].clone(), o[1].clone(), bar.clone()], [bar, o[1].clone(), o[0].clone()]] {
            let out = cut_with_line(&cs, Point::new(150.0, -10.0), Point::new(150.0, 410.0), 1.0).unwrap();
            let (left, right) = sides(&out.contours, 150.0);
            assert_eq!((left.iter().sum::<f64>(), right.iter().sum::<f64>()), (43_500.0, 43_500.0));
            let d = coverage_difference(&bez(&cs), &bez(&out.contours)).unwrap();
            assert!(d.within(0.5, 0.005), "{d:?}");
        }
    }

    #[test]
    fn a_cut_that_stops_inside_or_misses_changes_nothing() {
        let square = [rect(0.0, 0.0, 100.0, 100.0)];
        let inside = cut_with_line(&square, Point::new(40.0, -10.0), Point::new(40.0, 50.0), 1.0).unwrap();
        assert_eq!(inside.contours, square.to_vec());
        let miss = cut_with_line(&square, Point::new(200.0, -10.0), Point::new(200.0, 50.0), 1.0).unwrap();
        assert_eq!(miss.contours, square.to_vec());
        // A line through a corner only touches the square.
        let touch = cut_with_line(&square, Point::new(-50.0, 50.0), Point::new(50.0, -50.0), 1.0).unwrap();
        assert_eq!(touch.contours, square.to_vec());
    }

    #[test]
    fn an_open_path_is_split_where_the_line_crosses_it() {
        let open = contours_from_bez(&BezPath::from_svg("M0,0 L100,0 L100,100").unwrap());
        let out = cut_with_line(&open, Point::new(50.0, -10.0), Point::new(50.0, 10.0), 1.0).unwrap();
        assert_eq!(out.contours.len(), 2);
        assert!(out.contours.iter().all(|c| !c.closed));
        assert_eq!(out.contours[0].nodes.len(), 2);
        assert_eq!(out.contours[1].nodes.len(), 3);
    }
}
