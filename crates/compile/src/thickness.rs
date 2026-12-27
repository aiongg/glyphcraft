//! Stroked paths whose nodes carry their own widths (the Thickness tool, `thickness` row): the
//! step between a model path and `glyphcraft_pathops::thickness`.
//!
//! A path where no node has its own width is stroked by the uniform stroker, as before; one
//! where some node has is stroked by the variable one, with the nodes' widths in the order of
//! the path's on-curve points ([`glyphcraft_model::node_width`]).

use std::borrow::Cow;

use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_model::stroke_scale::{path_pen, set_path_pen};
use glyphcraft_model::{Node, NodeKind, Path, node_width};
use glyphcraft_pathops::thickness::{Widths, stroke_outline_widths};
use glyphcraft_pathops::{StrokeStyle, redraw_stroke, stroke_outline};

use crate::drawing::stroke_style;

/// The outline and stroke a path adds to a layer's composite: a path with per-node widths comes
/// back already stroked, with no stroke left to apply; any other path as it is, with `stroke`.
pub fn path_shape(path: &Path, stroke: Option<StrokeStyle>) -> Result<(Vec<BezPath>, Option<StrokeStyle>), String> {
    match stroke {
        Some(style) if node_width::has_any(path) => Ok((stroke_path(path, &style)?, None)),
        _ => Ok((vec![path.to_bez()?], stroke)),
    }
}

/// The stroke outline of `path` drawn with `style` and the nodes' own widths.
pub fn stroke_path(path: &Path, style: &StrokeStyle) -> Result<Vec<BezPath>, String> {
    let bez = path.to_bez()?;
    let result = if node_width::has_any(path) { stroke_outline_widths(&bez, style, &knot_widths(path)) } else { stroke_outline(&bez, style) };
    result.map_err(|e| e.to_string())
}

/// `outline`, the [`stroke_path`] of `path`, drawn again with few nodes: across from those of the path, at corners, and
/// where an edge needs more.
pub fn redraw_path(outline: &[BezPath], path: &Path, style: &StrokeStyle) -> Result<Vec<BezPath>, String> {
    let widths = if node_width::has_any(path) { knot_widths(path) } else { Vec::new() };
    redraw_stroke(outline, &path.to_bez()?, style, &widths).map_err(|e| e.to_string())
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
    // As in a build: a path is reversed before it is stroked, one with node widths after it.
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

/// The nodes' own widths in the order `Path::to_bez` emits on-curve points: the first on-curve
/// node, then every later one, wrapping round a closed path. The points a run of quadratic
/// off-curve nodes implies between them have none, and a closed path's final return to its
/// first node takes that node's.
pub fn knot_widths(path: &Path) -> Vec<Option<Widths>> {
    let nodes = &path.nodes;
    let Some(first) = nodes.iter().position(Node::on_curve) else { return Vec::new() };
    let count = nodes.len();
    let mut out = vec![nodes.get(first).and_then(node_width::get)];
    let steps = if path.closed { count } else { count.saturating_sub(first + 1) };
    let mut pending = 0usize;
    for step in 1..=steps {
        let i = (first + step) % count;
        let Some(node) = nodes.get(i) else { continue };
        match node.kind {
            NodeKind::OffCurve => pending += 1,
            // The closing line back to the start is implied by the close.
            NodeKind::Line if path.closed && step == steps => {}
            NodeKind::Line | NodeKind::Curve => {
                out.push(node_width::get(node));
                pending = 0;
            }
            NodeKind::QCurve => {
                out.extend(std::iter::repeat_n(None, pending.saturating_sub(1)));
                out.push(node_width::get(node));
                pending = 0;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use glyphcraft_geom::Shape as _;
    use glyphcraft_model::Node;

    use super::*;

    #[test]
    fn widths_follow_the_on_curve_order_of_the_path() {
        let mut path = Path::rect(0.0, 0.0, 100.0, 100.0);
        node_width::set(&mut path.nodes[2], Some([5.0, 6.0])).unwrap();
        let knots = knot_widths(&path);
        let on_curves = path.to_bez().unwrap().elements().iter().filter(|e| !matches!(e, glyphcraft_geom::PathEl::ClosePath)).count();
        assert_eq!(knots.len(), on_curves);
        assert_eq!(knots.iter().flatten().count(), 1);
        assert_eq!(knots.get(2).copied().flatten(), Some([5.0, 6.0]));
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
