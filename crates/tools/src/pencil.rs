//! The Pencil tool (`B`): a freehand stroke becomes a path (`[[tool]] pencil`, `docs/spec/03a`
//! § 5).
//!
//! The stroke's samples are fitted with cubic curves, within one screen point unless the options bar says smoother or closer
//! ([`glyphcraft_geom::fit::fit_polyline`]), so the path follows the hand closely and has many
//! nodes. A stroke that ends where it began, within the hit tolerance, gives a closed path. On
//! release one `path.addPath` adds the path: one undo step.
//!
//! A stroke that begins on the end of an open path continues that path: the new piece is joined to it with
//! `path.connectNodes` in the same step. Let go on the path's other end it closes the path, on an end of another path it
//! joins the two.

use glyphcraft_geom::fit::MAX_FIT_POINTS;
use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_model::{Node, NodeKind};
use serde_json::{Value, json};

use crate::draw::params;
use crate::drawn::Drawn;
use crate::event::{Key, KeyEvent, PointerEvent, PointerKind};
use crate::geometry::{dist, finite};
use crate::hit::{Hit, HitResult, hit_test};
use crate::output::{Action, Invocation, Output, Overlay, OverlayKind};
use crate::selection::{Item, Selection};
use crate::stroked::{curved, drawn};
use crate::tool::{Context, Tool};

/// Samples nearer than this many screen points to the last one kept are skipped.
pub(crate) const MIN_SAMPLE: f64 = 1.5;
/// Most straight pieces the stroke is drawn with while it is being drawn.
const MAX_PREVIEW_LINES: usize = 2_000;
/// The sine of the largest angle between the two sides of a node that still counts as smooth
/// (1°).
const SMOOTH_SINE: f64 = 0.017_452_4;

/// The Pencil tool.
#[derive(Clone, Debug, Default)]
pub struct PencilTool {
    stroke: Option<Vec<Point>>,
    /// The end of an open path the stroke began on.
    from: Option<OpenEnd>,
    /// The line that was just finished, for the toolbox.
    drawn: Option<Drawn>,
}

/// An end of an open path.
#[derive(Clone, Copy, Debug)]
struct OpenEnd {
    shape: usize,
    node: usize,
    at: Point,
}

impl OpenEnd {
    /// The end that lies at `pos`, in a path that can be changed.
    fn at(cx: &Context<'_>, pos: Point) -> Option<Self> {
        let hit = hit_test(cx.scene, &cx.view, pos, cx.settings.hit_tolerance).filter(|h| !h.locked)?;
        let HitResult { hit: Hit::Node { shape, node }, .. } = hit else { return None };
        let at = cx.scene.path(shape)?.nodes.get(node)?.point();
        (cx.scene.is_open_end(shape, node) && cx.scene.shape_editable(shape)).then_some(Self { shape, node, at })
    }
}

/// The nodes of the first subpath of `path`, quadratic pieces raised to cubic ones. For a closed
/// path the end that repeats the start is dropped. On-curve nodes whose two sides leave in one
/// direction are smooth.
pub fn nodes_of(path: &BezPath, closed: bool) -> Vec<Node> {
    let mut nodes: Vec<Node> = Vec::new();
    let mut last = Point::ZERO;
    let node = |p: Point, kind: NodeKind| Node::new(p.x, p.y, kind);
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                if !nodes.is_empty() {
                    break;
                }
                nodes.push(node(p, NodeKind::Line));
                last = p;
            }
            PathEl::LineTo(p) => {
                nodes.push(node(p, NodeKind::Line));
                last = p;
            }
            PathEl::QuadTo(c, p) => {
                nodes.push(node(last + (c - last) * (2.0 / 3.0), NodeKind::OffCurve));
                nodes.push(node(p + (c - p) * (2.0 / 3.0), NodeKind::OffCurve));
                nodes.push(node(p, NodeKind::Curve));
                last = p;
            }
            PathEl::CurveTo(a, b, p) => {
                nodes.push(node(a, NodeKind::OffCurve));
                nodes.push(node(b, NodeKind::OffCurve));
                nodes.push(node(p, NodeKind::Curve));
                last = p;
            }
            PathEl::ClosePath => break,
        }
    }
    let repeats = closed && nodes.len() > 2 && nodes.first().zip(nodes.last()).is_some_and(|(f, l)| dist(f.point(), l.point()) < 1e-6);
    if repeats
        && let Some(kind) = nodes.pop().map(|n| n.kind)
        && let Some(first) = nodes.first_mut()
    {
        first.kind = kind;
    }
    let count = nodes.len();
    let around = |i: usize, back: bool| -> Option<Point> {
        let j = if back {
            match i.checked_sub(1) {
                Some(j) => j,
                None if closed => count.checked_sub(1)?,
                None => return None,
            }
        } else if i + 1 < count {
            i + 1
        } else if closed {
            0
        } else {
            return None;
        };
        nodes.get(j).map(Node::point)
    };
    let smooth: Vec<bool> = (0..count)
        .map(|i| {
            let (Some(n), Some(prev), Some(next)) = (nodes.get(i), around(i, true), around(i, false)) else { return false };
            let (a, b) = (n.point() - prev, next - n.point());
            let scale = a.hypot() * b.hypot();
            n.on_curve() && scale > 0.0 && a.dot(b) > 0.0 && a.cross(b).abs() <= SMOOTH_SINE * scale
        })
        .collect();
    for (n, s) in nodes.iter_mut().zip(smooth) {
        n.smooth = s;
    }
    nodes
}

