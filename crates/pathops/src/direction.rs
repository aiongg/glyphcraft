//! Correct Path Direction: directions from nesting, start nodes and shape order
//! (`path.correctPathDirection`, `paths.directionConvention`, docs/spec/03a › question 16).

use glyphcraft_geom::{BezPath, ParamCurveExtrema, ParamCurveNearest, Point, Rect, Shape};

use crate::PathOpError;
use crate::contour::{Contour, Ring};

/// Most closed contours whose nesting one call works out; the pairs grow with the square.
pub const MAX_NESTING_CONTOURS: usize = 1_000;
/// Points of a contour tested for lying inside another.
const NESTING_SAMPLES: usize = 16;
/// A point this many units or less from a contour's outline lies on it, neither inside nor outside.
const TOUCH: f64 = 1.0;
/// A contour with this many sample points on another's outline shares a stretch of outline with
/// it and is not inside it: a counter never touches its outer contour along an edge.
const SHARED_OUTLINE: usize = 2;
/// Most work [`turned_inside`] takes on: the new contours times the nodes of all.
const MAX_INSIDE_WORK: usize = 2_000_000;
/// A closed contour with less area than this, in square units, has no direction.
const MIN_AREA: f64 = 1e-9;

/// Which of the contours `new` have to be turned round so that one put wholly inside a filled contour is a hole in it,
/// and one put into a hole is filled again: it then runs against the smallest contour around it, whichever way that one
/// runs. Only a contour that lies inside one that is not new, and crosses none, is turned. More contours than
/// [`MAX_NESTING_CONTOURS`], or more nodes than one call works through, turn none.
pub fn turned_inside(contours: &[Contour], new: &[usize]) -> Result<Vec<usize>, PathOpError> {
    let total: usize = contours.iter().map(|c| c.nodes.len()).sum();
    if contours.len() > MAX_NESTING_CONTOURS || total.saturating_mul(new.len()) > MAX_INSIDE_WORK {
        return Ok(Vec::new());
    }
    let rings = contours.iter().map(Ring::from_contour).collect::<Result<Vec<_>, _>>()?;
    let info: Vec<Option<Nesting>> = rings.iter().map(Nesting::new).collect();
    let live = |i: usize| info.get(i).and_then(Option::as_ref).filter(|n| n.area.abs() >= MIN_AREA);
    // From the outside in: a contour goes by the way the one around it runs in the end.
    let mut inwards: Vec<(usize, &Nesting)> = new.iter().filter_map(|&b| Some((b, live(b)?))).collect();
    inwards.sort_by(|a, b| b.1.area.abs().total_cmp(&a.1.area.abs()).then(a.0.cmp(&b.0)));
    inwards.dedup_by_key(|(b, _)| *b);
    let mut turned: Vec<usize> = Vec::new();
    for (b, nb) in inwards {
        let others = || (0..info.len()).filter(|&a| a != b).filter_map(|a| Some((a, live(a)?)));
        let holders: Vec<(usize, &Nesting)> = others().filter(|(a, na)| na.holds(*a, nb, b)).collect();
        if holders.iter().all(|(a, _)| new.contains(a)) || others().any(|(_, na)| nb.crosses(na)) {
            continue;
        }
        let around = holders.iter().min_by(|x, y| x.1.area.abs().total_cmp(&y.1.area.abs()));
        // The way the one around it runs once it is turned itself.
        let runs = |a: usize, na: &Nesting| (na.area > 0.0) != turned.contains(&a);
        if around.is_some_and(|(a, na)| runs(*a, na) == (nb.area > 0.0)) {
            turned.push(b);
        }
    }
    Ok(turned)
}

