//! Part of `cmd::stroke`: what more than one area uses of it.

pub use glyphcraft_compile::components_opt::{CornerCache, OpenCorners};
pub use glyphcraft_compile::drawing::{
    CAP_AXIS_KEY, MASK_MODE_KEY, cap_axis, drawn_outline, drawn_shapes, format_version, layer_outline, mask_mode, outward, shapes_outline,
    shown_layer_outline, shown_outline, stroke_style,
};

use glyphcraft_geom::{BezPath, Point, Vec2, round_point};
use glyphcraft_model::nib::{self, Nib};
use glyphcraft_model::{Family, Node, NodeKind, Path, ShapeAttrs};
use glyphcraft_pathops::{PathOpError, QUADRATIC_TOLERANCE, SMOOTH_MAX_DEGREES, contours_from_bez, make_quadratic};

/// Removes every stroke attribute: sizes, position, caps, join, fill, nib and the forced cap axis.
pub fn clear_stroke(attrs: &mut ShapeAttrs) {
    attrs.stroke_width = None;
    attrs.stroke_height = None;
    attrs.stroke_pos = None;
    attrs.line_cap_start = None;
    attrs.line_cap_end = None;
    attrs.line_join = None;
    attrs.fill = false;
    attrs.extra.remove(Family::Native, CAP_AXIS_KEY);
    nib::set(attrs, Nib::default());
}

/// [`clear_stroke`] of a stroke that became an outline: where only the stroke was painted, its color is that of the outline.
pub fn clear_expanded(attrs: &mut ShapeAttrs) {
    if !attrs.fill
        && let Some(color) = attrs.stroke_color.take()
    {
        attrs.fill_color = Some(color);
        attrs.gradient = None;
    }
    clear_stroke(attrs);
}

fn node_kind(k: glyphcraft_pathops::NodeKind) -> NodeKind {
    match k {
        glyphcraft_pathops::NodeKind::Line => NodeKind::Line,
        glyphcraft_pathops::NodeKind::Curve => NodeKind::Curve,
        glyphcraft_pathops::NodeKind::QCurve => NodeKind::QCurve,
        glyphcraft_pathops::NodeKind::OffCurve => NodeKind::OffCurve,
    }
}

/// Stroke outlines as model paths with `template`'s attributes minus the stroke, in its color, their cubics
/// rewritten as quadratic splines when `quadratic`. Points are rounded to `grid`; a line node
/// that lands on the node before it goes, and so does a contour left with fewer than three nodes.
pub fn to_paths(outline: &[BezPath], template: &Path, grid: f64, quadratic: bool) -> std::result::Result<Vec<Path>, PathOpError> {
    let mut info = template.info.clone();
    clear_expanded(&mut info.attrs);
    info.tidy();
    let mut contours: Vec<_> = outline.iter().flat_map(contours_from_bez).collect();
    if quadratic {
        contours = make_quadratic(contours, QUADRATIC_TOLERANCE, 0.0)?;
    }
    let mut out = Vec::new();
    for contour in contours {
        let mut nodes: Vec<Node> = Vec::with_capacity(contour.nodes.len());
        for n in &contour.nodes {
            let at = round_point(n.point, grid);
            let node = Node::new(at.x, at.y, node_kind(n.kind));
            let repeats = node.kind == NodeKind::Line && nodes.last().is_some_and(|prev| prev.on_curve() && prev.point() == at);
            if !repeats {
                nodes.push(node);
            }
        }
        if contour.closed
            && nodes.len() > 1
            && nodes.last().is_some_and(|l| l.kind == NodeKind::Line)
            && nodes.first().is_some_and(|f| f.on_curve() && Some(f.point()) == nodes.last().map(Node::point))
        {
            nodes.pop();
        }
        if nodes.len() < 3 {
            continue;
        }
        mark_smooth(&mut nodes, contour.closed);
        let mut path = Path::new(contour.closed, nodes);
        path.info = info.clone();
        out.push(path);
    }
    Ok(out)
}

/// Marks on-curve nodes smooth where a handle leaves them in the direction the path arrives in
/// (within the Tidy up Paths angle).
pub fn mark_smooth(nodes: &mut [Node], closed: bool) {
    let count = nodes.len();
    let points: Vec<(Point, bool)> = nodes.iter().map(|n| (n.point(), n.on_curve())).collect();
    let at = |i: usize| points.get(i).copied();
    for (i, node) in nodes.iter_mut().enumerate() {
        if !node.on_curve() || (!closed && (i == 0 || i + 1 == count)) {
            continue;
        }
        let (Some((prev, prev_on)), Some((next, next_on))) = (at((i + count - 1) % count), at((i + 1) % count)) else { continue };
        if prev_on && next_on {
            continue;
        }
        let here = node.point();
        let (a, b): (Vec2, Vec2) = (here - prev, next - here);
        let (la, lb) = (a.hypot(), b.hypot());
        if la <= 0.0 || lb <= 0.0 {
            continue;
        }
        let angle = a.cross(b).atan2(a.dot(b)).abs().to_degrees();
        node.smooth = angle <= SMOOTH_MAX_DEGREES;
    }
}
