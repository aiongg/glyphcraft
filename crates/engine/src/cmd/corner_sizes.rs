//! How large a corner can be cut, and the size of one that was cut earlier.
//!
//! An outline stores points and not how they came about. A corner that Round Corners, Open Corner or Loop Corner made
//! still has a size when making it sharp and cutting it again with that size gives the same outline: [`earlier_round`]
//! and [`earlier_open`] try that. A rounding beside a curve took the end of the curve with it, so it has none; nor has an
//! ink trap, which turns the lines beside it.

use glyphcraft_geom::Vec2;
use glyphcraft_model::{Font, Path};
use glyphcraft_pathops as po;
use po::corner_helpers::replace_with_corner;
use po::filters::Context;
use po::filters::round_corners::{CornerFit, corner_fit, round_corners};

use super::common::grid;
use super::corner_helpers::to_contour;

/// Most points of a path whose corners are measured: a window asks at each pass.
const MAX_POINTS: usize = 1_000;
/// How far, in steps of the grid, a point may be from where the cut puts it. The corner that is found again and the points
/// of the cut are each rounded to the grid.
const SAME: f64 = 2.0;

/// A corner that was cut earlier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EarlierCorner {
    pub size: f64,
    /// The node that is the corner once it is sharp again.
    pub node: usize,
    /// The largest size that changes something, where the kind has one.
    pub largest: Option<f64>,
}

fn fit(path: &Path, node: usize) -> Option<CornerFit> {
    if path.nodes.len() > MAX_POINTS {
        return None;
    }
    corner_fit(&to_contour(path), node)
}

/// The radius from which on a rounding of the corner `node` grows no more: it has half of a segment beside it.
pub fn largest_radius(path: &Path, node: usize) -> Option<f64> {
    fit(path, node).map(|fit| fit.radius(fit.room))
}

/// The width of the ink trap in the corner `node` that takes half of a segment beside it.
pub fn largest_ink_trap(path: &Path, node: usize) -> Option<f64> {
    // Its two nodes stand half the width from the corner, across the bisector.
    fit(path, node).map(|fit| 2.0 * fit.room * fit.slope.hypot(1.0) / fit.slope).filter(|width| width.is_finite())
}

/// The rounding whose arc ends at `end`.
pub fn earlier_round(font: &Font, path: &Path, end: usize) -> Option<EarlierCorner> {
    if path.nodes.len() > MAX_POINTS {
        return None;
    }
    let step = grid(font);
    let start = path.segments().iter().find(|seg| seg.end == end)?.start;
    let (from, to) = (path.nodes.get(start)?.point(), path.nodes.get(end)?.point());
    let now = to_contour(path);
    let sharp = replace_with_corner(&now, Some(end), step).ok()?;
    let [node] = *sharp.nodes.as_slice() else { return None };
    let corner = sharp.contour.nodes.get(node)?.point;
    let fit = corner_fit(&sharp.contour, node)?;
    let radius = fit.radius((corner.distance(from) + corner.distance(to)) / 2.0);
    let selection = [(0, node)];
    let cx = Context { grid: step, selection: &selection, ..Context::default() };
    let again = |size: f64| round_corners(std::slice::from_ref(&sharp.contour), size, false, &cx).ok()?.pop();
    let size = sized(radius, &now, step, again)?;
    Some(EarlierCorner { size, node, largest: Some(fit.radius(fit.room)) })
}

/// The open corner, or the loop, whose short side goes from `start` to `end`.
pub fn earlier_open(font: &Font, path: &Path, start: usize, end: usize) -> Option<EarlierCorner> {
    if path.nodes.len() > MAX_POINTS {
        return None;
    }
    let step = grid(font);
    let (from, to) = (path.nodes.get(start)?.point(), path.nodes.get(end)?.point());
    let now = to_contour(path);
    let (sharp, pairs) = po::reconnect_nodes_paired(std::slice::from_ref(&now), &[(0, start), (0, end)], step).ok()?;
    let ([contour], [(0, node)], [pair]) = (sharp.contours.as_slice(), sharp.selection.as_slice(), pairs.as_slice()) else { return None };
    if !pair.corner {
        return None;
    }
    let corner = contour.nodes.get(*node)?.point;
    let reach = (corner.distance(from) + corner.distance(to)) / 2.0;
    let again = |size: f64| po::open_corners(contour, &[*node], Vec2::new(size, size), step).ok().map(|opened| opened.contour);
    let size = sized(reach, &now, step, again)?;
    Some(EarlierCorner { size, node: *node, largest: None })
}

/// `measured` as the size that `again` gives the outline `now` with, a whole number when one does.
fn sized(measured: f64, now: &po::Contour, step: f64, again: impl Fn(f64) -> Option<po::Contour>) -> Option<f64> {
    let near = SAME * step.max(1.0);
    [measured.round(), measured].into_iter().filter(|size| *size > 0.0).find(|size| again(*size).is_some_and(|cut| same(&cut, now, near)))
}

