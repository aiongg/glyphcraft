//! The Eraser's operation (`path.erase`, docs/spec/03a › Erase): the area a round or square tip covers on its way, taken
//! out of closed contours and off open ones.
//!
//! - A closed contour loses the area and stays closed: what is left of it is one closed contour or several. It goes
//!   together with the holes and islands the area reaches in it, so a bite into a hole joins the two edges.
//!   Contours that only overlap stay contours of their own.
//! - An open contour is a line without an inside: it is cut where it enters and leaves the area, and the parts between go.
//! - Contours the area does not cover come back as they were, node for node.
//! - Contours keep their direction, whichever way a font draws its outer edges.

use std::collections::HashMap;

use glyphcraft_geom::fit::fit_polyline;
use glyphcraft_geom::{BezPath, Point, Rect, Shape, Vec2};

use crate::contour::{Contour, NodeKind, Piece, RNode, Ring, contours_from_bez, round_to_grid, split_segment};
use crate::{BoolOp, Cap, Join, MAX_NODES, PathOpError, StrokeStyle, binary, boolean, check, stroke_outline, union};

/// Most positions the way of an eraser may have; as many as a fitted stroke takes.
pub const MAX_ERASER_WAY: usize = glyphcraft_geom::fit::MAX_FIT_POINTS;
/// The sizes an eraser may have, in font units.
pub const ERASER_SIZES: std::ops::RangeInclusive<f64> = 1.0..=1000.0;
/// Least area, in square units, that counts as covered. A tip that touches an edge covers nothing.
const MIN_COVERED: f64 = 0.01;
/// Handle length of a quarter circle with radius 1.
const QUARTER: f64 = 0.552_284_749_830_793_4;
/// Places a piece of a line is looked at for the area's edge: at least this many, and at most.
const LOOKS: std::ops::RangeInclusive<usize> = 16..=512;
/// Halvings when the edge of the area on a line is located.
const BISECTION_STEPS: usize = 50;

/// The shape of an eraser: a circle or an upright square, `size` units across.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EraserTip {
    pub size: f64,
    pub square: bool,
}

/// What [`erase`] leaves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Erased {
    /// The contours, each with the index of the input contour it comes from.
    pub contours: Vec<(usize, Contour)>,
    /// Whether anything was covered.
    pub changed: bool,
}

/// The area `tip` covers on the way through `way`, as closed contours without overlaps. The way is followed within
/// `tolerance` units with as few nodes as that allows: a way that is straight gives two straight sides.
pub fn eraser_area(way: &[Point], tip: EraserTip, tolerance: f64) -> Result<Vec<BezPath>, PathOpError> {
    if !ERASER_SIZES.contains(&tip.size) {
        return Err(PathOpError::Invalid(format!(
            "the eraser must be {} to {} units in size, got {}",
            ERASER_SIZES.start(),
            ERASER_SIZES.end(),
            tip.size
        )));
    }
    if way.len() > MAX_ERASER_WAY {
        return Err(PathOpError::Invalid(format!("the eraser's way has {} positions; at most {MAX_ERASER_WAY} are allowed", way.len())));
    }
    for p in way {
        check(p.x)?;
        check(p.y)?;
    }
    let tolerance = if tolerance.is_finite() { tolerance.clamp(0.05, tip.size.max(0.05)) } else { 1.0 };
    let way = match straight(way, tolerance) {
        Some((a, b)) => return Ok(vec![eraser_step(a, b, tip)]),
        None => way.to_vec(),
    };
    if tip.square {
        let corners = thinned(&way, tolerance);
        let boxes: Vec<BezPath> = corners.windows(2).filter_map(|w| if let [a, b] = w { Some(eraser_step(*a, *b, tip)) } else { None }).collect();
        return if boxes.len() < 2 { Ok(boxes) } else { union(&boxes) };
    }
    let style = StrokeStyle { join: Join::Round, cap_start: Cap::Round, cap_end: Cap::Round, ..StrokeStyle::new(tip.size) };
    stroke_outline(&fit_polyline(&way, tolerance, false), &style)
}

/// The area `tip` covers on a straight way from `a` to `b`, counter-clockwise. A circle has its nodes where its sides end
/// and at its tips; where it stands still, at its extremes.
pub fn eraser_step(a: Point, b: Point, tip: EraserTip) -> BezPath {
    let half = tip.size / 2.0;
    if tip.square { box_way(a, b, half) } else { round_way(a, b, half) }
}

