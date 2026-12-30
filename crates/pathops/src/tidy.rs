//! Tidy up Paths (`path.tidyUpPaths`, docs/spec/03a › Tidy up Paths and question 9).

use std::collections::HashSet;

use glyphcraft_geom::curve_faults::{MAX_STRAIGHTEN, almost_straight};

use crate::PathOpError;
use crate::boolean::SMOOTH_MAX_DEGREES;
use crate::contour::{Contour, NodeKind, RNode, Ring, dist_to_segment};

/// Points within this many units of a line, or of each other, count as on it, or as one point.
pub const TIDY_TOLERANCE: f64 = 0.01;

/// Tidy up Paths on one contour, on the on-curve nodes `selected` (indices into
/// `contour.nodes`), or on all of them. In this order it
/// 1. turns curves whose off-curve nodes lie on the line between their ends into lines (either
///    end node selected),
/// 2. merges nodes that sit on the node before them, when the segment between them is straight
///    or has no extent (both selected),
/// 3. removes a node that lies on the line between its on-curve neighbours when both its
///    segments run along that line: lines, or curves whose off-curve nodes lie on it (the node
///    selected; the ends of an open contour stay). The segment that replaces the two is a line,
///    so the outline does not change,
/// 4. makes each selected node smooth when a curve meets it and its two directions are within
///    1°, and a corner otherwise.
///
/// Removing points can break compatibility with other masters (`tidyUp.mayBreakCompatibility`);
/// that check belongs to the caller, and [`tidy_up_together`] keeps them alike.
pub fn tidy_up(contour: &Contour, selected: Option<&[usize]>) -> Result<Contour, PathOpError> {
    tidy_up_straightening(contour, selected, 0.0)
}

/// [`tidy_up`] that also turns into lines the curves (both end nodes selected) whose every point
/// lies less than `straighten` units from the line between their ends: the repair for the audit's
/// almost-straight curves, which goes by the same [`almost_straight`]. At most [`MAX_STRAIGHTEN`] is used.
pub fn tidy_up_straightening(contour: &Contour, selected: Option<&[usize]>, straighten: f64) -> Result<Contour, PathOpError> {
    tidy_up_together(&[contour], selected, straighten)?.pop().ok_or_else(|| PathOpError::Malformed("no path was given".into()))
}

