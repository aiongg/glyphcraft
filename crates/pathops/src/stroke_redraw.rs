//! The outline of a stroke drawn with few nodes (`path.expandOutline`, docs/spec/03a › Creating strokes).
//!
//! The united pieces of a stroke have a node wherever a piece was split, and steps shorter than a unit where two pieces
//! meet. Here each edge is drawn again between the nodes that mean something: those across from the nodes of the stroked
//! path, the tips of round caps, and corners. Straight segments stay as they are.

use std::collections::HashMap;

use glyphcraft_geom::{Affine, BezPath, ParamCurve, PathEl, Point, Shape, Vec2};
use kurbo::{Line, PathSeg};

use crate::contour::{NodeKind, Ring, contours_from_bez};
use crate::nib::{FlatNib, Tip};
use crate::simplify::{MARKED_SMOOTH_DEGREES, redraw};
use crate::stroke::{Cap, Pen, StrokeStyle};
use crate::stroker::{Bez, intersect, unit};
use glyphcraft_geom::width_law::Span;

use crate::thickness::{Widths, turned};
use crate::{PathOpError, check};

/// How far an edge may move, in units, for a stroke of [`FULL_WIDTH`] or more.
const TOLERANCE: f64 = 0.5;
/// Segments that stay within this distance of their start are steps between two pieces.
const STEP: f64 = 1.5;
/// How far from its computed place the node across from a node of the path is looked for.
const REACH: f64 = 2.0;
/// Contours thinner than this on average (twice the area by the length) are left over from uniting the pieces.
const SLIVER: f64 = 0.5;
/// A curve whose handles lie this near to its chord is a straight segment.
const FLAT: f64 = 0.05;
/// The distances above shrink with the stroke below this width.
const FULL_WIDTH: f64 = 8.0;
/// A step is taken out only where the outline goes on in about its direction; the end of a hairline is no step.
const STEP_TURN_DEGREES: f64 = 60.0;

/// The factor on this module's distances for a stroke `width` across.
fn scale(width: f64) -> f64 {
    (width / FULL_WIDTH).clamp(0.0, 1.0)
}

/// `outline`, the united outline of a stroke at most `width` across, without the slivers that uniting its pieces leaves.
/// The largest contour always stays.
pub(crate) fn without_slivers(outline: Vec<BezPath>, width: f64) -> Vec<BezPath> {
    let scale = scale(width);
    let largest = outline.iter().map(|p| p.area().abs()).fold(0.0, f64::max);
    let thin = |p: &BezPath| {
        let area = p.area().abs();
        area < largest && 2.0 * area < SLIVER * scale * p.perimeter(0.01 * scale.max(1e-3))
    };
    outline.into_iter().filter(|p| !thin(p)).collect()
}

/// `outline`, the outline that [`crate::stroke_outline`] or [`crate::thickness::stroke_outline_widths`] gives for `path`,
/// `style` and `widths` (empty: none of its own), with as few nodes as stay within half a unit of it, less for strokes
/// under 8 units. A closed contour starts across from the first node of the path that it has a node for.
pub fn redraw_stroke(
    outline: &[BezPath],
    path: &BezPath,
    style: &StrokeStyle,
    widths: &[Option<Widths>],
    spans: &[Option<Span>],
) -> Result<Vec<BezPath>, PathOpError> {
    style.check()?;
    if let Some((into, back, plain)) = style.without_pen() {
        let outline: Vec<BezPath> = outline.iter().map(|p| into * p).collect();
        return Ok(redraw_stroke(&outline, &(into * path), &plain, widths, spans)?.into_iter().map(|p| back * p).collect());
    }
    let own = widths.iter().any(Option::is_some);
    let level = style.angle == 0.0 && style.tip == Tip::Oval;
    let widest = if own {
        let widest = widths.iter().map(|w| w.map_or(style.width, |[l, r]| l + r)).fold(0.0, f64::max);
        if level { widest } else { widest * style.width.min(style.height) / style.width }
    } else {
        style.width.min(style.height)
    };
    let scale = scale(widest);
    let across = nodes_across(path, style, own.then_some(widths), spans)?;
    let mut out = Vec::with_capacity(outline.len());
    for contour in outline.iter().flat_map(contours_from_bez) {
        let mut ring = Ring::from_contour(&contour)?;
        if ring.closed {
            take_out_steps(&mut ring, STEP * scale);
            let mut keep = matching(&ring, &across, REACH * scale);
            for j in 0..ring.len() {
                let smooth = ring.looks_smooth(j, MARKED_SMOOTH_DEGREES).unwrap_or(false);
                if let Some(r) = ring.nodes.get_mut(j) {
                    r.node.smooth = smooth;
                }
            }
            start_at_a_kept_node(&mut ring, &mut keep);
            let keep: Vec<bool> = keep.iter().map(Option::is_some).collect();
            if let Some(fewer) = redraw(&ring, TOLERANCE * scale, 0.0, &keep) {
                ring = fewer;
            }
            straighten(&mut ring, FLAT * scale);
            align_handles(&mut ring, 2.0 * TOLERANCE * scale);
        }
        out.push(ring.to_bez());
    }
    Ok(out)
}

