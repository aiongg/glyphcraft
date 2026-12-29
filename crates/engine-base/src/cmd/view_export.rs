//! Part of `cmd::view_export`: what more than one area uses of it.

use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_model::{Guide, Layer, NodeKind, Shape};
use glyphcraft_proof::{Mark, Segment, VectorInk};

/// `path` as the proof's writers take an outline.
pub fn segments(path: &BezPath) -> Vec<Segment> {
    let xy = |p: Point| [p.x, p.y];
    path.elements()
        .iter()
        .map(|el| match *el {
            PathEl::MoveTo(p) => Segment::Move(xy(p)),
            PathEl::LineTo(p) => Segment::Line(xy(p)),
            PathEl::QuadTo(c, p) => Segment::Quad(xy(c), xy(p)),
            PathEl::CurveTo(a, b, p) => Segment::Cubic(xy(a), xy(b), xy(p)),
            PathEl::ClosePath => Segment::Close,
        })
        .collect()
}

/// The nodes and handles of the layer's paths, where the outline has them; `at` turns font units around the glyph's origin
/// into the points of the marks. A handle joins a control point to the on-curve point next to it, and two
/// control points of a quadratic run to each other.
pub fn nodes<E>(layer: &Layer, at: impl Fn(f64, f64) -> [f64; 2], push: &mut impl FnMut(Mark) -> Result<(), E>) -> Result<(), E> {
    for shape in &layer.shapes {
        let Shape::Path(path) = shape else { continue };
        let path = path.resolved();
        let ns = &path.nodes;
        let count = ns.len();
        let off = |i: usize| ns.get(i).is_some_and(|n| n.kind == NodeKind::OffCurve);
        // The first on-curve kind at or after each node, going round the path once.
        let mut run_ends: Vec<Option<NodeKind>> = vec![None; count];
        let mut end = None;
        for k in (0..count).rev().chain((0..count).rev()) {
            if let Some(n) = ns.get(k).filter(|n| n.kind != NodeKind::OffCurve) {
                end = Some(n.kind);
            }
            if let Some(slot) = run_ends.get_mut(k) {
                *slot = end;
            }
        }
        for (i, n) in ns.iter().enumerate() {
            let next = if i + 1 < count {
                Some(i + 1)
            } else if path.closed && count > 1 {
                Some(0)
            } else {
                None
            };
            let Some(j) = next else { continue };
            let Some(m) = ns.get(j) else { continue };
            let handle = match (off(i), off(j)) {
                (true, false) | (false, true) => true,
                // Two control points in a row: a handle only in a quadratic run (whose segment
                // ends in a qcurve node, or which has no on-curve node at all).
                (true, true) => run_ends.get(j).copied().flatten().is_none_or(|kind| kind == NodeKind::QCurve),
                (false, false) => false,
            };
            if handle {
                push(Mark::Line { from: at(n.x, n.y), to: at(m.x, m.y), ink: VectorInk::Handle })?;
            }
        }
        for n in ns {
            push(Mark::Node { at: at(n.x, n.y), on_curve: n.kind != NodeKind::OffCurve })?;
        }
    }
    Ok(())
}

/// The part of guide `g`, placed in its layer, inside `[left, top, right, bottom]` in points; `at` turns font units
/// around the glyph's origin into points.
pub fn guide_line(g: &Guide, at: impl Fn(f64, f64) -> [f64; 2], [left, top, right, bottom]: [f64; 4]) -> Option<([f64; 2], [f64; 2])> {
    if ![g.x, g.y, g.angle].iter().all(|v| v.is_finite()) {
        return None;
    }
    let [px, py] = at(g.x, g.y);
    let rad = g.angle.to_radians();
    // Page y grows downwards, so the counter-clockwise angle turns the other way.
    let (dx, dy) = (rad.cos(), -rad.sin());
    let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
    for (start, d, min, max) in [(px, dx, left, right), (py, dy, top, bottom)] {
        if d.abs() < 1e-12 {
            if !(min..=max).contains(&start) {
                return None;
            }
            continue;
        }
        let (a, b) = ((min - start) / d, (max - start) / d);
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
    }
    if !(t0.is_finite() && t1.is_finite()) || t0 >= t1 {
        return None;
    }
    Some(([px + t0 * dx, py + t0 * dy], [px + t1 * dx, py + t1 * dy]))
}

/// A line rounded to a thousandth of a point, so a guide shown at the same place by several
/// glyphs is drawn once.
pub fn key_of(from: [f64; 2], to: [f64; 2]) -> [i64; 4] {
    let r = |v: f64| (v * 1000.0).round() as i64;
    let [a, b] = from;
    let [c, d] = to;
    [r(a), r(b), r(c), r(d)]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use super::*;

    fn guide(x: f64, y: f64, angle: f64) -> Guide {
        Guide { x, y, angle, ..Default::default() }
    }

    #[test]
    fn handles_of_a_long_contour_without_on_curve_points_take_linear_time() {
        use glyphcraft_model::{Node, Path};
        let nodes_in = (0..100_000i32).map(|i| Node::new(f64::from(i), 0.0, NodeKind::OffCurve)).collect();
        let mut layer = Layer::new("m01", 600.0);
        layer.shapes.push(Shape::Path(Path::new(true, nodes_in)));
        let mut marks = Vec::new();
        let start = std::time::Instant::now();
        nodes(&layer, |x, y| [x, y], &mut |mark| {
            marks.push(mark);
            Ok::<(), ()>(())
        })
        .unwrap();
        // A search round the contour for every point takes far longer.
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        assert_eq!(marks.len(), 200_000, "a handle and a node for every point");
    }

    #[test]
    fn guides_cross_the_whole_page() {
        let id = |x: f64, y: f64| [x, 100.0 - y];
        // A horizontal guide at y = 40 runs from edge to edge.
        assert_eq!(guide_line(&guide(30.0, 40.0, 0.0), id, [0.0, 0.0, 200.0, 100.0]), Some(([0.0, 60.0], [200.0, 60.0])));
        // A vertical one, outside the page, is dropped.
        assert_eq!(guide_line(&guide(300.0, 0.0, 90.0), id, [0.0, 0.0, 200.0, 100.0]), None);
        // A diagonal through the page's centre meets two edges.
        let (from, to) = guide_line(&guide(100.0, 50.0, 45.0), id, [0.0, 0.0, 200.0, 100.0]).unwrap();
        assert!((from[0] - 50.0).abs() < 1e-9 && (from[1] - 100.0).abs() < 1e-9, "{from:?}");
        assert!((to[0] - 150.0).abs() < 1e-9 && to[1].abs() < 1e-9, "{to:?}");
        assert_eq!(guide_line(&guide(f64::NAN, 0.0, 0.0), id, [0.0, 0.0, 200.0, 100.0]), None);
    }
}