/// For each contour the outermost one it lies in, by its index, or its own for one that lies in none: a ring and its hole
/// are one shape, and so is what stands in the hole. An open contour can lie in others and holds none. With more contours
/// than [`MAX_NESTING_CONTOURS`], or more nodes than one call works through, each stands for itself.
pub fn outermost(contours: &[Contour]) -> Result<Vec<usize>, PathOpError> {
    let own: Vec<usize> = (0..contours.len()).collect();
    let total: usize = contours.iter().map(|c| c.nodes.len()).sum();
    if contours.len() > MAX_NESTING_CONTOURS || total > crate::MAX_NODES {
        return Ok(own);
    }
    let rings = contours.iter().map(Ring::from_contour).collect::<Result<Vec<_>, _>>()?;
    let info: Vec<Option<Nesting>> = rings.iter().map(Nesting::of).collect();
    let holds = |a: usize, b: usize, nb: &Nesting| {
        info.get(a).and_then(Option::as_ref).filter(|na| a != b && na.holds(a, nb, b)).map(|na| (a, na.area.abs()))
    };
    let largest = |b: usize| {
        let nb = info.get(b)?.as_ref()?;
        (0..info.len()).filter_map(|a| holds(a, b, nb)).max_by(|x, y| x.1.total_cmp(&y.1)).map(|(a, _)| a)
    };
    let around: Vec<Option<usize>> = own.iter().map(|&b| largest(b)).collect();
    // What holds a contour is larger, or as large and earlier, so this ends.
    let last = |mut at: usize| {
        while let Some(next) = around.get(at).copied().flatten() {
            at = next;
        }
        at
    };
    Ok(own.into_iter().map(last).collect())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Directed {
    /// The contours in their new order.
    pub contours: Vec<Contour>,
    /// For each result contour, the index of the input contour it is.
    pub order: Vec<usize>,
}

/// Correct Path Direction on one layer's contours. A closed contour inside an even number of
/// others (an outer contour) runs counter-clockwise, y up; one inside an odd number (a counter)
/// runs clockwise. A contour is inside another when that one is larger, its box holds the
/// contour's box, none of the contour's sample points (nodes and segment midpoints) lies outside
/// it by more than a unit and fewer than two lie on its outline, so two contours that only
/// overlap or share an edge are both outer. A holder
/// does not count for a contour that crosses a larger counter of that holder: a bar across the
/// counter of an O is outer. Each closed contour then starts at its lowest, then leftmost,
/// on-curve node, and the contours are sorted by [`shape_order`].
/// Open contours keep their direction and start and are sorted with the rest. Contours with no
/// area keep their direction.
pub fn correct_direction(contours: &[Contour]) -> Result<Directed, PathOpError> {
    let total: usize = contours.iter().map(|c| c.nodes.len()).sum();
    if total > crate::MAX_NODES {
        return Err(PathOpError::TooManyNodes(total));
    }
    let mut rings = contours.iter().map(Ring::from_contour).collect::<Result<Vec<_>, _>>()?;
    let closed = rings.iter().filter(|r| r.closed).count();
    if closed > MAX_NESTING_CONTOURS {
        return Err(PathOpError::TooManyContours(closed));
    }
    let info: Vec<Option<Nesting>> = rings.iter().map(Nesting::new).collect();
    let live = |i: usize| info.get(i).and_then(Option::as_ref).filter(|n| n.area.abs() >= MIN_AREA);
    // holders[b]: the contours that hold contour b.
    let holders: Vec<Vec<usize>> = (0..info.len())
        .map(|b| {
            let Some(nb) = live(b) else { return Vec::new() };
            (0..info.len()).filter(|&a| a != b && live(a).is_some_and(|na| na.holds(a, nb, b))).collect()
        })
        .collect();
    let holds = |a: usize, c: usize| holders.get(c).is_some_and(|h| h.contains(&a));
    for (b, ring) in rings.iter_mut().enumerate() {
        let Some(nb) = live(b) else { continue };
        // A contour that crosses a larger counter of one of its holders (the bar of a Θ across
        // the counter) adds ink there, so that holder does not count. The counter, crossed by a
        // smaller contour, keeps its holder.
        let mine = holders.get(b).map_or(&[][..], Vec::as_slice);
        let crossed: Vec<usize> = if mine.is_empty() {
            Vec::new()
        } else {
            (0..info.len())
                .filter(|&c| c != b && !holds(b, c) && !holds(c, b))
                .filter(|&c| live(c).is_some_and(|nc| nc.larger_than(c, nb, b) && nb.crosses(nc)))
                .collect()
        };
        let depth = mine.iter().filter(|&&a| !crossed.iter().any(|&c| holds(a, c))).count();
        let want_ccw = depth.is_multiple_of(2);
        if (nb.area > 0.0) != want_ccw {
            *ring = ring.reversed();
        }
    }
    for ring in rings.iter_mut().filter(|r| r.closed) {
        let lowest = ring
            .nodes
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.node.point.y.total_cmp(&b.node.point.y).then(a.node.point.x.total_cmp(&b.node.point.x)))
            .map(|(i, _)| i);
        if let Some(i) = lowest {
            ring.nodes.rotate_left(i);
        }
    }
    let boxes: Vec<Option<Rect>> = rings.iter().map(Ring::bounds).collect();
    let mut order: Vec<usize> = (0..rings.len()).collect();
    let place = |i: usize| shape_order(boxes.get(i).copied().flatten());
    order.sort_by(|&a, &b| place(a).0.total_cmp(&place(b).0).then(place(a).1.total_cmp(&place(b).1)));
    let contours = order.iter().filter_map(|&i| rings.get(i)).map(Ring::to_contour).collect();
    Ok(Directed { contours, order })
}

