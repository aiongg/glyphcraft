//! Stroked paths with widths of their own at nodes (the Thickness tool, `thickness` row) and between
//! them: the step between a model path and `glyphcraft_pathops::thickness`.
//!
//! A path without such widths is stroked by the uniform stroker; one with some by the variable
//! one, with the widths in the order of the path's on-curve points ([`glyphcraft_model::node_width`]).
//! The path is cut at its width points ([`glyphcraft_model::width_points`]), so that each is such a
//! point too.

use std::borrow::Cow;
use std::collections::HashMap;

use glyphcraft_geom::width_law::Span;
use glyphcraft_geom::{BezPath, CubicBez, Line, ParamCurve, PathEl, PathSeg, Point, QuadBez};
use glyphcraft_model::nib::{self, Nib};
use glyphcraft_model::stroke_scale::{path_pen, set_path_pen};
use glyphcraft_model::width_points::{self, Run, WidthPoint};
use glyphcraft_model::{Node, NodeKind, Path, node_width};
use glyphcraft_pathops::thickness::{Widths, stroke_outline_spans};
use glyphcraft_pathops::{StrokeSource, StrokeStyle, redraw_stroke, stroke_outline, stroke_outlines_compatible};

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
    let Knots { bez, widths, spans } = knots(path)?;
    let result = if widths.is_empty() { stroke_outline(&bez, style) } else { stroke_outline_spans(&bez, style, &widths, &spans) };
    result.map_err(|e| e.to_string())
}

/// `outline`, the [`stroke_path`] of `path`, drawn again with few nodes: across from those of the path and its width points,
/// at corners, and where an edge needs more.
pub fn redraw_path(outline: &[BezPath], path: &Path, style: &StrokeStyle) -> Result<Vec<BezPath>, String> {
    let Knots { bez, widths, spans } = knots(path)?;
    redraw_stroke(outline, &bez, style, &widths, &spans).map_err(|e| e.to_string())
}

