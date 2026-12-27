//! Stroked paths with widths of their own at nodes (the Thickness tool, `thickness` row) and between
//! them: the step between a model path and `glyphcraft_pathops::thickness`.
//!
//! A path without such widths is stroked by the uniform stroker; one with some by the variable
//! one, with the widths in the order of the path's on-curve points ([`glyphcraft_model::node_width`]).
//! The path is cut at its width points ([`glyphcraft_model::width_points`]), so that each is such a
//! point too.

use std::borrow::Cow;

use glyphcraft_geom::{BezPath, CubicBez, Line, ParamCurve, PathEl, PathSeg, Point, QuadBez};
use glyphcraft_model::stroke_scale::{path_pen, set_path_pen};
use glyphcraft_model::width_points::{self, Run};
use glyphcraft_model::{Node, NodeKind, Path, node_width};
use glyphcraft_pathops::thickness::{Widths, stroke_outline_widths};
use glyphcraft_pathops::{StrokeStyle, redraw_stroke, stroke_outline};

use crate::drawing::stroke_style;

/// A point closer than this to the end of a curve, in the curve's parameter, is that end.
const AT_END: f64 = 1e-9;

/// The outline and stroke a path adds to a layer's composite: a path with widths of its own comes
/// back already stroked, with no stroke left to apply; any other path as it is, with `stroke`.
pub fn path_shape(path: &Path, stroke: Option<StrokeStyle>) -> Result<(Vec<BezPath>, Option<StrokeStyle>), String> {
    match stroke {
        Some(style) if node_width::has_any(path) => Ok((stroke_path(path, &style)?, None)),
        _ => Ok((vec![path.to_bez()?], stroke)),
    }
}

/// The stroke outline of `path` drawn with `style` and the path's own widths.
pub fn stroke_path(path: &Path, style: &StrokeStyle) -> Result<Vec<BezPath>, String> {
    let (bez, widths) = knots(path)?;
    let result = if widths.is_empty() { stroke_outline(&bez, style) } else { stroke_outline_widths(&bez, style, &widths) };
    result.map_err(|e| e.to_string())
}

/// `outline`, the [`stroke_path`] of `path`, drawn again with few nodes: across from those of the path and its width points,
/// at corners, and where an edge needs more.
pub fn redraw_path(outline: &[BezPath], path: &Path, style: &StrokeStyle) -> Result<Vec<BezPath>, String> {
    let (bez, widths) = knots(path)?;
    redraw_stroke(outline, &bez, style, &widths).map_err(|e| e.to_string())
}

/// The outline of the stroke of `path` as paths, when a component gave it a pen that a stroke's width and height cannot say
/// ([`path_pen`]): what a document gets in its place. `None` for every other path.
pub fn outline_of_pen(path: &Path) -> Result<Option<Vec<Path>>, String> {
    if path_pen(&path.info.attrs).is_none() {
        return Ok(None);
    }
    let Some(style) = stroke_style(&path.info.attrs)? else { return Ok(None) };
    let mut template = path.clone();
    let attrs = &mut template.info.attrs;
    attrs.fill = false;
    (attrs.line_join, attrs.line_cap_start, attrs.line_cap_end, attrs.stroke_pos) = (None, None, None, None);
    if let Some(color) = attrs.stroke_color.take() {
        attrs.fill_color = Some(color);
    }
    // As in a build: a path is reversed before it is stroked, one with widths of its own after it.
    let (mut path, after) = (Cow::Borrowed(path), path.info.attrs.reverse_paths && node_width::has_any(path));
    if path.info.attrs.reverse_paths && !after {
        path.to_mut().reverse();
    }
    let outline = redraw_path(&stroke_path(&path, &style)?, &path, &style)?;
    let mut paths = Vec::with_capacity(outline.len());
    for contour in &outline {
        // [`path_of`] reads the last segment as the one that returns to the start.
        let mut contour: Vec<PathEl> = contour.elements().iter().copied().filter(|el| *el != PathEl::ClosePath).collect();
        let (start, end) = (contour.first().and_then(PathEl::end_point), contour.last().and_then(PathEl::end_point));
        if let Some(start) = start.filter(|_| start != end) {
            contour.push(PathEl::LineTo(start));
        }
        contour.push(PathEl::ClosePath);
        let contour = BezPath::from_vec(contour);
        paths.extend(path_of(&if after { contour.reverse_subpaths() } else { contour }, &template));
    }
    Ok(Some(paths))
}