/// Where the edges of the stroke have nodes of their own accord: on both sides of each node of `path`, for the segment that
/// arrives and the one that leaves, and at the tips of round caps. In the order of the path.
fn nodes_across(path: &BezPath, style: &StrokeStyle, widths: Option<&[Option<Widths>]>, spans: &[Option<Span>]) -> Result<Vec<Point>, PathOpError> {
    // The angle at a node, from the segment that arrives there, or the one that leaves the first node of an open path.
    let angle = |knot: usize| {
        let arriving = spans.get(knot).copied().flatten().map(|s| s.at(1.0).angle);
        arriving.or_else(|| spans.get(knot + 1).copied().flatten().map(|s| s.at(0.0).angle)).unwrap_or(0.0)
    };
    let pen = Pen::new(style);
    let flat = (style.tip == Tip::Flat).then(|| FlatNib::new(style));
    let frame = style.frame_of_widths();
    let share = frame.diameter / style.width;
    // The two edge points at `p`, where the path runs along `t`; both in the space of the pen.
    let edges = |p: Point, t: Vec2, knot: usize| {
        let right = turned(Vec2::new(t.y, -t.x), angle(knot));
        let (d1, d2) = match widths {
            Some(own) => {
                let half = style.width / 2.0;
                let [l, r] = own.get(knot).copied().flatten().unwrap_or([half * (1.0 - style.position), half * (1.0 + style.position)]);
                (-l * share, r * share)
            }
            None => (pen.d1, pen.d2),
        };
        [p + d1 * right, p + d2 * right]
    };
    let (into, back) = match (&flat, widths) {
        (Some(_), _) => (Affine::IDENTITY, Affine::IDENTITY),
        (None, Some(_)) => (frame.into, frame.back),
        (None, None) => (pen.into, pen.back),
    };
    // How large a flat nib is at a node.
    let size = |knot: usize| widths.and_then(|own| own.get(knot).copied().flatten()).map_or(1.0, |[l, r]| (l + r) / style.width);
    let tip = |[a, b]: [Point; 2], out: Vec2, cap: Cap| match cap {
        Cap::Round => Some(a.midpoint(b) + out * (a.distance(b) / 2.0)),
        Cap::RoundInset => Some(a.midpoint(b)),
        Cap::Butt | Cap::Square | Cap::AxisAligned => None,
    };

    let mut out = Vec::new();
    // Of the subpath being read: its start with the number of that node, and where its last segment ended.
    let (mut start, mut last) = ((Point::ZERO, 0usize), (Point::ZERO, 0usize));
    let mut end: Option<([Point; 2], Vec2)> = None;
    let mut knot = 0usize;
    for el in path.elements() {
        let (seg, to) = match *el {
            PathEl::MoveTo(p) => {
                out.extend(end.take().and_then(|(e, t)| tip(e, t, style.cap_end)));
                start = (p, knot);
                last = start;
                knot += 1;
                continue;
            }
            PathEl::LineTo(p) => (PathSeg::Line(Line::new(last.0, p)), (p, knot)),
            PathEl::QuadTo(a, p) => (PathSeg::Quad(kurbo::QuadBez::new(last.0, a, p)), (p, knot)),
            PathEl::CurveTo(a, b, p) => (PathSeg::Cubic(kurbo::CubicBez::new(last.0, a, b, p)), (p, knot)),
            PathEl::ClosePath => (PathSeg::Line(Line::new(last.0, start.0)), start),
        };
        let closing = matches!(el, PathEl::ClosePath);
        if !closing {
            knot += 1;
        }
        let seg = Bez::of_seg(into * seg);
        if let Some(nib) = &flat {
            let (from, arrives) = (size(last.1), size(to.1));
            for t in nib.splits(&seg) {
                out.extend(nib.at(seg.path_seg().eval(t), from + (arrives - from) * t));
            }
            last = to;
            continue;
        }
        if let (Some(t0), Some(t1)) = (seg.start_dir(), seg.end_dir()) {
            let from = edges(seg.start(), t0, last.1);
            if end.is_none() {
                out.extend(tip(from, -t0, style.cap_start));
            }
            let arrives = edges(seg.end(), t1, to.1);
            out.extend(from);
            out.extend(arrives);
            end = Some((arrives, t1));
        }
        last = to;
        if closing {
            end = None;
        }
    }
    out.extend(end.and_then(|(e, t)| tip(e, t, style.cap_end)));
    for p in &mut out {
        *p = back * *p;
        check(p.x)?;
        check(p.y)?;
    }
    Ok(out)
}