/// A node as `path.addPath` takes it.
pub fn node_json(n: &Node) -> Value {
    let kind = match n.kind {
        NodeKind::Line => "line",
        NodeKind::Curve => "curve",
        NodeKind::QCurve => "qcurve",
        NodeKind::OffCurve => "offcurve",
    };
    if n.smooth { json!({"x": n.x, "y": n.y, "type": kind, "smooth": true}) } else { json!({"x": n.x, "y": n.y, "type": kind}) }
}

/// `stroke` without the positions nearer than `near` units to its two ends, which themselves stay. So close to an end the
/// hand's direction is chance, and a stroke's end would be cut askew by it.
pub(crate) fn ends_cleared(stroke: &[Point], near: f64) -> Vec<Point> {
    let (Some((&first, rest)), Some(&last)) = (stroke.split_first(), stroke.last()) else { return Vec::new() };
    let inner = rest.split_last().map_or(rest, |(_, inner)| inner);
    let from = inner.iter().position(|p| dist(*p, first) >= near).unwrap_or(inner.len());
    let to = inner.iter().rposition(|p| dist(*p, last) >= near).map_or(0, |i| i + 1);
    let mut out = vec![first];
    out.extend(inner.get(from..to).unwrap_or_default());
    if !rest.is_empty() {
        out.push(last);
    }
    out
}

impl PencilTool {
    /// What joins a finished stroke to the path it began on, or `None` when it is too short.
    fn join(cx: &Context<'_>, from: OpenEnd, mut stroke: Vec<Point>) -> Option<Output> {
        let path = cx.scene.path(from.shape)?;
        let count = path.nodes.len();
        let has = |kind: NodeKind| path.nodes.iter().any(|n| n.kind == kind);
        let quadratic = if has(NodeKind::QCurve) {
            Some(true)
        } else if has(NodeKind::Curve) {
            Some(false)
        } else {
            cx.settings.options.quadratic
        };
        let released = *stroke.last()?;
        // How many nodes a quadratic piece gets is the engine's, so its last one can't be named to join another path.
        let to = OpenEnd::at(cx, released)
            .filter(|to| (to.shape, to.node) != (from.shape, from.node) && (to.shape == from.shape || quadratic != Some(true)));
        if let (Some(to), Some(last)) = (to, stroke.last_mut()) {
            *last = to.at;
        }
        let nodes = Drawn::new(stroke, false, cx.view.units(1.0)).draw(cx.settings.options.smoothing)?;
        let list: Vec<Value> = nodes.iter().map(node_json).collect();
        let base = Selection::new().targets(cx.scene);
        let step = |command: &str, extra: Value| json!({"command": command, "params": params(&base, extra)});
        let new = cx.scene.layer.shapes.len();
        let mut piece = json!({"closed": false, "nodes": list});
        if let (Some(quadratic), Some(piece)) = (quadratic, piece.as_object_mut()) {
            piece.insert("curve".into(), json!(if quadratic { "quadratic" } else { "cubic" }));
        }
        let mut steps = vec![step("path.addPath", piece), step("path.connectNodes", json!({"points": [[from.shape, from.node], [new, 0]]}))];
        let mut shape = from.shape;
        match to {
            Some(to) if to.shape == from.shape => {
                steps.push(step("path.closeOpenPaths", json!({"shapes": [shape]})));
                steps.push(step("path.reverseContours", json!({"shapes": [shape], "holes": true})));
            }
            Some(to) => {
                // The new piece ends the path now, whichever end it was drawn from.
                let last = (count + nodes.len()).checked_sub(2)?;
                steps.push(step("path.connectNodes", json!({"points": [[shape, last], [to.shape, to.node]]})));
                shape = shape.min(to.shape);
            }
            // Joining at the first node turns the path round; this turns it back.
            None if from.node == 0 && count > 1 => steps.push(step("path.reverseContours", json!({"shapes": [shape]}))),
            None => {}
        }
        let mut out = Output::with(Action::Run { invocation: Invocation::new("command.batch", json!({"label": "Draw", "steps": steps})) });
        out.push(Action::Select { selection: Selection::from_items([Item::Shape(shape)]) });
        Some(out)
    }