/// Where a shape with these bounds comes in the shape order, from the bottom left to the top right:
/// by the bottom-left corner's `x + y`, then by its `x`. Shapes without bounds come last.
pub fn shape_order(bounds: Option<Rect>) -> (f64, f64) {
    bounds.map_or((f64::INFINITY, f64::INFINITY), |r| (r.x0 + r.y0, r.x0))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Inside,
    On,
    Outside,
}

/// What the nesting test needs of one closed contour.
struct Nesting {
    path: BezPath,
    area: f64,
    bounds: Rect,
    samples: Vec<Point>,
}

impl Nesting {
    fn new(ring: &Ring) -> Option<Self> {
        ring.closed.then(|| Nesting::of(ring)).flatten()
    }

    /// Also of an open contour, which has no area and so holds nothing.
    fn of(ring: &Ring) -> Option<Self> {
        let first = ring.nodes.first()?.node.point;
        let path = ring.to_bez();
        let area = if ring.closed { path.area() } else { 0.0 };
        let bounds = ring.bounds()?;
        // The first node of an open contour ends no segment.
        let mut points: Vec<Point> = if ring.closed { Vec::new() } else { vec![first] };
        for j in ring.segment_ends() {
            if let Some(r) = ring.nodes.get(j) {
                points.push(r.node.point);
            }
            if let Some(seg) = ring.seg(j)
                && let Some(piece) = seg.pieces().first()
            {
                points.push(piece.eval(0.5));
            }
        }
        let step = points.len().div_ceil(NESTING_SAMPLES).max(1);
        let samples = points.into_iter().step_by(step).collect();
        Some(Self { path, area, bounds, samples })
    }

    /// Does this contour (input `a`) hold contour `b`?
    fn holds(&self, a: usize, b: &Nesting, b_index: usize) -> bool {
        if self.area.abs() < MIN_AREA || !self.larger_than(a, b, b_index) {
            return false;
        }
        let eps = 1e-9;
        let r = self.bounds;
        let q = b.bounds;
        if q.x0 < r.x0 - eps || q.y0 < r.y0 - eps || q.x1 > r.x1 + eps || q.y1 > r.y1 + eps {
            return false;
        }
        let mut on = 0;
        for p in &b.samples {
            match self.place(*p) {
                Place::Outside => return false,
                Place::On => on += 1,
                Place::Inside => {}
            }
        }
        on < SHARED_OUTLINE
    }

    /// Is this contour (input `a`) larger than contour `b`? Of two the same size, the earlier one.
    fn larger_than(&self, a: usize, b: &Nesting, b_index: usize) -> bool {
        let (sa, sb) = (self.area.abs(), b.area.abs());
        sa > sb || (sa == sb && a < b_index)
    }

    fn near(&self, p: Point) -> bool {
        self.path
            .segments()
            .any(|seg| ParamCurveExtrema::bounding_box(&seg).inflate(TOUCH, TOUCH).contains(p) && seg.nearest(p, 1e-3).distance_sq <= TOUCH * TOUCH)
    }

    /// Where a point lies against this contour; within [`TOUCH`] of its outline is on it.
    fn place(&self, p: Point) -> Place {
        match (self.near(p), self.path.winding(p) != 0) {
            (true, _) => Place::On,
            (false, true) => Place::Inside,
            (false, false) => Place::Outside,
        }
    }