/// Takes out the segments of a closed `ring` that stay within `reach` of their start: the segments on both sides then meet
/// there. A straight segment keeps its direction, and no node moves farther than `reach` from where it was.
fn take_out_steps(ring: &mut Ring, reach: f64) {
    let mut was: Vec<Point> = ring.nodes.iter().map(|r| r.node.point).collect();
    let mut j = 0;
    // Each turn takes a node out or moves on.
    while j < ring.len() && ring.len() > 3 {
        let Some((prev, next, to)) = step_at(ring, j, reach, &was) else {
            j += 1;
            continue;
        };
        if let Some(r) = ring.nodes.get_mut(prev) {
            let by = to - r.node.point;
            r.node.point = to;
            if let Some(c) = r.ctrl.last_mut() {
                c.point += by;
            }
        }
        let from = ring.nodes.get(j).map_or(to, |r| r.node.point);
        if let Some(c) = ring.nodes.get_mut(next).and_then(|r| r.ctrl.first_mut()) {
            c.point += to - from;
        }
        ring.nodes.remove(j);
        was.remove(j);
    }
}

/// When segment `j` is a step: the nodes before and after it, and the place where its neighbors meet without it.
fn step_at(ring: &Ring, j: usize, reach: f64, was: &[Point]) -> Option<(usize, usize, Point)> {
    let (prev, next) = (ring.prev(j)?, ring.next(j)?);
    let (before, step, after) = (ring.seg(prev)?, ring.seg(j)?, ring.seg(next)?);
    let (a, b) = (step.from, step.to);
    if b.distance(a) > reach || step.ctrl.iter().any(|c| c.point.distance(a) > reach) {
        return None;
    }
    let (arrives, leaves) = (ring.tangent_in(prev)?, ring.tangent_out(j)?);
    if arrives.cross(leaves).atan2(arrives.dot(leaves)).abs().to_degrees() > STEP_TURN_DEGREES {
        return None;
    }
    let to = match (before.is_curve(), after.is_curve()) {
        (true, true) => a.midpoint(b),
        (true, false) => b,
        (false, true) => a,
        (false, false) => intersect(a, unit(arrives)?, b, unit(leaves)?)?.0,
    };
    let near = |p: Point| p.distance(to) <= reach;
    (near(a) && near(b) && was.get(prev).copied().is_some_and(near)).then_some((prev, next, to))
}

/// For each node of `ring` the first of `points` that has it as its nearest node, not farther than `reach`.
fn matching(ring: &Ring, points: &[Point], reach: f64) -> Vec<Option<usize>> {
    let mut out = vec![None; ring.len()];
    if reach <= 0.0 {
        return out;
    }
    let cell = |p: Point| ((p.x / reach).floor() as i64, (p.y / reach).floor() as i64);
    let mut cells: HashMap<(i64, i64), Vec<(usize, Point)>> = HashMap::new();
    for (j, r) in ring.nodes.iter().enumerate() {
        cells.entry(cell(r.node.point)).or_default().push((j, r.node.point));
    }
    for (i, p) in points.iter().enumerate() {
        let (x, y) = cell(*p);
        let around = (-1_i64..=1).flat_map(|dx| (-1_i64..=1).map(move |dy| (x.saturating_add(dx), y.saturating_add(dy))));
        let nearest = around.filter_map(|c| cells.get(&c)).flatten().map(|(j, q)| (*j, q.distance(*p))).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((j, _)) = nearest.filter(|(_, d)| *d <= reach)
            && let Some(slot) = out.get_mut(j)
        {
            slot.get_or_insert(i);
        }
    }
    out
}