    /// What adds the path of a finished stroke, or `None` when it is too short to make a path.
    fn finish(&mut self, cx: &Context<'_>, stroke: Vec<Point>) -> Option<Output> {
        let (first, last) = (*stroke.first()?, *stroke.last()?);
        let closed = stroke.len() > 3 && dist(cx.view.to_screen(first), cx.view.to_screen(last)) <= cx.settings.hit_tolerance;
        let mut line = Drawn::new(stroke, closed, cx.view.units(1.0));
        let nodes = line.draw(cx.settings.options.smoothing)?;
        self.drawn = Some(line);
        let list: Vec<Value> = nodes.iter().map(node_json).collect();
        let base = Selection::new().targets(cx.scene);
        let add = curved(Invocation::new("path.addPath", params(&base, json!({"closed": closed, "holes": closed, "nodes": list}))), &cx.settings);
        Some(drawn(add, &base, cx.scene.layer.shapes.len(), Some(cx.settings.options.pencil_stroke)))
    }
}

impl Tool for PencilTool {
    fn id(&self) -> &'static str {
        "pencil"
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        let far_enough = |stroke: &[Point]| {
            stroke.len() < MAX_FIT_POINTS && stroke.last().is_none_or(|q| dist(cx.view.to_screen(*q), cx.view.to_screen(ev.pos)) >= MIN_SAMPLE)
        };
        match ev.kind {
            PointerKind::Down => {
                self.from = OpenEnd::at(cx, ev.pos);
                self.stroke = Some(vec![self.from.map_or(ev.pos, |end| end.at)]);
                Output::handled()
            }
            PointerKind::Drag => match &mut self.stroke {
                Some(stroke) => {
                    if far_enough(stroke.as_slice()) {
                        stroke.push(ev.pos);
                    }
                    Output::handled()
                }
                None => Output::default(),
            },
            PointerKind::Up => {
                let Some(mut stroke) = self.stroke.take() else { return Output::default() };
                if stroke.len() < MAX_FIT_POINTS && stroke.last().is_none_or(|q| dist(*q, ev.pos) > 0.0) {
                    stroke.push(ev.pos);
                }
                let made = match self.from.take() {
                    Some(from) => Self::join(cx, from, stroke),
                    None => self.finish(cx, stroke),
                };
                made.unwrap_or_else(Output::handled)
            }
            PointerKind::Move | PointerKind::DoubleClick => Output::default(),
        }
    }

    fn key(&mut self, _cx: &Context<'_>, ev: &KeyEvent) -> Output {
        if ev.pressed && ev.key == Key::Escape && self.stroke.take().is_some() {
            return Output::handled();
        }
        Output::default()
    }

    fn cancel(&mut self) -> Output {
        self.stroke = None;
        Output::default()
    }

    fn busy(&self) -> bool {
        self.stroke.is_some()
    }

    fn take_drawn(&mut self) -> Option<Drawn> {
        self.drawn.take()
    }

    fn overlays(&self) -> Vec<Overlay> {
        let Some(stroke) = &self.stroke else { return Vec::new() };
        let stride = stroke.len() / MAX_PREVIEW_LINES + 1;
        let mut kept: Vec<Point> = stroke.iter().step_by(stride).copied().collect();
        if let Some(&last) = stroke.last()
            && kept.last() != Some(&last)
        {
            kept.push(last);
        }
        kept.windows(2)
            .filter_map(|w| match w {
                [a, b] => Some(Overlay::Line { kind: OverlayKind::DrawPreview, from: *a, to: *b }),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_hand_does_beside_an_end_gives_no_direction() {
        let at = |x: f64, y: f64| Point::new(x, y);
        let line = [at(0.0, 0.0), at(1.0, 0.0), at(5.0, 5.0), at(9.0, 9.0), at(11.0, 9.0), at(10.0, 10.0)];
        assert_eq!(ends_cleared(&line, 2.0), [at(0.0, 0.0), at(5.0, 5.0), at(10.0, 10.0)]);
        assert_eq!(ends_cleared(&line, 100.0), [at(0.0, 0.0), at(10.0, 10.0)]);
        assert_eq!(ends_cleared(&line[..1], 2.0), [at(0.0, 0.0)]);
        assert!(ends_cleared(&[], 2.0).is_empty());
    }
}