/// The closed contour `contour`, whose last segment returns to its start, as a path with
/// `template`'s attributes and no stroke. Every point is kept, however close to its neighbours,
/// so sources with the same segments get the same nodes. `None` for a contour without segments.
pub(crate) fn path_of(contour: &BezPath, template: &Path) -> Option<Path> {
    let node = |p: Point, kind| Node::new(p.x, p.y, kind);
    let mut nodes = Vec::new();
    for el in contour.elements() {
        match *el {
            PathEl::MoveTo(_) | PathEl::ClosePath => {}
            PathEl::LineTo(p) => nodes.push(node(p, NodeKind::Line)),
            PathEl::QuadTo(a, p) => nodes.extend([node(a, NodeKind::OffCurve), node(p, NodeKind::QCurve)]),
            PathEl::CurveTo(a, b, p) => nodes.extend([node(a, NodeKind::OffCurve), node(b, NodeKind::OffCurve), node(p, NodeKind::Curve)]),
        }
    }
    // A closed path's first node ends the segment that wraps round from its last nodes.
    let end = nodes.pop()?;
    nodes.insert(0, end);
    let mut path = Path::new(true, nodes);
    path.info = template.info.clone();
    path.info.attrs.stroke_width = None;
    path.info.attrs.stroke_height = None;
    path.info.attrs.reverse_paths = false;
    set_path_pen(&mut path.info.attrs, None);
    path.info.tidy();
    Some(path)
}

/// A path as [`knots`] gives it.
pub type Knots = (BezPath, Vec<Option<Widths>>);

/// [`knots`] of one path as each of several sources draws it, called `labels` in a message. Each has
/// as many points on a segment as the others, for a source without width points gets some that
/// change nothing.
pub fn matched_knots(paths: &[&Path], labels: &[&str]) -> Result<Vec<Knots>, String> {
    match width_points::matched(paths) {
        Ok(Some(made)) => made.iter().map(knots).collect(),
        Ok(None) => paths.iter().map(|p| knots(p)).collect(),
        Err(unmatched) => {
            let counts: Vec<String> = labels.iter().zip(&unmatched.counts).map(|(label, n)| format!("{label}: {n}")).collect();
            Err(format!("the numbers of width points on the segment that ends at node {} differ ({})", unmatched.end, counts.join(", ")))
        }
    }
}

/// `path` as [`Path::to_bez`] gives it, cut at its width points, and its own widths at each on-curve
/// point in that order: the first on-curve node, then every later one, wrapping round a closed
/// path, whose final return to its first node takes that node's. Between two nodes one of which has
/// widths, or that have width points between them, each point has the widths of its place, also the
/// ones a run of quadratic off-curve nodes implies. `None` is the stroke's own width, and no list
/// stands for that everywhere.
pub fn knots(path: &Path) -> Result<Knots, String> {
    let bez = path.to_bez()?;
    if !node_width::has_any(path) {
        return Ok((bez, Vec::new()));
    }
    let own = |i: usize| path.nodes.get(i).and_then(node_width::get);
    let mut elements = bez.elements().iter().copied();
    let (Some(PathEl::MoveTo(start)), Some(first)) = (elements.next(), path.nodes.iter().position(Node::on_curve)) else {
        return Ok((bez, Vec::new()));
    };
    let mut out = BezPath::new();
    out.move_to(start);
    let mut widths = vec![own(first)];
    let mut last = start;
    let mut handles = 0usize;
    let mut runs = width_points::runs(path).into_iter();
    // A closed path's first run is the segment that ends at the start node, which `to_bez` draws last.
    let closing = if path.closed { runs.next() } else { None };
    let mut runs = runs.chain(closing).peekable();
    for i in path.indices_from_start().skip(1).chain(path.closed.then_some(first)) {
        let Some(node) = path.nodes.get(i) else { continue };
        if !node.on_curve() {
            handles += 1;
            continue;
        }
        let count = if node.kind == NodeKind::QCurve { handles.max(1) } else { 1 };
        handles = 0;
        let Some(run) = runs.next() else { break };
        // The closing line back to the start is implied by the close.
        let implied = node.kind == NodeKind::Line && path.closed && runs.peek().is_none();
        let varies = own(run.start).is_some() || own(run.end).is_some() || !run.points.is_empty();
        for piece in 0..count {
            let curve = if implied { Some(PathSeg::Line(Line::new(last, start))) } else { elements.next().and_then(|el| segment(last, el)) };
            let Some(curve) = curve else { break };
            let end = curve.end();
            let from = cut_curve(&curve, &run, (piece, count), &mut out, &mut widths);
            if !implied {
                let rest = if from > 0.0 { curve.subsegment(from..1.0) } else { curve };
                // On the very end, whatever the arithmetic of the cut gave.
                match rest.as_path_el() {
                    PathEl::QuadTo(a, _) => out.quad_to(a, end),
                    PathEl::CurveTo(a, b, _) => out.curve_to(a, b, end),
                    _ => out.line_to(end),
                }
                let at = (piece + 1) as f64 / count as f64;
                widths.push(if piece + 1 == count { own(run.end) } else { varies.then(|| run.sides_at(at)) });
            }
            last = end;
        }
    }
    if path.closed {
        out.close_path();
    }
    Ok((out, widths))
}