/// Moves the start of a closed `ring` to the node that belongs to the earliest node of the path, or to its first corner. The
/// start is a node that stays, and masters drawn alike start alike.
fn start_at_a_kept_node(ring: &mut Ring, keep: &mut [Option<usize>]) {
    let first = keep.iter().enumerate().filter_map(|(j, k)| k.map(|k| (k, j))).min().map(|(_, j)| j);
    let corner = || ring.nodes.iter().position(|r| !r.node.smooth);
    if let Some(j) = first.or_else(corner)
        && j < ring.nodes.len()
        && j < keep.len()
    {
        ring.nodes.rotate_left(j);
        keep.rotate_left(j);
    }
}

/// Makes the curves of `ring` straight whose handles lie between their ends and within `flat` of the line between them.
fn straighten(ring: &mut Ring, flat: f64) {
    for j in 0..ring.len() {
        let straight = ring.seg(j).is_some_and(|s| {
            let length = s.from.distance(s.to);
            s.is_curve()
                && unit(s.to - s.from).is_some_and(|along| {
                    s.ctrl.iter().all(|c| {
                        let d = c.point - s.from;
                        d.cross(along).abs() <= flat && (-flat..=length + flat).contains(&d.dot(along))
                    })
                })
        });
        if straight && let Some(r) = ring.nodes.get_mut(j) {
            r.ctrl.clear();
            r.node.kind = NodeKind::Line;
        }
    }
}

