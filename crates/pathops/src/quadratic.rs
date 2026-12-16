//! Cubic segments rewritten as quadratic splines, for the operations that build new curves on a
//! layer drawn with quadratic ones: Offset Curve, Make Stroke and Expand Outline build their
//! offsets, joins and caps as cubics and hand them back in the layer's own curve type.

use glyphcraft_geom::{CubicBez, cubics_to_quadratic_splines};

use crate::PathOpError;
use crate::contour::{Contour, MAX_NODES, Node, NodeKind, Ring, round_to_grid};

/// Most distance, in units, between a cubic and the quadratic spline that replaces it.
pub const QUADRATIC_TOLERANCE: f64 = 0.25;

/// Whether the curves of `contours` are quadratic: true with any quadratic segment, false with
/// cubic ones only, `None` without a curve. The model reads a layer's curve type the same way.
pub fn contours_quadratic(contours: &[Contour]) -> Option<bool> {
    let mut cubic = false;
    for n in contours.iter().flat_map(|c| c.nodes.iter()) {
        match n.kind {
            NodeKind::QCurve => return Some(true),
            NodeKind::Curve => cubic = true,
            NodeKind::Line | NodeKind::OffCurve => {}
        }
    }
    cubic.then_some(false)
}

/// `contours` with every cubic segment replaced by a quadratic spline within `tolerance` units.
/// The new off-curve points are rounded to multiples of `grid` units (0: not rounded). On-curve
/// nodes keep their place, kind aside, and their smooth flag and tag; lines and quadratic segments
/// stay as they are. A cubic no spline fits within the tolerance stays cubic, and so does a
/// contour whose node list is malformed.
pub fn make_quadratic(contours: Vec<Contour>, tolerance: f64, grid: f64) -> Result<Vec<Contour>, PathOpError> {
    let mut out = Vec::with_capacity(contours.len());
    let mut count = 0usize;
    for contour in contours {
        let Ok(mut ring) = Ring::from_contour(&contour) else {
            count = count.saturating_add(contour.nodes.len());
            out.push(contour);
            continue;
        };
        for j in ring.segment_ends() {
            let Some(seg) = ring.seg(j).filter(|s| s.kind == NodeKind::Curve) else { continue };
            let [a, b] = seg.ctrl else { continue };
            let cubic = CubicBez::new(seg.from, a.point, b.point, seg.to);
            let Some(spline) = cubics_to_quadratic_splines(&[cubic], tolerance).and_then(|v| v.into_iter().next()) else { continue };
            let off: Vec<Node> = match spline.points() {
                [_, off @ .., _] if !off.is_empty() => off.iter().map(|p| Node::off(round_to_grid(*p, grid))).collect(),
                _ => continue,
            };
            if let Some(r) = ring.nodes.get_mut(j) {
                r.node.kind = NodeKind::QCurve;
                r.ctrl = off;
            }
        }
        let contour = ring.to_contour();
        count = count.saturating_add(contour.nodes.len());
        out.push(contour);
    }
    if count > MAX_NODES {
        return Err(PathOpError::TooManyNodes(count));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use glyphcraft_geom::{Point, Shape};

    use super::*;

    fn on(x: f64, y: f64, kind: NodeKind) -> Node {
        Node::new(Point::new(x, y), kind)
    }

    fn off(x: f64, y: f64) -> Node {
        Node::off(Point::new(x, y))
    }

    /// A closed contour of four quarter circles of radius 100 as cubics.
    fn cubic_circle() -> Contour {
        let k = 55.228;
        Contour::new(
            true,
            vec![
                on(100.0, 0.0, NodeKind::Curve),
                off(100.0, k),
                off(k, 100.0),
                on(0.0, 100.0, NodeKind::Curve),
                off(-k, 100.0),
                off(-100.0, k),
                on(-100.0, 0.0, NodeKind::Curve),
                off(-100.0, -k),
                off(-k, -100.0),
                on(0.0, -100.0, NodeKind::Curve),
                off(k, -100.0),
                off(100.0, -k),
            ],
        )
    }

    #[test]
    fn the_curve_type_follows_any_quadratic_segment() {
        let line = Contour::new(true, vec![on(0.0, 0.0, NodeKind::Line), on(10.0, 0.0, NodeKind::Line), on(10.0, 10.0, NodeKind::Line)]);
        let quad = Contour::new(false, vec![on(0.0, 0.0, NodeKind::Line), off(5.0, 10.0), on(10.0, 0.0, NodeKind::QCurve)]);
        assert_eq!(contours_quadratic(std::slice::from_ref(&line)), None);
        assert_eq!(contours_quadratic(&[line.clone(), cubic_circle()]), Some(false));
        assert_eq!(contours_quadratic(&[cubic_circle(), quad]), Some(true));
    }

    #[test]
    fn cubics_become_splines_within_the_tolerance_and_lines_stay() {
        let mut nodes = cubic_circle().nodes;
        // A straight edge between two curves stays a line: (0, 100) to (-30, 100), before the
        // second quarter.
        nodes.insert(4, on(-30.0, 100.0, NodeKind::Line));
        let input = Contour::new(true, nodes);
        let out = make_quadratic(vec![input.clone()], QUADRATIC_TOLERANCE, 0.0).unwrap();
        let [c] = out.as_slice() else { panic!("one contour expected, got {out:?}") };
        assert!(c.nodes.iter().all(|n| n.kind != NodeKind::Curve), "{c:?}");
        assert_eq!(c.nodes.iter().filter(|n| n.kind == NodeKind::QCurve).count(), 4);
        assert_eq!(c.nodes.iter().filter(|n| n.kind == NodeKind::Line).count(), 1);
        let on_curve = |c: &Contour| c.nodes.iter().filter(|n| n.on_curve()).map(|n| n.point).collect::<Vec<_>>();
        assert_eq!(on_curve(c), on_curve(&input));
        let (a, b) = (input.to_bez().unwrap().area(), c.to_bez().unwrap().area());
        // Within the tolerance all round: at most the perimeter times the tolerance.
        assert!((a - b).abs() < 2.0 * std::f64::consts::PI * 100.0 * QUADRATIC_TOLERANCE, "{a} vs {b}");
    }

    #[test]
    fn new_off_curve_points_land_on_the_grid() {
        let out = make_quadratic(vec![cubic_circle()], QUADRATIC_TOLERANCE, 1.0).unwrap();
        for n in out.iter().flat_map(|c| c.nodes.iter()) {
            assert_eq!(n.point.x, n.point.x.round(), "{n:?}");
            assert_eq!(n.point.y, n.point.y.round(), "{n:?}");
        }
    }
}