/// The outline of the stroke of `path` as paths, when a component gave it a pen that a stroke's width and height cannot say
/// ([`path_pen`]): what a document gets in its place. `None` for every other path.
pub fn outline_of_pen(path: &Path) -> Result<Option<Vec<Path>>, String> {
    if path_pen(&path.info.attrs).is_none() {
        return Ok(None);
    }
    let Some(style) = stroke_style(&path.info.attrs)? else { return Ok(None) };
    let template = outline_template(path);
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

/// [`outline_of_pen`] of `paths`, one path as each of several layers draws it, called `labels` in a message: where one of them
/// needs its outline, each gets the outline of its stroke, with the same nodes. `None` where none does.
pub fn outlines_of_pen(paths: &[&Path], labels: &[&str]) -> Result<Option<Vec<Vec<Path>>>, String> {
    if paths.iter().all(|path| path_pen(&path.info.attrs).is_none()) {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(paths.len());
    let mut after = None;
    for ((contours, own), path) in strokes_alike(paths, labels)?.into_iter().zip(paths) {
        let turned = path.info.attrs.reverse_paths && own;
        if *after.get_or_insert(turned) != turned {
            return Err("only some of the layers reverse its outline".into());
        }
        let template = outline_template(path);
        out.push(contours.iter().filter_map(|c| if turned { path_of(&c.reverse_subpaths(), &template) } else { path_of(c, &template) }).collect());
    }
    Ok(Some(out))
}

/// `path` with the attributes of the outline of its stroke.
fn outline_template(path: &Path) -> Path {
    let mut template = path.clone();
    let attrs = &mut template.info.attrs;
    attrs.fill = false;
    (attrs.line_join, attrs.line_cap_start, attrs.line_cap_end, attrs.stroke_pos) = (None, None, None, None);
    if let Some(color) = attrs.stroke_color.take() {
        attrs.fill_color = Some(color);
    }
    template
}

/// The stroke of one path as each of several sources draws it (`paths`, called `labels` in a message), built together so that
/// the contours have the same points, each with whether the path has widths of its own.
pub(crate) fn strokes_alike(paths: &[&Path], labels: &[&str]) -> Result<Vec<(Vec<BezPath>, bool)>, String> {
    let mut beziers = Vec::with_capacity(paths.len());
    let mut styles = Vec::with_capacity(paths.len());
    let mut widths = Vec::with_capacity(paths.len());
    let mut spans = Vec::with_capacity(paths.len());
    for (path, Knots { bez, widths: knots, spans: over }) in paths.iter().zip(matched_knots(paths, labels)?) {
        // Reversing the path swaps the stroke's sides and caps. A path with widths of its own is
        // stroked before it is reversed, which changes only the direction of its outline.
        beziers.push(if path.info.attrs.reverse_paths && knots.is_empty() { bez.reverse_subpaths() } else { bez });
        styles.push(stroke_style(&path.info.attrs)?.ok_or("a source has no stroke")?);
        widths.push(knots);
        spans.push(over);
    }
    let sources: Vec<StrokeSource> = beziers
        .iter()
        .zip(&styles)
        .zip(widths.iter().zip(&spans))
        .map(|((path, style), (widths, spans))| StrokeSource { path, style: *style, widths, spans })
        .collect();
    let built = stroke_outlines_compatible(&sources).map_err(|e| e.to_string())?;
    Ok(built.into_iter().zip(widths.iter().map(|knots| !knots.is_empty())).collect())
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
    nib::set(&mut path.info.attrs, Nib::default());
    path.info.attrs.reverse_paths = false;
    set_path_pen(&mut path.info.attrs, None);
    path.info.tidy();
    Some(path)
}

/// A path as [`knots`] gives it.
#[derive(Clone, Debug)]
pub struct Knots {
    pub bez: BezPath,
    /// The widths at each on-curve point, as [`stroke_outline_spans`] takes them.
    pub widths: Vec<Option<Widths>>,
    /// How the stroke changes over the segment that ends at each on-curve point.
    pub spans: Vec<Option<Span>>,
}

/// [`knots`] of one path as each of several sources draws it, called `labels` in a message. Each has
/// as many points on a segment as the others, for a source without width points gets some that
/// change nothing.
///
/// The width points of a segment go with each other in their order. Where they do not cut the same curves of a segment of
/// several quadratic ones, a point of one source would go with the node between two curves in another. Every source is cut at
/// the places of the points of all of them there.
pub fn matched_knots(paths: &[&Path], labels: &[&str]) -> Result<Vec<Knots>, String> {
    let made = width_points::matched(paths).map_err(|unmatched| {
        let counts: Vec<String> = labels.iter().zip(&unmatched.counts).map(|(label, n)| format!("{label}: {n}")).collect();
        format!("the numbers of width points on the segment that ends at node {} differ ({})", unmatched.end, counts.join(", "))
    })?;
    let mut runs: Vec<Vec<Run>> = paths.iter().map(|p| width_points::runs(p)).collect();
    // A source without points on a segment is cut where the others have theirs and keeps its own stroke: points stored there
    // would start the smooth change anew at each.
    let paths: Vec<&Path> = made.as_ref().map_or_else(|| paths.to_vec(), |made| made.iter().collect());
    for (runs, path) in runs.iter_mut().zip(&paths) {
        for (run, filled) in runs.iter_mut().zip(width_points::runs(path)) {
            if run.points.is_empty() {
                let points = filled.points.iter().map(|p| run.unchanging(p.at)).collect();
                run.points = points;
            }
        }
    }
    cut_alike(&paths, &mut runs);
    paths.iter().zip(runs).map(|(path, runs)| knots_of(path, runs)).collect()
}

/// Gives the segments of `paths`, whose runs are `runs`, points at the places of all of them where their own would not cut the same
/// curves.
fn cut_alike(paths: &[&Path], runs: &mut [Vec<Run>]) {
    let count = runs.first().map_or(0, Vec::len);
    if runs.iter().any(|r| r.len() != count) || runs.iter().flatten().all(|run| run.points.is_empty()) {
        return;
    }
    // How many curves each segment has, by the node that ends it.
    let curves = |path: &&Path| -> HashMap<usize, usize> {
        let quadratic = |end: usize| path.nodes.get(end).is_some_and(|n| n.kind == NodeKind::QCurve);
        path.segments().iter().map(|s| (s.end, if quadratic(s.end) { s.handles.len().max(1) } else { 1 })).collect()
    };
    let curves: Vec<HashMap<usize, usize>> = paths.iter().map(curves).collect();
    for k in 0..count {
        let here: Vec<(&Run, usize)> =
            runs.iter().zip(&curves).filter_map(|(r, curves)| r.get(k).map(|run| (run, curves.get(&run.end).copied().unwrap_or(1)))).collect();
        let Some(&(_, pieces)) = here.first() else { continue };
        if pieces < 2 || here.iter().any(|(_, n)| *n != pieces) {
            continue;
        }
        // The curves that the points of a source cut, in order.
        let cuts = |run: &Run| -> Vec<usize> { (0..pieces).flat_map(|piece| cuts_of(run, (piece, pieces)).map(move |_| piece)).collect() };
        let mut all = here.iter().map(|(run, _)| cuts(run));
        let Some(first) = all.next() else { continue };
        if all.all(|other| other == first) {
            continue;
        }
        let mut places: Vec<f64> = here.iter().flat_map(|(run, _)| &run.points).map(|p| p.at).collect();
        places.sort_by(f64::total_cmp);
        places.dedup();
        for run in runs.iter_mut().filter_map(|r| r.get_mut(k)) {
            let points = places.iter().map(|&at| run.unchanging(at)).collect();
            run.points = points;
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
    knots_of(path, width_points::runs(path))
}

/// [`knots`] of `path` with the widths of `runs`, its own or others that change nothing.
fn knots_of(path: &Path, runs: Vec<Run>) -> Result<Knots, String> {
    let bez = path.to_bez()?;
    let plain = |bez| Knots { bez, widths: Vec::new(), spans: Vec::new() };
    let Some((width, position)) = node_width::path_stroke(path).filter(|_| node_width::has_any(path)) else {
        return Ok(plain(bez));
    };
    // What is the stroke's own is not stated.
    let usual = node_width::path_sides(width, position);
    let stated = |sides: Widths| (sides != usual).then_some(sides);
    let changes = |span: Option<Span>| span.filter(|s| !(s.is_plain()));
    let mut elements = bez.elements().iter().copied();
    let (Some(PathEl::MoveTo(start)), Some(first)) = (elements.next(), path.nodes.iter().position(Node::on_curve)) else {
        return Ok(plain(bez));
    };
    // The run that ends at the first node of a closed path, or leaves that of an open one.
    let at_first = runs.iter().find(|run| if path.closed { run.end == first } else { run.start == first });
    let mut out = BezPath::new();
    out.move_to(start);
    let mut widths = vec![at_first.and_then(|run| stated(run.ends[usize::from(path.closed)]))];
    let mut spans = vec![None];
    let mut last = start;
    let mut handles = 0usize;
    let mut runs = runs.into_iter();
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
        for piece in 0..count {
            let curve = if implied { Some(PathSeg::Line(Line::new(last, start))) } else { elements.next().and_then(|el| segment(last, el)) };
            let Some(curve) = curve else { break };
            let end = curve.end();
            // The place on the segment at `t` of this curve of it.
            let along = |t: f64| (piece as f64 + t) / count as f64;
            let mut from = 0.0;
            for (to, sides) in cuts_of(&run, (piece, count)) {
                out.push(curve.subsegment(from..to).as_path_el());
                widths.push(Some(sides));
                spans.push(changes(run.span(along(from), along(to))));
                from = to;
            }
            let span = changes(run.span(along(from), along(1.0)));
            if implied {
                // The close draws the rest, to the first point.
                if let Some(first) = spans.first_mut() {
                    *first = span;
                }
            } else {
                let rest = if from > 0.0 { curve.subsegment(from..1.0) } else { curve };
                // On the very end, whatever the arithmetic of the cut gave.
                match rest.as_path_el() {
                    PathEl::QuadTo(a, _) => out.quad_to(a, end),
                    PathEl::CurveTo(a, b, _) => out.curve_to(a, b, end),
                    _ => out.line_to(end),
                }
                widths.push(stated(run.sides_at(along(1.0))));
                spans.push(span);
            }
            last = end;
        }
    }
    if path.closed {
        out.close_path();
    }
    Ok(Knots { bez: out, widths, spans })
}

fn segment(from: Point, el: PathEl) -> Option<PathSeg> {
    match el {
        PathEl::LineTo(p) => Some(PathSeg::Line(Line::new(from, p))),
        PathEl::QuadTo(a, p) => Some(PathSeg::Quad(QuadBez::new(from, a, p))),
        PathEl::CurveTo(a, b, p) => Some(PathSeg::Cubic(CubicBez::new(from, a, b, p))),
        PathEl::MoveTo(_) | PathEl::ClosePath => None,
    }
}

/// Where the width points of `run` cut the piece `piece` of its `count`, as parameters of that curve, with the widths there.
fn cuts_of(run: &Run, (piece, count): (usize, usize)) -> impl Iterator<Item = (f64, Widths)> {
    let place = move |point: &WidthPoint| point.at * count as f64 - piece as f64;
    let first = run.points.partition_point(|point| place(point) <= 0.0);
    let mut from = 0.0;
    run.points.iter().skip(first).map(move |point| (place(point), point.sides)).take_while(|(to, _)| *to < 1.0 - AT_END).filter(move |(to, _)| {
        let apart = *to > from + AT_END;
        if apart {
            from = *to;
        }
        apart
    })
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
        path.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        node_width::set(&mut path.nodes[1], Some([3.0, 4.0])).unwrap();
        node_width::set(&mut path.nodes[2], Some([5.0, 6.0])).unwrap();
        let Knots { bez, widths: knots, .. } = knots(&path).unwrap();
        assert_eq!(bez, path.to_bez().unwrap());
        let on_curves = bez.elements().iter().filter(|e| !matches!(e, PathEl::ClosePath)).count();
        assert_eq!(knots.len(), on_curves);
        // Round a closed path the width goes on from node 2 to node 1, over the nodes without their own.
        assert_eq!(knots.iter().flatten().count(), on_curves);
        assert_eq!(knots.get(1).copied().flatten(), Some([3.0, 4.0]));
        assert_eq!(knots.get(2).copied().flatten(), Some([5.0, 6.0]));
    }

    #[test]
    fn a_path_is_cut_at_its_width_points() {
        let points = |list: &[(f64, f64)]| -> Vec<WidthPoint> { list.iter().map(|&(at, w)| WidthPoint::new(at, [w, 2.0 * w])).collect() };
        // The closing line of a square, which has no element of its own.
        let mut path = Path::rect(0.0, 0.0, 100.0, 100.0);
        path.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        width_points::set(&mut path.nodes[0], &points(&[(0.25, 5.0), (0.5, 7.0)])).unwrap();
        let Knots { bez, widths, .. } = knots(&path).unwrap();
        let ends = |bez: &BezPath| -> Vec<(f64, f64)> { bez.elements().iter().filter_map(PathEl::end_point).map(|p| (p.x, p.y)).collect() };
        assert_eq!(ends(&bez), [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0), (0.0, 75.0), (0.0, 50.0)]);
        assert_eq!(widths.get(4..), Some([Some([5.0, 10.0]), Some([7.0, 14.0])].as_slice()));
        // The nodes have no widths of their own: from the second point round to the first the width goes back over them.
        let nodes: Vec<f64> = widths.iter().take(4).map(|w| w.unwrap()[0]).collect();
        assert!(nodes.iter().all(|w| *w > 5.0 && *w < 7.0) && nodes.iter().zip(nodes.iter().skip(1)).all(|(a, b)| a > b), "{nodes:?}");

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
        let Knots { bez, widths, .. } = knots(&path).unwrap();
        assert_eq!(ends(&bez), [(0.0, 0.0), (25.0, 75.0), (100.0, 100.0), (175.0, 75.0), (200.0, 0.0)]);
        assert_eq!((widths.len(), widths[0], widths[4]), (5, None, None));
        let got = widths[1..4].iter().map(|w| w.unwrap());
        assert!(got.zip([30.0, 20.0, 10.0]).all(|(w, want)| (w[0] - want).abs() < 1e-6 && (w[1] - 2.0 * want).abs() < 1e-6), "{widths:?}");
        width_points::set(&mut path.nodes[3], &points(&[(0.5, 30.0)])).unwrap();
        let Knots { bez, widths, .. } = knots(&path).unwrap();
        assert_eq!((bez, widths), (path.to_bez().unwrap(), vec![None, Some([30.0, 60.0]), None]));
    }

    /// The points of two sources on different curves of one segment, or on the node between them in one: both are cut at the
    /// places of both, so that the node between the curves goes with itself.
    #[test]
    fn sources_are_cut_at_the_same_places_of_a_quadratic_segment() {
        let path = |points: &[(f64, f64)]| {
            let node = |x, y, kind| Node::new(x, y, kind);
            let nodes = vec![
                node(0.0, 0.0, NodeKind::Line),
                node(0.0, 100.0, NodeKind::OffCurve),
                node(200.0, 100.0, NodeKind::OffCurve),
                node(200.0, 0.0, NodeKind::QCurve),
            ];
            let mut path = Path::new(false, nodes);
            path.info.attrs.stroke_width = Some(Dimension::Number(20.0));
            let points: Vec<WidthPoint> = points.iter().map(|&(at, w)| WidthPoint::new(at, [w, w])).collect();
            width_points::set(&mut path.nodes[3], &points).unwrap();
            path
        };
        let sources = |a: &[(f64, f64)], b: &[(f64, f64)]| {
            let (a, b) = (path(a), path(b));
            let knots = matched_knots(&[&a, &b], &["Regular", "Bold"]).unwrap();
            assert_eq!(strokes_alike(&[&a, &b], &["Regular", "Bold"]).unwrap().len(), 2);
            knots
        };
        let near = |widths: &[Option<Widths>], want: &[f64]| {
            assert_eq!(widths.len(), want.len() + 2, "{widths:?}");
            assert!(widths.iter().flatten().zip(want).all(|(w, want)| (w[0] - want).abs() < 1e-9), "{widths:?} against {want:?}");
        };
        // The width `u` of the way from `a` to `b`.
        let mix = |a: f64, b: f64, u: f64| a + (b - a) * glyphcraft_geom::width_law::eased(u, [1.0, 1.0]);
        // On the node between the curves in one source.
        let knots = sources(&[(0.5, 30.0)], &[(0.4, 50.0)]);
        near(&knots[0].widths, &[mix(10.0, 30.0, 0.8), 30.0]);
        near(&knots[1].widths, &[50.0, mix(50.0, 10.0, 0.1 / 0.6)]);
        // On different curves.
        let knots = sources(&[(0.4, 50.0)], &[(0.6, 30.0)]);
        near(&knots[0].widths, &[50.0, mix(50.0, 10.0, 0.1 / 0.6), mix(50.0, 10.0, 0.2 / 0.6)]);
        near(&knots[1].widths, &[mix(10.0, 30.0, 0.4 / 0.6), mix(10.0, 30.0, 0.5 / 0.6), 30.0]);
        for Knots { bez, .. } in &knots {
            assert_eq!(bez.elements().iter().filter_map(PathEl::end_point).nth(2), Some(Point::new(100.0, 100.0)));
        }
        // On the same curve they go with each other, each at its own place.
        let knots = sources(&[(0.2, 50.0)], &[(0.3, 30.0)]);
        near(&knots[0].widths, &[50.0, mix(50.0, 10.0, 0.3 / 0.8)]);
        near(&knots[1].widths, &[30.0, mix(30.0, 10.0, 0.2 / 0.7)]);
    }

    /// Cut where another source has a width point, a stroke is the one it was: the change goes on over the cut.
    #[test]
    fn a_source_without_width_points_keeps_its_stroke() {
        let mut plain = Path::new(false, vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(100.0, 0.0, NodeKind::Line)]);
        plain.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        node_width::set(&mut plain.nodes[1], Some([30.0, 30.0])).unwrap();
        let mut other = plain.clone();
        width_points::set(&mut other.nodes[1], &[WidthPoint::new(0.5, [40.0, 40.0])]).unwrap();
        let alone = knots(&plain).unwrap().spans[1].unwrap();
        let cut = &matched_knots(&[&plain, &other], &["Regular", "Bold"]).unwrap()[0];
        assert_eq!(cut.spans.len(), 3);
        for (span, from) in [(1, 0.0), (2, 0.5)] {
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let (got, want) = (cut.spans[span].unwrap().at(t).sides[0], alone.at(from + t / 2.0).sides[0]);
                assert!((got - want).abs() < 1e-9, "span {span} at {t}: {got} against {want}");
            }
        }
    }

    #[test]
    fn a_path_with_node_widths_is_stroked_by_them() {
        let mut path = Path::new(false, vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(100.0, 0.0, NodeKind::Line)]);
        path.info.attrs.stroke_width = Some(Dimension::Number(20.0));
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