/// [`tidy_up_straightening`] on the drawings of one contour in several masters, which stay built the same: a curve becomes a line and a node
/// goes only where that is so in every drawing. Smooth or corner is decided in each. Drawings that are not built the same are tidied
/// each by itself.
pub fn tidy_up_together(contours: &[&Contour], selected: Option<&[usize]>, straighten: f64) -> Result<Vec<Contour>, PathOpError> {
    let straighten = if straighten.is_finite() { straighten.clamp(0.0, MAX_STRAIGHTEN) } else { 0.0 };
    let mut rings = contours.iter().map(|contour| Ring::from_contour(contour)).collect::<Result<Vec<Ring>, _>>()?;
    if !rings.windows(2).all(|pair| matches!(pair, [a, b] if a.alike(b))) {
        return contours.iter().map(|contour| tidy_up_straightening(contour, selected, straighten)).collect();
    }
    let set: Option<HashSet<usize>> = selected.map(|s| s.iter().copied().collect());
    let chosen = |r: &RNode| set.as_ref().is_none_or(|s| r.src.is_some_and(|i| s.contains(&i)));
    let Some((closed, ends)) = rings.first().map(|ring| (ring.closed, ring.segment_ends())) else { return Ok(Vec::new()) };
    let into_line = |ring: &mut Ring, j: usize| {
        if let Some(r) = ring.nodes.get_mut(j) {
            r.ctrl.clear();
            r.node.kind = NodeKind::Line;
        }
    };

    for j in ends {
        let flat = |ring: &Ring| {
            (ring.prev(j).and_then(|p| ring.nodes.get(p)).is_some_and(chosen) || ring.nodes.get(j).is_some_and(chosen))
                && ring.seg(j).is_some_and(|s| {
                    s.is_curve()
                        && (s.ctrl.iter().all(|c| dist_to_segment(c.point, s.from, s.to) <= TIDY_TOLERANCE)
                            || almost_straight(&s.measured(), straighten).is_some())
                })
        };
        if rings.iter().all(flat) {
            rings.iter_mut().for_each(|ring| into_line(ring, j));
        }
    }

    // The rings have as many nodes each, here and below.
    let len = |rings: &[Ring]| rings.first().map_or(0, Ring::len);
    let mut j = usize::from(!closed);
    // Each pass of the loop either removes a node or moves on, so it ends.
    while j < len(&rings) && len(&rings) > 1 {
        if rings.iter().all(|ring| ring.zero_length(j, TIDY_TOLERANCE, |a, b| chosen(a) && chosen(b))) {
            rings.iter_mut().for_each(|ring| ring.merge_back(j));
        } else {
            j += 1;
        }
    }

    for _pass in 0..2 {
        let mut j = usize::from(!closed);
        // Each step removes a node and steps back by at most one, or moves on.
        while j < len(&rings) && len(&rings) > 2 {
            if rings.iter().all(|ring| on_line_between(ring, j) && ring.nodes.get(j).is_some_and(chosen)) {
                for ring in &mut rings {
                    // The segment out of `j` keeps its off-curve nodes on the node that ends it.
                    if let Some(next) = ring.next(j) {
                        into_line(ring, next);
                    }
                    ring.nodes.remove(j);
                }
                j = j.saturating_sub(1).max(usize::from(!closed));
            } else {
                j += 1;
            }
        }
    }

    for ring in &mut rings {
        let last = ring.len().saturating_sub(1);
        for j in 0..ring.len() {
            if !ring.nodes.get(j).is_some_and(chosen) {
                continue;
            }
            let end = !ring.closed && (j == 0 || j == last);
            let smooth = !end && ring.looks_smooth(j, SMOOTH_MAX_DEGREES).unwrap_or(false);
            if let Some(r) = ring.nodes.get_mut(j) {
                r.node.smooth = smooth;
            }
        }
    }
    Ok(rings.iter().map(Ring::to_contour).collect())
}