/// The two ends of `way` when all of it lies within `tolerance` of the line between them; one point twice for a way that
/// stays where it is. `None` for a bent way and for one without positions.
fn straight(way: &[Point], tolerance: f64) -> Option<(Point, Point)> {
    let first = *way.first()?;
    let far = way.iter().copied().max_by(|a, b| a.distance_squared(first).total_cmp(&b.distance_squared(first)))?;
    if far.distance(first) <= tolerance {
        return Some((first, first));
    }
    let along = (far - first).normalize();
    let (mut from, mut to) = (0.0_f64, 0.0_f64);
    for p in way {
        let d = *p - first;
        if along.cross(d).abs() > tolerance {
            return None;
        }
        (from, to) = (from.min(along.dot(d)), to.max(along.dot(d)));
    }
    // The ends themselves are kept to the digit, so a level way stays level.
    let start = if from < -tolerance { first + from * along } else { first };
    Some((start, far))
}

/// The positions of `way` needed to follow it within `tolerance`, its ends among them.
fn thinned(way: &[Point], tolerance: f64) -> Vec<Point> {
    let mut keep = vec![false; way.len()];
    let mut open = vec![(0, way.len().saturating_sub(1))];
    while let Some((a, b)) = open.pop() {
        for at in [a, b] {
            if let Some(k) = keep.get_mut(at) {
                *k = true;
            }
        }
        let (Some(&pa), Some(&pb)) = (way.get(a), way.get(b)) else { continue };
        let off = |i: usize| way.get(i).map_or(0.0, |p| crate::contour::dist_to_segment(*p, pa, pb));
        let Some(far) = (a + 1..b).max_by(|i, j| off(*i).total_cmp(&off(*j))) else { continue };
        if off(far) > tolerance {
            open.push((a, far));
            open.push((far, b));
        }
    }
    way.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// The area an upright square of twice `half` covers from `a` to `b`, counter-clockwise.
fn box_way(a: Point, b: Point, half: f64) -> BezPath {
    let d = b - a;
    let corner = |p: Point, x: f64, y: f64| p + Vec2::new(x * half, y * half);
    let points: Vec<Point> = if d.x == 0.0 || d.y == 0.0 {
        let r = Rect::from_points(a, b).inflate(half, half);
        vec![Point::new(r.x0, r.y0), Point::new(r.x1, r.y0), Point::new(r.x1, r.y1), Point::new(r.x0, r.y1)]
    } else if d.x * d.y > 0.0 {
        let (low, high) = if d.x > 0.0 { (a, b) } else { (b, a) };
        vec![
            corner(low, -1.0, -1.0),
            corner(low, 1.0, -1.0),
            corner(high, 1.0, -1.0),
            corner(high, 1.0, 1.0),
            corner(high, -1.0, 1.0),
            corner(low, -1.0, 1.0),
        ]
    } else {
        let (left, right) = if d.x > 0.0 { (a, b) } else { (b, a) };
        vec![
            corner(left, -1.0, -1.0),
            corner(right, -1.0, -1.0),
            corner(right, 1.0, -1.0),
            corner(right, 1.0, 1.0),
            corner(left, 1.0, 1.0),
            corner(left, -1.0, 1.0),
        ]
    };
    let mut p = BezPath::new();
    for (i, q) in points.iter().enumerate() {
        if i == 0 { p.move_to(*q) } else { p.line_to(*q) }
    }
    p.close_path();
    p
}

/// The area a circle of radius `r` covers from `a` to `b`, counter-clockwise: two straight sides and four quarter circles.
fn round_way(a: Point, b: Point, r: f64) -> BezPath {
    let moves = a != b;
    let along = if moves { (b - a).normalize() } else { Vec2::new(0.0, 1.0) };
    let mut from = Vec2::new(along.y, -along.x) * r;
    let mut p = BezPath::new();
    p.move_to(a + from);
    for at in [b, a] {
        if moves {
            p.line_to(at + from);
        }
        for _ in 0..2 {
            let to = Vec2::new(-from.y, from.x);
            p.curve_to(at + from + to * QUARTER, at + to + from * QUARTER, at + to);
            from = to;
        }
    }
    p.close_path();
    p
}

/// Takes `area` (closed contours without overlaps, as [`eraser_area`] gives them) out of `contours`. New points are
/// rounded to `grid`. A result contour comes at the place of the contour it is left of.
pub fn erase(contours: &[Contour], area: &[BezPath], grid: f64) -> Result<Erased, PathOpError> {
    let total: usize = contours.iter().map(|c| c.nodes.len()).sum();
    if total > MAX_NODES {
        return Err(PathOpError::TooManyNodes(total));
    }
    let Some(reach) = area.iter().map(Shape::bounding_box).reduce(|a, b| a.union(b)) else {
        return Ok(Erased { contours: contours.iter().cloned().enumerate().collect(), changed: false });
    };
    let mut left: Vec<Vec<Contour>> = contours.iter().map(|c| vec![c.clone()]).collect();
    let mut changed = false;
    for group in groups(contours, reach)? {
        let Some((lead, new)) = bitten(contours, &group, area, grid)? else { continue };
        changed = true;
        let of_tag: HashMap<usize, usize> = group
            .iter()
            .flat_map(|&i| contours.get(i).into_iter().flat_map(move |c| c.nodes.iter().filter_map(move |n| Some((n.tag?, i)))))
            .collect();
        for i in &group {
            if let Some(slot) = left.get_mut(*i) {
                slot.clear();
            }
        }
        for contour in new {
            let source = contour.nodes.iter().find_map(|n| of_tag.get(&n.tag?)).copied().unwrap_or(lead);
            if let Some(slot) = left.get_mut(source) {
                slot.push(contour);
            }
        }
    }
    for (contour, slot) in contours.iter().zip(&mut left).filter(|(c, _)| !c.closed && c.nodes.len() > 1) {
        if let Some(parts) = shortened(&Ring::from_contour(contour)?, area, reach, grid) {
            changed = true;
            *slot = parts;
        }
    }
    let contours = left.into_iter().enumerate().flat_map(|(i, list)| list.into_iter().map(move |c| (i, c))).collect();
    Ok(Erased { contours, changed })
}

/// Whether the boxes have more than an edge in common.
fn meet(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

fn holds(a: &Rect, b: &Rect) -> bool {
    a.x0 <= b.x0 && a.y0 <= b.y0 && b.x1 <= a.x1 && b.y1 <= a.y1
}

/// The closed contours whose boxes `reach` meets. A contour is in one group with those of the other direction that lie in
/// it or around it: its holes, and the islands in them.
fn groups(contours: &[Contour], reach: Rect) -> Result<Vec<Vec<usize>>, PathOpError> {
    let mut found: Vec<(usize, Rect, bool)> = Vec::new();
    for (i, c) in contours.iter().enumerate().filter(|(_, c)| c.closed && c.nodes.len() > 1) {
        let path = c.to_bez()?;
        let bounds = path.bounding_box();
        if meet(&bounds, &reach) {
            found.push((i, bounds, path.area() < 0.0));
        }
    }
    let mut out: Vec<Vec<(usize, Rect, bool)>> = Vec::new();
    for one in found {
        let joins = |other: &(usize, Rect, bool)| other.2 != one.2 && (holds(&other.1, &one.1) || holds(&one.1, &other.1));
        let (mine, others): (Vec<_>, Vec<_>) = out.into_iter().partition(|g| g.iter().any(joins));
        out = others;
        out.push(mine.into_iter().flatten().chain([one]).collect());
    }
    Ok(out
        .into_iter()
        .map(|g| {
            let mut ids: Vec<usize> = g.into_iter().map(|(i, ..)| i).collect();
            ids.sort_unstable();
            ids
        })
        .collect())
}

/// The contour among `list` that encloses most, by its place in the list, and whether it runs clockwise.
fn largest<'a>(list: impl Iterator<Item = &'a Contour>) -> Result<Option<(usize, bool)>, PathOpError> {
    let mut best: Option<(usize, f64)> = None;
    for (i, c) in list.enumerate() {
        let area = c.to_bez()?.area();
        if best.is_none_or(|(_, a)| area.abs() > a.abs()) {
            best = Some((i, area));
        }
    }
    Ok(best.map(|(i, a)| (i, a < 0.0)))
}

/// What is left of the contours `group` without `area`, with the largest of them; `None` when the area covers nothing.
fn bitten(contours: &[Contour], group: &[usize], area: &[BezPath], grid: f64) -> Result<Option<(usize, Vec<Contour>)>, PathOpError> {
    let own: Vec<Contour> = group.iter().filter_map(|&i| contours.get(i)).cloned().collect();
    let paths = own.iter().map(Contour::to_bez).collect::<Result<Vec<_>, _>>()?;
    let covered: f64 = binary(&paths, area, BoolOp::Intersection)?.iter().map(Shape::area).sum();
    if covered.abs() < MIN_COVERED {
        return Ok(None);
    }
    let Some((lead, clockwise)) = largest(own.iter())? else { return Ok(None) };
    let tip: Vec<Contour> = area.iter().flat_map(contours_from_bez).collect();
    let mut out = boolean(&own, &tip, BoolOp::Difference, grid)?;
    if largest(out.iter())?.is_some_and(|(_, now)| now != clockwise) {
        out = out.iter().map(Contour::reversed).collect::<Result<Vec<_>, _>>()?;
    }
    Ok(Some((group.get(lead).copied().unwrap_or_default(), out)))
}

/// The parts of an open contour outside `area`; `None` when none of it is inside.
fn shortened(ring: &Ring, area: &[BezPath], reach: Rect, grid: f64) -> Option<Vec<Contour>> {
    let inside = |p: Point| reach.contains(p) && area.iter().map(|a| a.winding(p)).sum::<i32>() != 0;
    let step = (reach.width().min(reach.height()) / 16.0).max(0.25);
    let first = ring.nodes.first()?;
    let mut within = inside(first.node.point);
    let mut cut = within;
    let start = |node: &RNode| {
        let mut node = node.clone();
        (node.node.kind, node.node.smooth) = (NodeKind::Line, false);
        node.ctrl.clear();
        node
    };
    let mut runs: Vec<Vec<RNode>> = Vec::new();
    let mut run: Vec<RNode> = if within { Vec::new() } else { vec![first.clone()] };
    for j in 1..ring.nodes.len() {
        let (Some(seg), Some(end)) = (ring.seg(j), ring.nodes.get(j)) else { continue };
        let mut edges: Vec<(usize, f64)> = Vec::new();
        let mut now = within;
        for (i, piece) in seg.pieces().iter().enumerate() {
            edges.extend(crossings(piece, &inside, &mut now, step).into_iter().map(|t| (i, t)));
        }
        if edges.is_empty() {
            if !within {
                run.push(end.clone());
            }
            continue;
        }
        cut = true;
        let split = split_segment(ring, j, &edges)?;
        // A crossing without a node of its own is at the start of the segment.
        for _ in split.at.iter().filter(|at| at.is_none()) {
            if within {
                run = ring.nodes.get(j - 1).map(&start).into_iter().collect();
            } else {
                runs.push(std::mem::take(&mut run));
            }
            within = !within;
        }
        for (k, node) in split.nodes.iter().enumerate() {
            let mut node = node.clone();
            for n in &mut node.ctrl {
                n.point = round_to_grid(n.point, grid);
            }
            let here = split.at.iter().filter(|at| **at == Some(k)).count();
            if here > 0 {
                node.node.point = round_to_grid(node.node.point, grid);
            }
            if !within {
                run.push(node.clone());
            }
            for _ in 0..here {
                if within {
                    run = vec![start(&node)];
                } else {
                    if let Some(last) = run.last_mut() {
                        last.node.smooth = false;
                    }
                    runs.push(std::mem::take(&mut run));
                }
                within = !within;
            }
        }
    }
    runs.push(run);
    cut.then(|| {
        let long = |run: &Vec<RNode>| run.first().is_some_and(|a| run.iter().any(|b| b.node.point != a.node.point));
        runs.into_iter().filter(long).map(|nodes| Ring { closed: false, nodes }.to_contour()).collect()
    })
}

/// Where `piece` goes into the area or out of it, in order. `within` says whether its start is inside, and afterwards
/// whether its end is. The piece is looked at about every `step` units.
fn crossings(piece: &Piece, inside: &impl Fn(Point) -> bool, within: &mut bool, step: f64) -> Vec<f64> {
    let rough: f64 = (0..16).map(|i| f64::from(i) / 16.0).map(|t| piece.eval(t).distance(piece.eval(t + 1.0 / 16.0))).sum();
    let looks = ((rough / step).ceil() as usize).clamp(*LOOKS.start(), *LOOKS.end());
    let mut out = Vec::new();
    let mut before = 0.0;
    for i in 1..=looks {
        let t = i as f64 / looks as f64;
        if inside(piece.eval(t)) != *within {
            let (mut a, mut b) = (before, t);
            for _ in 0..BISECTION_STEPS {
                let mid = 0.5 * (a + b);
                if inside(piece.eval(mid)) == *within { a = mid } else { b = mid }
            }
            out.push(0.5 * (a + b));
            *within = !*within;
        }
        before = t;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contour::Node;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
        let nodes = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| Node::new(Point::new(x, y), NodeKind::Line));
        Contour::new(true, nodes.to_vec())
    }

    /// The contours with every node tagged, as the command hands them over.
    fn tagged(list: Vec<Contour>) -> Vec<Contour> {
        let mut tag = 0..;
        list.into_iter()
            .map(|mut c| {
                c.nodes.iter_mut().for_each(|n| n.tag = tag.next());
                c
            })
            .collect()
    }

    fn at(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn round(way: &[Point], size: f64) -> Vec<BezPath> {
        eraser_area(way, EraserTip { size, square: false }, 1.0).unwrap()
    }

    fn area(list: &Erased) -> f64 {
        list.contours.iter().map(|(_, c)| c.to_bez().unwrap().area()).sum()
    }

    fn close(a: f64, b: f64, by: f64) {
        assert!((a - b).abs() <= by, "{a} is not {b}");
    }

    #[test]
    fn a_round_bite_leaves_the_rest_of_a_stem_as_it_was() {
        let stem = tagged(vec![rect(0.0, 0.0, 90.0, 700.0)]);
        let out = erase(&stem, &round(&[at(0.0, 300.0)], 100.0), 1.0).unwrap();
        assert!(out.changed && out.contours.len() == 1);
        close(area(&out), 90.0 * 700.0 - std::f64::consts::PI * 2500.0 / 2.0, 60.0);
        let nodes = &out.contours[0].1.nodes;
        for corner in &stem[0].nodes {
            assert!(nodes.iter().any(|n| n.tag == corner.tag && n.point == corner.point), "{corner:?} is gone");
        }
        assert_eq!(nodes.iter().filter(|n| n.on_curve()).count(), 7, "two ends of the bite and its extreme are new: {nodes:?}");
    }

    #[test]
    fn a_straight_drag_has_straight_sides_and_cuts_a_stem_in_two() {
        let shaky: Vec<Point> = (0..=20).map(|i| at(-60.0 + 10.0 * f64::from(i), 300.0 + 0.4 * f64::from(i % 3))).collect();
        let sides = |area: &[BezPath]| area.iter().flat_map(|p| p.segments()).filter(|s| matches!(s, glyphcraft_geom::PathSeg::Line(_))).count();
        assert_eq!(sides(&round(&shaky, 40.0)), 2);
        let square = eraser_area(&shaky, EraserTip { size: 40.0, square: true }, 1.0).unwrap();
        assert!(square.len() == 1 && sides(&square) <= 6, "{square:?}");
        for tip in [round(&shaky, 40.0), square] {
            let out = erase(&tagged(vec![rect(0.0, 0.0, 90.0, 700.0)]), &tip, 1.0).unwrap();
            assert_eq!(out.contours.len(), 2);
            assert!(out.contours.iter().all(|(from, c)| *from == 0 && c.closed && c.nodes.len() == 4), "{out:?}");
        }
    }

    #[test]
    fn holes_open_overlaps_stay_apart_and_the_direction_is_kept() {
        let ring = |outer: Contour, inner: Contour| tagged(vec![outer, inner.reversed().unwrap()]);
        let o = ring(rect(0.0, 0.0, 300.0, 300.0), rect(100.0, 100.0, 200.0, 200.0));
        let opened = erase(&o, &round(&[at(50.0, 150.0), at(120.0, 150.0)], 40.0), 1.0).unwrap();
        assert_eq!(opened.contours.len(), 2, "the bite lies inside: {opened:?}");
        let opened = erase(&o, &round(&[at(-30.0, 150.0), at(150.0, 150.0)], 40.0), 1.0).unwrap();
        assert_eq!(opened.contours.len(), 1, "ring and hole are one edge now");
        close(area(&opened), 80_000.0 - 4_000.0, 2.0);
        // Inside the hole there is nothing to take away.
        assert!(!erase(&o, &round(&[at(150.0, 150.0)], 40.0), 1.0).unwrap().changed);
        // Clockwise outside, as TrueType draws: the hole the eraser does not reach stays a hole.
        let cw: Vec<Contour> = tagged(o.iter().map(|c| c.reversed().unwrap()).collect());
        let bitten = erase(&cw, &round(&[at(0.0, 20.0)], 40.0), 1.0).unwrap();
        assert!(bitten.changed && bitten.contours[1].1 == cw[1]);
        assert!(bitten.contours[0].1.to_bez().unwrap().area() < 0.0);
        // Two bars that overlap: the one the eraser does not touch is not joined to the other.
        let cross = tagged(vec![rect(0.0, 100.0, 300.0, 150.0), rect(100.0, 0.0, 150.0, 300.0)]);
        let out = erase(&cross, &round(&[at(125.0, 125.0)], 20.0), 1.0).unwrap();
        assert_eq!(out.contours.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0, 0, 1, 1], "each bar has a hole of its own: {out:?}");
    }

    #[test]
    fn a_covered_shape_goes_and_a_touched_edge_stays() {
        let small = tagged(vec![rect(0.0, 0.0, 20.0, 20.0)]);
        let gone = erase(&small, &round(&[at(10.0, 10.0)], 100.0), 1.0).unwrap();
        assert!(gone.changed && gone.contours.is_empty());
        for beside in [at(40.0, 10.0), at(500.0, 0.0)] {
            let out = erase(&small, &round(&[beside], 40.0), 1.0).unwrap();
            assert!(!out.changed && out.contours[0].1 == small[0], "{beside:?}");
        }
    }

    #[test]
    fn a_line_is_cut_where_the_eraser_passes() {
        let node = |x: f64, y: f64, kind: NodeKind| Node::new(Point::new(x, y), kind);
        let line = tagged(vec![Contour::new(
            false,
            vec![
                node(0.0, 0.0, NodeKind::Line),
                node(200.0, 0.0, NodeKind::Line),
                node(260.0, 0.0, NodeKind::OffCurve),
                node(300.0, 40.0, NodeKind::OffCurve),
                node(300.0, 100.0, NodeKind::Curve),
            ],
        )]);
        let ends = |out: &Erased| -> Vec<(Point, Point)> {
            out.contours.iter().map(|(_, c)| (c.nodes.first().unwrap().point, c.nodes.last().unwrap().point)).collect()
        };
        let middle = erase(&line, &round(&[at(100.0, 0.0)], 40.0), 1.0).unwrap();
        assert_eq!(ends(&middle), [(at(0.0, 0.0), at(80.0, 0.0)), (at(120.0, 0.0), at(300.0, 100.0))]);
        assert!(middle.contours.iter().all(|(from, c)| *from == 0 && !c.closed));
        assert_eq!(middle.contours[1].1.nodes[1..], line[0].nodes[1..], "the rest is as it was");
        let start = erase(&line, &round(&[at(0.0, 0.0)], 40.0), 1.0).unwrap();
        assert_eq!(ends(&start), [(at(20.0, 0.0), at(300.0, 100.0))]);
        let curve = erase(&line, &round(&[at(300.0, 100.0)], 60.0), 1.0).unwrap();
        assert_eq!(ends(&curve)[0].0, at(0.0, 0.0));
        close(ends(&curve)[0].1.distance(at(300.0, 100.0)), 30.0, 1.0);
        let all = erase(&line, &round(&[at(0.0, 0.0), at(300.0, 60.0)], 300.0), 1.0).unwrap();
        assert!(all.changed && all.contours.is_empty());
        assert!(!erase(&line, &round(&[at(100.0, 60.0)], 40.0), 1.0).unwrap().changed);
    }

    #[test]
    fn a_way_that_is_no_way_is_refused_or_covers_nothing() {
        let tip = EraserTip { size: 40.0, square: false };
        assert!(eraser_area(&[], tip, 1.0).unwrap().is_empty());
        assert!(eraser_area(&[at(f64::NAN, 0.0)], tip, 1.0).is_err());
        assert!(eraser_area(&[at(0.0, 0.0)], EraserTip { size: 0.0, square: true }, 1.0).is_err());
        assert_eq!(eraser_area(&[at(5.0, 5.0); 30], tip, f64::NAN).unwrap().len(), 1);
    }
}