/// Whether two contours have the same nodes, in the same order, each no further than `near` from the other's.
fn same(a: &po::Contour, b: &po::Contour, near: f64) -> bool {
    a.closed == b.closed
        && a.nodes.len() == b.nodes.len()
        && a.nodes.iter().zip(&b.nodes).all(|(a, b)| a.kind == b.kind && a.point.distance(b.point) <= near)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use glyphcraft_model::{Node, NodeKind};
    use serde_json::json;

    use super::*;
    use crate::Session;

    /// `corners` as a path in a font, and what `command` makes of it.
    fn cut(corners: &[(f64, f64)], command: &str, params: serde_json::Value) -> (Session, Path) {
        let mut s = Session::with_document();
        s.execute("glyph.newGlyph", &json!({"name": "n"})).unwrap();
        s.edit("draw", |font| {
            for layer in &mut font.glyph_mut("n")?.layers {
                let nodes = corners.iter().map(|(x, y)| Node::new(*x, *y, NodeKind::Line)).collect();
                layer.shapes = vec![glyphcraft_model::Shape::Path(Path::new(true, nodes))];
            }
            Ok(())
        })
        .unwrap();
        let layer = s.font().unwrap().masters[0].id.clone();
        let mut all = json!({"glyph": "n", "layer": layer});
        all.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
        s.execute(command, &all).unwrap();
        let path = s.font().unwrap().glyph("n").unwrap().layer(&layer).unwrap().path(0).unwrap().clone();
        (s, path)
    }

    const BOX: [(f64, f64); 4] = [(0.0, 0.0), (400.0, 0.0), (400.0, 300.0), (0.0, 300.0)];
    const SLANTED: [(f64, f64); 4] = [(0.0, 0.0), (400.0, 0.0), (520.0, 310.0), (90.0, 310.0)];

    /// The arcs of a path, by the node each ends at.
    fn arc(path: &Path) -> usize {
        path.segments().iter().find(|seg| path.nodes[seg.end].kind == NodeKind::Curve).unwrap().end
    }

    #[test]
    fn a_rounded_corner_has_its_radius_while_it_is_an_arc() {
        for (shape, node) in [(BOX, 0), (BOX, 1), (BOX, 2), (BOX, 3), (SLANTED, 1), (SLANTED, 2)] {
            let (s, path) = cut(&shape, "filter.roundCorners", json!({"points": [[0, node]], "radius": 40}));
            let found = earlier_round(s.font().unwrap(), &path, arc(&path)).unwrap();
            assert!((found.size - 40.0).abs() <= 1.0, "{shape:?} {node}: {found:?}");
        }
        // More than fits is what fits, which is where the size ends.
        let (s, path) = cut(&BOX, "filter.roundCorners", json!({"points": [[0, 2]], "radius": 900}));
        let found = earlier_round(s.font().unwrap(), &path, arc(&path)).unwrap();
        assert_eq!((found.size, found.largest), (150.0, Some(150.0)));
        // Another curve is no rounding.
        let (s, mut path) = cut(&BOX, "filter.roundCorners", json!({"points": [[0, 2]], "radius": 40}));
        let end = arc(&path);
        path.nodes[end - 1].x += 9.0;
        assert_eq!(earlier_round(s.font().unwrap(), &path, end), None);
    }

    #[test]
    fn an_open_corner_has_the_reach_of_its_sides() {
        for shape in [BOX, SLANTED] {
            let (s, path) = cut(&shape, "path.openCorner", json!({"points": [[0, 2]], "overlap": 30}));
            let found = earlier_open(s.font().unwrap(), &path, 2, 3).unwrap();
            assert!((found.size - 30.0).abs() <= 1.0 && found.node == 2, "{found:?}");
        }
        // Sides that go past the corner by different lengths were not cut so.
        let (s, path) = cut(&BOX, "path.openCorner", json!({"points": [[0, 2]], "overlap": [30, 60]}));
        assert_eq!(earlier_open(s.font().unwrap(), &path, 2, 3), None);
        // A plain side is no open corner.
        let (s, path) = cut(&BOX, "path.openCorner", json!({"points": [[0, 2]], "overlap": 30}));
        assert_eq!(earlier_open(s.font().unwrap(), &path, 0, 1), None);
    }

    #[test]
    fn a_size_ends_with_half_of_the_shorter_side() {
        let sharp = Path::new(true, BOX.iter().map(|(x, y)| Node::new(*x, *y, NodeKind::Line)).collect());
        assert!((largest_radius(&sharp, 2).unwrap() - 150.0).abs() < 1e-6);
        assert!((largest_ink_trap(&sharp, 2).unwrap() - 300.0 * 2.0_f64.sqrt()).abs() < 1e-6);
    }
}