/// Brings the handles at the smooth nodes of `ring` into one line, where that moves none of them farther than `most`.
fn align_handles(ring: &mut Ring, most: f64) {
    for j in 0..ring.len() {
        let Some(next) = ring.next(j) else { continue };
        if ring.len() < 2 || !ring.looks_smooth(j, MARKED_SMOOTH_DEGREES).unwrap_or(false) {
            continue;
        }
        let Some(node) = ring.nodes.get(j) else { continue };
        let p = node.node.point;
        let before = node.ctrl.last().map(|c| c.point);
        let after = ring.nodes.get(next).and_then(|r| r.ctrl.first()).map(|c| c.point);
        let along = match (before, after) {
            // The longer handle turns less.
            (Some(a), Some(b)) => unit(b - a),
            (Some(_), None) => ring.tangent_out(j).and_then(unit),
            (None, Some(_)) => ring.tangent_in(j).and_then(unit),
            (None, None) => None,
        };
        let Some(along) = along else { continue };
        let turned_in = before.map(|a| (a, p - along * p.distance(a)));
        let turned_out = after.map(|b| (b, p + along * p.distance(b)));
        if turned_in.iter().chain(&turned_out).any(|(from, to)| from.distance(*to) > most) {
            continue;
        }
        if let (Some((_, to)), Some(c)) = (turned_in, ring.nodes.get_mut(j).and_then(|r| r.ctrl.last_mut())) {
            c.point = to;
        }
        if let (Some((_, to)), Some(c)) = (turned_out, ring.nodes.get_mut(next).and_then(|r| r.ctrl.first_mut())) {
            c.point = to;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use kurbo::{ParamCurve, ParamCurveNearest};

    use super::*;
    use crate::stroke::stroke_outline;
    use crate::thickness::stroke_outline_widths;

    fn on_curve(p: &BezPath) -> Vec<Point> {
        contours_from_bez(p).iter().flat_map(|c| &c.nodes).filter(|n| n.on_curve()).map(|n| n.point).collect()
    }

    /// How far the middles and ends of the segments of `a` are from `b`, at most.
    fn off(a: &BezPath, b: &BezPath) -> f64 {
        let near = |p: Point| b.segments().map(|s| s.nearest(p, 1e-3).distance_sq).fold(f64::INFINITY, f64::min).sqrt();
        a.segments().flat_map(|s| [near(s.eval(0.5)), near(s.eval(1.0))]).fold(0.0, f64::max)
    }

    #[test]
    fn a_line_with_changing_widths_gets_few_nodes_and_one_contour() {
        // A drawn line on whole units, so its handles are not quite in line at its nodes; it tapers at the start.
        let line = "M150,280 C160,320 170,340 185,370 C205,400 240,440 262,472 C280,490 300,480 330,490 C360,500 390,515 415,526 \
                    C450,540 490,580 530,603";
        let path = BezPath::from_svg(line).unwrap();
        let widths = [Some([4.0, 4.0]), Some([20.0, 20.0]), None, Some([24.0, 18.0]), None, None];
        let style = StrokeStyle { cap_end: Cap::Round, ..StrokeStyle::new(40.0) };
        let raw = stroke_outline_widths(&path, &style, &widths).unwrap();
        let out = redraw_stroke(&raw, &path, &style, &widths, &[]).unwrap();
        assert_eq!((raw.len(), out.len()), (1, 1));
        let (was, is) = (on_curve(&raw[0]).len(), on_curve(&out[0]).len());
        // Six nodes on both sides and the tip of the cap; an edge between two of them may need a second curve.
        assert!(is <= 20 && is < was, "{is} of {was}");
        assert!(off(&raw[0], &out[0]) < 1.5, "{}", off(&raw[0], &out[0]));
    }

    #[test]
    fn the_nodes_across_from_those_of_the_path_stay() {
        let k = 200.0 * 0.552_284_75;
        let circle = format!("M200,0 C200,{k} {k},200 0,200 C-{k},200 -200,{k} -200,0 C-200,-{k} -{k},-200 0,-200 C{k},-200 200,-{k} 200,0 Z");
        let path = BezPath::from_svg(&circle).unwrap();
        let style = StrokeStyle::new(40.0);
        let out = redraw_stroke(&stroke_outline(&path, &style).unwrap(), &path, &style, &[], &[]).unwrap();
        assert_eq!(out.len(), 2);
        for (ring, r) in out.iter().map(|p| (p, p.bounding_box().x1)) {
            let points = on_curve(ring);
            for q in [(r, 0.0), (0.0, r), (-r, 0.0), (0.0, -r)] {
                assert!(points.iter().any(|p| p.distance(q.into()) < 0.5), "{q:?} is not among {points:?}");
            }
        }
    }

    #[test]
    fn corners_and_straight_edges_stay_as_they_are() {
        for (line, width) in [("M0,0 L100,0 L100,80", 20.0), ("M0,0 L100,0 L100,80", 1.0), ("M0,0 L300,40 L60,90", 30.0)] {
            let path = BezPath::from_svg(line).unwrap();
            let style = StrokeStyle::new(width);
            let raw = stroke_outline(&path, &style).unwrap();
            let out = redraw_stroke(&raw, &path, &style, &[], &[]).unwrap();
            let sorted = |p: &BezPath| {
                let mut points = on_curve(p);
                points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
                points
            };
            assert_eq!(out.iter().map(sorted).collect::<Vec<_>>(), raw.iter().map(sorted).collect::<Vec<_>>(), "{line} {width}");
        }
    }

    #[test]
    fn a_step_between_two_curves_goes_and_the_end_of_a_hairline_stays() {
        let ring = |svg: &str| Ring::from_contour(&contours_from_bez(&BezPath::from_svg(svg).unwrap())[0]).unwrap();
        let mut stepped = ring("M0,0 C30,0 60,5 90,10 L90,11 C120,16 150,20 180,20 L180,60 L0,60 Z");
        take_out_steps(&mut stepped, 1.5);
        assert_eq!((stepped.len(), stepped.nodes[1].node.point), (5, Point::new(90.0, 10.5)));
        let mut hairline = ring("M0,0 C30,0 60,0 90,10 L90,11 C60,1 30,1 0,1 Z");
        take_out_steps(&mut hairline, 1.5);
        assert_eq!(hairline.len(), 4);
    }

    #[test]
    fn slivers_go_but_never_the_whole_stroke() {
        let block = BezPath::from_svg("M0,0 L200,0 L200,40 L0,40 Z").unwrap();
        let sliver = BezPath::from_svg("M30,20 C33,20 35,20 37,21 C36,21 35,20 30,20 Z").unwrap();
        let counter = BezPath::from_svg("M50,20 L50,23 L53,23 L53,20 Z").unwrap();
        assert_eq!(without_slivers(vec![block.clone(), sliver.clone(), counter.clone()], 40.0), [block, counter]);
        assert_eq!(without_slivers(vec![sliver.clone()], 40.0), [sliver]);
        // A stroke in a drawing whose units are large.
        let thin = BezPath::from_svg("M0,0 L1,0 L1,0.02 L0,0.02 Z").unwrap();
        let other = BezPath::from_svg("M0,1 L0.9,1 L0.9,1.02 L0,1.02 Z").unwrap();
        assert_eq!(without_slivers(vec![thin.clone(), other.clone()], 0.02), [thin, other]);
    }
}