    /// Do the two contours cross: their boxes overlap and the sample points of one lie partly
    /// inside the other and partly outside it?
    fn crosses(&self, other: &Nesting) -> bool {
        let (r, q) = (self.bounds, other.bounds);
        if q.x0 >= r.x1 || r.x0 >= q.x1 || q.y0 >= r.y1 || r.y0 >= q.y1 {
            return false;
        }
        let mixed = |of: &Nesting, by: &Nesting| {
            let places: Vec<Place> = of.samples.iter().map(|p| by.place(*p)).collect();
            places.contains(&Place::Inside) && places.contains(&Place::Outside)
        };
        mixed(self, other) || mixed(other, self)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::fixtures::rect;

    #[test]
    fn a_shape_is_an_outer_contour_with_all_that_lies_in_it() {
        let ring = |x: f64| [rect(x, 0.0, x + 300.0, 300.0), rect(x + 50.0, 50.0, x + 250.0, 250.0)];
        let ([outer, hole], [other, its_hole]) = (ring(0.0), ring(400.0));
        let dot = rect(100.0, 100.0, 200.0, 200.0);
        let line = Contour::new(false, dot.nodes.iter().take(2).copied().collect());
        let bar = rect(200.0, 120.0, 500.0, 180.0);
        // The holes come before their rings, as in fonts with another order.
        let all = [its_hole, hole, outer, other, dot, line, bar];
        assert_eq!(outermost(&all).unwrap(), [3, 2, 2, 3, 2, 2, 6], "the bar crosses both rings");
        assert_eq!(outermost(&[]).unwrap(), Vec::<usize>::new());
    }

    #[test]
    fn a_new_contour_inside_another_runs_against_it() {
        let turned = |all: &[Contour], new: &[usize]| turned_inside(all, new).unwrap();
        let back = |c: Contour| Contour::new(true, c.nodes.into_iter().rev().collect());
        let big = || rect(0.0, 0.0, 500.0, 500.0);
        let hole = || back(rect(100.0, 100.0, 400.0, 400.0));
        let small = || rect(200.0, 200.0, 300.0, 300.0);
        let none: Vec<usize> = Vec::new();
        for (what, all, new, out) in [
            ("a hole", vec![big(), small()], vec![1], vec![1]),
            ("a hole that is one", vec![big(), back(small())], vec![1], none.clone()),
            ("a hole in a font that runs the other way", vec![back(big()), back(small())], vec![1], vec![1]),
            ("filled in a hole", vec![big(), hole(), small()], vec![2], none.clone()),
            ("filled in a hole, drawn backwards", vec![big(), hole(), back(small())], vec![2], vec![2]),
            ("beside", vec![big(), rect(600.0, 0.0, 700.0, 100.0)], vec![1], none.clone()),
            ("across the edge", vec![big(), rect(400.0, 100.0, 700.0, 200.0)], vec![1], none.clone()),
            ("along the edge", vec![big(), rect(0.0, 100.0, 100.0, 200.0)], vec![1], none.clone()),
            ("across a hole", vec![big(), hole(), rect(50.0, 200.0, 450.0, 300.0)], vec![2], none.clone()),
            ("around what was there", vec![small(), big()], vec![1], none.clone()),
            ("a new letter with its hole, on empty paper", vec![big(), rect(100.0, 100.0, 400.0, 400.0)], vec![0, 1], none.clone()),
            ("a new letter with its hole, inside", vec![big(), rect(50.0, 50.0, 450.0, 450.0), hole()], vec![1, 2], vec![1, 2]),
            ("the same one twice, and none", vec![big(), small()], vec![1, 1, 7], vec![1]),
        ] {
            assert_eq!(turned(&all, &new), out, "{what}");
        }
        assert_eq!(turned(&[], &[0]), none);
    }

    #[test]
    fn a_counter_drawn_the_wrong_way_is_turned_round() {
        // Both squares counter-clockwise: the inner one is a counter and must run clockwise.
        let inner = rect(100.0, 100.0, 200.0, 200.0).tagged();
        let outer = rect(0.0, 0.0, 300.0, 300.0);
        let out = correct_direction(&[inner, outer]).unwrap();
        assert_eq!(out.order, vec![1, 0], "the outer contour is nearer the bottom left");
        let areas: Vec<f64> = out.contours.iter().map(|c| c.to_bez().unwrap().area()).collect();
        assert_eq!(areas, vec![90_000.0, -10_000.0]);
        // The counter starts at its lowest, leftmost node and keeps its node tags.
        let counter = &out.contours[1];
        assert_eq!(counter.nodes[0].point, Point::new(100.0, 100.0));
        assert_eq!(counter.nodes[0].tag, Some(0));
        let mut tags: Vec<_> = counter.nodes.iter().map(|n| n.tag.unwrap()).collect();
        tags.sort();
        assert_eq!(tags, vec![0, 1, 2, 3]);
        // A second run changes nothing.
        assert_eq!(correct_direction(&out.contours).unwrap().contours, out.contours);
    }

    #[test]
    fn contours_run_from_the_bottom_left_to_the_top_right() {
        // The bar of a t reaches past its stem's left edge, high up: the stem comes first.
        let stem = rect(60.0, 0.0, 160.0, 800.0);
        let bar = rect(-5.0, 600.0, 310.0, 680.0);
        assert_eq!(correct_direction(&[bar, stem]).unwrap().order, vec![1, 0]);
        // Two dots side by side: the left one first.
        let dots = [rect(250.0, 660.0, 380.0, 800.0), rect(40.0, 660.0, 170.0, 800.0)];
        assert_eq!(correct_direction(&dots).unwrap().order, vec![1, 0]);
    }

    #[test]
    fn overlapping_contours_are_both_outer_and_a_clockwise_outer_is_turned() {
        let a = rect(0.0, 0.0, 100.0, 100.0).reversed().unwrap();
        let b = rect(50.0, 50.0, 150.0, 150.0);
        let out = correct_direction(&[b, a]).unwrap();
        assert_eq!(out.order, vec![1, 0]);
        for c in &out.contours {
            assert!(c.to_bez().unwrap().area() > 0.0);
        }
        // Three levels: the island inside the counter is outer again.
        let three = [rect(0.0, 0.0, 300.0, 300.0), rect(50.0, 50.0, 250.0, 250.0), rect(100.0, 100.0, 200.0, 200.0)];
        let out = correct_direction(&three).unwrap();
        let signs: Vec<bool> = out.contours.iter().map(|c| c.to_bez().unwrap().area() > 0.0).collect();
        assert_eq!(signs, vec![true, false, true]);
    }

    #[test]
    fn a_bar_across_a_counter_is_outer_and_a_slash_leaves_the_counter_alone() {
        // A Θ drawn with overlap: the bar lies inside the outer contour but crosses the counter.
        let outer = rect(0.0, 0.0, 300.0, 300.0);
        let counter = rect(50.0, 50.0, 250.0, 250.0).reversed().unwrap();
        let bar = rect(20.0, 130.0, 280.0, 170.0);
        let out = correct_direction(&[outer.clone(), counter.clone(), bar]).unwrap();
        let sign = |i: usize| out.contours[out.order.iter().position(|&o| o == i).unwrap()].to_bez().unwrap().area() > 0.0;
        assert_eq!([sign(0), sign(1), sign(2)], [true, false, true]);
        // A slash through the whole letter crosses the counter too; the counter stays a counter.
        let mut slash = BezPath::new();
        for (i, p) in [(-40.0, -20.0), (-10.0, -40.0), (340.0, 320.0), (310.0, 340.0)].into_iter().enumerate() {
            if i == 0 { slash.move_to(p) } else { slash.line_to(p) }
        }
        slash.close_path();
        let slash = crate::contour::contours_from_bez(&slash).remove(0);
        let out = correct_direction(&[outer, counter, slash]).unwrap();
        let sign = |i: usize| out.contours[out.order.iter().position(|&o| o == i).unwrap()].to_bez().unwrap().area() > 0.0;
        assert_eq!([sign(0), sign(1), sign(2)], [true, false, true]);
    }

    #[test]
    fn a_patch_over_the_foot_of_a_stem_is_outer() {
        // A Ge with descender: the Γ, the descender below it, and a patch drawn over the stem's
        // foot that reaches past its right edge. The patch's box lies in the Γ's, and most of the
        // patch inside the stem.
        let body = BezPath::from_svg("M176,0 L176,726 L371,726 L371,810 L63,810 L63,0 Z").unwrap();
        let stem = crate::contour::contours_from_bez(&body).remove(0);
        let descender = rect(151.0, -147.0, 253.0, 81.0);
        let patch = rect(120.0, 0.0, 181.0, 81.0);
        let out = correct_direction(&[stem, descender, patch]).unwrap();
        assert!(out.contours.iter().all(|c| c.to_bez().unwrap().area() > 0.0));
        // A Pe with descender: the patch lies wholly in the right stem and shares its foot and
        // its right edge.
        let body = BezPath::from_svg("M176,0 L176,729 L396,729 L396,0 L509,0 L509,810 L63,810 L63,0 Z").unwrap();
        let body = crate::contour::contours_from_bez(&body).remove(0);
        let descender = rect(484.0, -147.0, 586.0, 81.0);
        let patch = rect(448.0, 0.0, 509.0, 81.0);
        let out = correct_direction(&[body, descender, patch]).unwrap();
        assert!(out.contours.iter().all(|c| c.to_bez().unwrap().area() > 0.0));
        // A counter touching its outer contour at one node is still a counter.
        let notch = BezPath::from_svg("M100,0 L200,100 L100,200 L50,100 Z").unwrap();
        let notch = crate::contour::contours_from_bez(&notch).remove(0);
        let out = correct_direction(&[rect(0.0, 0.0, 300.0, 300.0), notch]).unwrap();
        let areas: Vec<bool> = out.contours.iter().map(|c| c.to_bez().unwrap().area() > 0.0).collect();
        assert_eq!(areas, vec![true, false]);
    }
}