fn segment(from: Point, el: PathEl) -> Option<PathSeg> {
    match el {
        PathEl::LineTo(p) => Some(PathSeg::Line(Line::new(from, p))),
        PathEl::QuadTo(a, p) => Some(PathSeg::Quad(QuadBez::new(from, a, p))),
        PathEl::CurveTo(a, b, p) => Some(PathSeg::Cubic(CubicBez::new(from, a, b, p))),
        PathEl::MoveTo(_) | PathEl::ClosePath => None,
    }
}

/// Adds `curve`, the piece `piece` of the `count` that `run` has, up to its last width point.
/// Returns the parameter of that one on the curve, 0 without any.
fn cut_curve(curve: &PathSeg, run: &Run, (piece, count): (usize, usize), out: &mut BezPath, widths: &mut Vec<Option<Widths>>) -> f64 {
    let mut from = 0.0;
    for point in &run.points {
        let to = point.at * count as f64 - piece as f64;
        if to > from + AT_END && to < 1.0 - AT_END {
            out.push(curve.subsegment(from..to).as_path_el());
            widths.push(Some(point.sides));
            from = to;
        }
    }
    from
}

#[cfg(test)]
mod tests {
    use glyphcraft_geom::Shape as _;
    use glyphcraft_model::Dimension;
    use glyphcraft_model::width_points::WidthPoint;

    use super::*;

    #[test]
    fn widths_follow_the_on_curve_order_of_the_path() {
        let mut path = Path::rect(0.0, 0.0, 100.0, 100.0);
        node_width::set(&mut path.nodes[2], Some([5.0, 6.0])).unwrap();
        let (bez, knots) = knots(&path).unwrap();
        assert_eq!(bez, path.to_bez().unwrap());
        let on_curves = bez.elements().iter().filter(|e| !matches!(e, PathEl::ClosePath)).count();
        assert_eq!(knots.len(), on_curves);
        assert_eq!(knots.iter().flatten().count(), 1);
        assert_eq!(knots.get(2).copied().flatten(), Some([5.0, 6.0]));
    }

    #[test]
    fn a_path_is_cut_at_its_width_points() {
        let points = |list: &[(f64, f64)]| -> Vec<WidthPoint> { list.iter().map(|&(at, w)| WidthPoint { at, sides: [w, 2.0 * w] }).collect() };
        // The closing line of a square, which has no element of its own.
        let mut path = Path::rect(0.0, 0.0, 100.0, 100.0);
        path.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        width_points::set(&mut path.nodes[0], &points(&[(0.25, 5.0), (0.5, 7.0)])).unwrap();
        let (bez, widths) = knots(&path).unwrap();
        let ends = |bez: &BezPath| -> Vec<(f64, f64)> { bez.elements().iter().filter_map(PathEl::end_point).map(|p| (p.x, p.y)).collect() };
        assert_eq!(ends(&bez), [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0), (0.0, 75.0), (0.0, 50.0)]);
        assert_eq!(widths, [None, None, None, None, Some([5.0, 10.0]), Some([7.0, 14.0])]);

        // Two quadratic curves of one segment, with a point in each; then one on the implied node between them.
        let node = |x, y, kind| Node::new(x, y, kind);
        let nodes = vec![
            node(0.0, 0.0, NodeKind::Line),
            node(0.0, 100.0, NodeKind::OffCurve),
            node(200.0, 100.0, NodeKind::OffCurve),
            node(200.0, 0.0, NodeKind::QCurve),
        ];
        let mut path = Path::new(false, nodes);
        path.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        width_points::set(&mut path.nodes[3], &points(&[(0.25, 30.0), (0.75, 10.0)])).unwrap();
        let (bez, widths) = knots(&path).unwrap();
        assert_eq!(ends(&bez), [(0.0, 0.0), (25.0, 75.0), (100.0, 100.0), (175.0, 75.0), (200.0, 0.0)]);
        assert_eq!(widths, [None, Some([30.0, 60.0]), Some([20.0, 40.0]), Some([10.0, 20.0]), None]);
        width_points::set(&mut path.nodes[3], &points(&[(0.5, 30.0)])).unwrap();
        let (bez, widths) = knots(&path).unwrap();
        assert_eq!((bez, widths), (path.to_bez().unwrap(), vec![None, Some([30.0, 60.0]), None]));
    }

    #[test]
    fn a_path_with_node_widths_is_stroked_by_them() {
        let mut path = Path::new(false, vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(100.0, 0.0, NodeKind::Line)]);
        let style = StrokeStyle::new(20.0);
        let (plain, kept) = path_shape(&path, Some(style)).unwrap();
        assert_eq!((plain.len(), kept), (1, Some(style)), "without node widths the stroke is applied later, as before");
        node_width::set(&mut path.nodes[1], Some([30.0, 0.0])).unwrap();
        let (outline, kept) = path_shape(&path, Some(style)).unwrap();
        assert_eq!(kept, None);
        let b = outline.iter().map(|p| p.bounding_box()).reduce(|a, b| a.union(b)).unwrap();
        assert!((b.y1 - 30.0).abs() < 1e-6 && (b.y0 + 10.0).abs() < 1e-6, "{b:?}");
    }
}