/// Is node `j` on the line between its on-curve neighbours, with both its segments along that
/// line? A curve counts when all its off-curve nodes lie on the line between the neighbours: it
/// may run back over itself, but it draws nothing off that line.
fn on_line_between(ring: &Ring, j: usize) -> bool {
    let (Some(seg_in), Some(seg_out)) = (ring.seg(j), ring.next(j).and_then(|n| ring.seg(n))) else { return false };
    let (a, p, b) = (seg_in.from, seg_in.to, seg_out.to);
    let ab = b - a;
    let len2 = ab.hypot2();
    if len2 <= 0.0 {
        return false;
    }
    let t = (p - a).dot(ab) / len2;
    t > 0.0
        && t < 1.0
        && dist_to_segment(p, a, b) <= TIDY_TOLERANCE
        && seg_in.ctrl.iter().chain(seg_out.ctrl).all(|c| dist_to_segment(c.point, a, b) <= TIDY_TOLERANCE)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::contour::{Node, contours_from_bez};
    use glyphcraft_geom::{BezPath, Point};

    #[test]
    fn redundant_points_go_and_node_types_are_set() {
        // A square drawn with: a flat curve on the bottom, a point in the middle of the right
        // edge, a doubled corner at the top right, and a round top left corner.
        let path = BezPath::from_svg("M0,0 C30,0 70,0 100,0 L100,50 L100,100 L100,100 L40,100 C20,100 0,80 0,60 Z").unwrap();
        let c = contours_from_bez(&path).remove(0).tagged();
        let out = tidy_up(&c, None).unwrap();
        let points: Vec<Point> = out.nodes.iter().filter(|n| n.on_curve()).map(|n| n.point).collect();
        assert_eq!(
            points,
            vec![Point::new(0.0, 0.0), Point::new(100.0, 0.0), Point::new(100.0, 100.0), Point::new(40.0, 100.0), Point::new(0.0, 60.0)]
        );
        assert_eq!(out.nodes[1].kind, NodeKind::Line);
        // The line meets the round corner along its handle: smooth. Lines meet at corners.
        let on: Vec<&Node> = out.nodes.iter().filter(|n| n.on_curve()).collect();
        assert!(on[3].smooth && on[4].smooth);
        assert!(!on[0].smooth && !on[1].smooth && !on[2].smooth);
        // A second run changes nothing.
        assert_eq!(tidy_up(&out, None).unwrap(), out);
    }

    #[test]
    fn only_selected_nodes_are_tidied() {
        let path = BezPath::from_svg("M0,0 L50,0 L100,0 L100,100 L50,100 L0,100 Z").unwrap();
        let c = contours_from_bez(&path).remove(0);
        // Node 1 (50,0) is selected; node 4 (50,100) is not.
        let out = tidy_up(&c, Some(&[1])).unwrap();
        assert_eq!(out.nodes.len(), 5);
        assert!(out.nodes.iter().all(|n| n.point != Point::new(50.0, 0.0)));
        assert!(out.nodes.iter().any(|n| n.point == Point::new(50.0, 100.0)));
    }

    #[test]
    fn one_selected_end_straightens_a_curve_with_handles_on_its_line() {
        // Nodes: (0,0), off (30,0), off (70,0), (100,0), (100,100), (0,100). Only (100,0), the
        // end of the flat curve, is selected.
        let path = BezPath::from_svg("M0,0 C30,0 70,0 100,0 L100,100 L0,100 Z").unwrap();
        let c = contours_from_bez(&path).remove(0).tagged();
        let out = tidy_up(&c, Some(&[3])).unwrap();
        assert!(out.nodes.iter().all(Node::on_curve), "{:?}", out.nodes);
        assert_eq!(out.nodes.len(), 4);
    }

    #[test]
    fn a_node_between_a_line_and_a_curve_along_the_same_line_is_removed() {
        // (50,0) sits between a line from (0,0) and a curve to (100,0) whose first handle runs
        // back to (30,0): the curve stays on the line, but not between its own ends.
        let path = BezPath::from_svg("M0,0 L50,0 C30,0 80,0 100,0 L100,100 L0,100 Z").unwrap();
        let c = contours_from_bez(&path).remove(0).tagged();
        let out = tidy_up(&c, Some(&[1])).unwrap();
        let points: Vec<Point> = out.nodes.iter().map(|n| n.point).collect();
        assert_eq!(points, vec![Point::new(0.0, 0.0), Point::new(100.0, 0.0), Point::new(100.0, 100.0), Point::new(0.0, 100.0)]);
        assert_eq!(out.nodes[1].kind, NodeKind::Line);

        // A stem running into a curve keeps its top node: the curve's handle continues the stem,
        // but the node is not on the line between its on-curve neighbours.
        let stem = BezPath::from_svg("M0,0 L0,100 C0,150 50,200 100,200 L100,0 Z").unwrap();
        let c = contours_from_bez(&stem).remove(0).tagged();
        let out = tidy_up(&c, Some(&[1])).unwrap();
        assert!(out.nodes.iter().any(|n| n.point == Point::new(0.0, 100.0)));
        assert!(out.nodes[1].smooth);
    }

    #[test]
    fn masters_that_are_tidied_together_stay_built_the_same() {
        // The node at (50,0) is on the line in the first only, the one at (50,100) in both; the last curve is flat in the first only.
        let one = BezPath::from_svg("M0,0 L50,0 L100,0 L100,100 L50,100 L0,100 C0,70 0,30 0,0 Z").unwrap();
        let two = BezPath::from_svg("M0,0 L50,-9 L100,0 L100,100 L50,100 L0,100 C-20,70 -20,30 0,0 Z").unwrap();
        let [a, b] = [one, two].map(|path| contours_from_bez(&path).remove(0).tagged());
        let out = tidy_up_together(&[&a, &b], None, 0.0).unwrap();
        let kinds = |c: &Contour| c.nodes.iter().map(|n| n.kind).collect::<Vec<_>>();
        assert_eq!(kinds(&out[0]), kinds(&out[1]));
        let has = |c: &Contour, x: f64, y: f64| c.nodes.iter().any(|n| n.point == Point::new(x, y));
        assert!(has(&out[0], 50.0, 0.0) && has(&out[1], 50.0, -9.0));
        assert!(!has(&out[0], 50.0, 100.0) && !has(&out[1], 50.0, 100.0));
        assert_eq!(tidy_up(&a, None).unwrap().nodes.len(), 4);
    }
}
