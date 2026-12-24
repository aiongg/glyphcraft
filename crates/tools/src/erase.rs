//! The Erase tool (`E`, sharing its toolbar button with Knife): its pointer is a circle or a square in font units
//! ([`crate::ToolOptions::eraser`]), and it deletes the nodes it touches (`docs/spec/03a-edit-view-drawing.md` § 12).
//!
//! | Gesture | Runs |
//! |---|---|
//! | click, or drag over nodes | one `edit.delete` on the nodes the eraser touched, on release: a closed path stays closed and its segments are refitted |
//! | `Alt`+click a segment or one of its handles | `path.deleteAndBreak` on that segment |
//!
//! The eraser looks different where a click takes something out. Locked glyphs, paths and points, and paths outside the
//! path focus, are left alone.

use std::collections::BTreeSet;
use std::f64::consts::TAU;

use glyphcraft_geom::Point;
use serde_json::{Value, json};

use crate::event::{Key, KeyEvent, PointerEvent, PointerKind};
use crate::geometry::{dist, finite};
use crate::hit::{Hit, hit_test};
use crate::options::ToolOptions;
use crate::output::{Action, Invocation, Output, Overlay, OverlayKind};
use crate::scene::Scene;
use crate::tool::{Context, Tool};

/// Corners the circle is drawn with.
const CIRCLE: usize = 48;

/// The eraser's shape around a point.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rubber {
    half: f64,
    square: bool,
}

impl Rubber {
    fn of(options: ToolOptions) -> Self {
        let options = options.checked();
        Self { half: options.eraser / 2.0, square: options.eraser_square }
    }

    /// Whether it touches `p` on its way from `a` to `b`.
    fn touches(&self, a: Point, b: Point, p: Point) -> bool {
        let way = b - a;
        if !self.square {
            let len2 = way.hypot2();
            let t = if len2 > 0.0 { ((p - a).dot(way) / len2).clamp(0.0, 1.0) } else { 0.0 };
            return dist(a + way * t, p) <= self.half;
        }
        // The part of the way on which the square covers `p`, first across, then up.
        let mut on = (0.0_f64, 1.0_f64);
        for (from, step, at) in [(a.x, way.x, p.x), (a.y, way.y, p.y)] {
            if step.abs() < 1e-12 {
                if (at - from).abs() > self.half {
                    return false;
                }
                continue;
            }
            let (t, u) = ((at - self.half - from) / step, (at + self.half - from) / step);
            on = (on.0.max(t.min(u)), on.1.min(t.max(u)));
        }
        on.0 <= on.1
    }

    fn outline(&self, at: Point) -> Vec<Point> {
        let r = self.half;
        if self.square {
            return [(-r, -r), (r, -r), (r, r), (-r, r)].iter().map(|&(x, y)| Point::new(at.x + x, at.y + y)).collect();
        }
        (0..CIRCLE).map(|k| (k as f64 / CIRCLE as f64 * TAU).sin_cos()).map(|(s, c)| Point::new(at.x + r * c, at.y + r * s)).collect()
    }
}

/// The nodes `rubber` touches from `a` to `b` that may go, and where they are.
fn touched(scene: &Scene, rubber: Rubber, a: Point, b: Point) -> Vec<((usize, usize), Point)> {
    if scene.locked {
        return Vec::new();
    }
    let paths = scene.paths().filter(|(_, path)| !path.info.locked);
    let nodes = paths.flat_map(|(shape, path)| path.nodes.iter().enumerate().map(move |(node, n)| ((shape, node), n)));
    nodes.filter(|(_, n)| n.on_curve() && !n.locked && rubber.touches(a, b, n.point())).map(|(at, n)| (at, n.point())).collect()
}

#[derive(Clone, Debug)]
struct Press {
    start: Point,
    /// `Alt` was held: a segment goes, if the pointer stays.
    segment: bool,
    moved: bool,
    nodes: BTreeSet<(usize, usize)>,
    /// Where those nodes are.
    marks: Vec<Point>,
}

/// The Erase tool.
#[derive(Clone, Debug, Default)]
pub struct EraseTool {
    press: Option<Press>,
    /// The eraser where the pointer is, and whether something is under it.
    shown: Option<(Rubber, Point, bool)>,
}

impl EraseTool {
    fn show(&mut self, cx: &Context<'_>, ev: &PointerEvent) {
        let rubber = Rubber::of(cx.settings.options);
        let on = if ev.mods.alt { segment_at(cx, ev.pos).is_some() } else { !touched(cx.scene, rubber, ev.pos, ev.pos).is_empty() };
        self.shown = Some((rubber, ev.pos, on));
    }

    /// Takes in the nodes from where the eraser was to `to`.
    fn sweep(&mut self, cx: &Context<'_>, to: Point) {
        let from = self.shown.map_or(to, |(_, at, _)| at);
        let Some(press) = self.press.as_mut().filter(|p| !p.segment) else { return };
        for (node, at) in touched(cx.scene, Rubber::of(cx.settings.options), from, to) {
            if press.nodes.insert(node) {
                press.marks.push(at);
            }
        }
    }
}

impl Tool for EraseTool {
    fn id(&self) -> &'static str {
        "erase"
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        let out = match ev.kind {
            PointerKind::Down => {
                self.press = Some(Press { start: ev.pos, segment: ev.mods.alt, moved: false, nodes: BTreeSet::new(), marks: Vec::new() });
                self.shown = None;
                self.sweep(cx, ev.pos);
                Output::handled()
            }
            PointerKind::Drag | PointerKind::Up => {
                self.sweep(cx, ev.pos);
                let Some(press) = self.press.as_mut() else { return Output::default() };
                press.moved |= dist(cx.view.to_screen(press.start), cx.view.to_screen(ev.pos)) >= cx.settings.drag_threshold;
                let done = if ev.kind == PointerKind::Up { self.press.take() } else { None };
                done.and_then(|press| press.erases(cx)).map_or_else(Output::handled, |invocation| Output::with(Action::Run { invocation }))
            }
            PointerKind::Move | PointerKind::DoubleClick => Output::default(),
        };
        self.show(cx, ev);
        out
    }

    fn key(&mut self, _cx: &Context<'_>, ev: &KeyEvent) -> Output {
        if ev.pressed && ev.key == Key::Escape && self.busy() {
            let mut out = self.cancel();
            out.handled = true;
            return out;
        }
        Output::default()
    }

    fn cancel(&mut self) -> Output {
        (self.press, self.shown) = (None, None);
        Output::default()
    }

    fn busy(&self) -> bool {
        self.press.is_some()
    }

    fn overlays(&self) -> Vec<Overlay> {
        let marks = self.press.iter().flat_map(|p| &p.marks).map(|&at| Overlay::Marker { kind: OverlayKind::Erases, at });
        let rubber = self.shown.map(|(rubber, at, on)| Overlay::Polygon {
            kind: if on { OverlayKind::Erases } else { OverlayKind::Eraser },
            points: rubber.outline(at),
        });
        marks.chain(rubber).collect()
    }
}

impl Press {
    fn erases(&self, cx: &Context<'_>) -> Option<Invocation> {
        let mut params = cx.scene.target();
        if self.segment {
            let (shape, end) = segment_at(cx, self.start).filter(|_| !self.moved)?;
            params.insert("segments".into(), json!([[shape, end]]));
            return Some(Invocation::new("path.deleteAndBreak", Value::Object(params)));
        }
        if self.nodes.is_empty() {
            return None;
        }
        params.insert("points".into(), json!(self.nodes.iter().map(|&(s, n)| [s, n]).collect::<Vec<_>>()));
        Some(Invocation::new("edit.delete", Value::Object(params)))
    }
}

/// The segment at `pos` that may go, or the segment of the handle there, by its shape and the node that ends it.
fn segment_at(cx: &Context<'_>, pos: Point) -> Option<(usize, usize)> {
    match hit_test(cx.scene, &cx.view, pos, cx.settings.hit_tolerance).filter(|r| !r.locked)?.hit {
        Hit::Segment { shape, node, .. } => Some((shape, node)),
        // A contour of handles only has no segments, so there `find` gives nothing.
        Hit::Handle { shape, node } => Some((shape, cx.scene.path(shape)?.segments().into_iter().find(|s| s.handles.contains(&node))?.end)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Anchor, Layer, Node, NodeKind, Path, Shape};

    use super::*;
    use crate::{Modifiers, Scene, Selection, ToolSettings, View};

    const NONE: Modifiers = Modifiers::NONE;
    const ALT: Modifiers = Modifiers::ALT;

    fn node(x: f64, y: f64, kind: NodeKind) -> Node {
        Node::new(x, y, kind)
    }

    /// Shape 0: a closed square of 100. Shape 1: the same, locked, 200 to the right. Shape 2: an open curve from
    /// (400,0) through the handles (400,60) and (440,100) to (500,100), its second handle locked. Shape 3: a contour
    /// of handles only. An anchor at (50,300).
    fn layer() -> Layer {
        let mut layer = Layer::new("m01", 600.0);
        layer.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        let mut locked = Path::rect(200.0, 0.0, 300.0, 100.0);
        locked.info.locked = true;
        layer.shapes.push(Shape::Path(locked));
        let mut second = node(440.0, 100.0, NodeKind::OffCurve);
        second.locked = true;
        layer.shapes.push(Shape::Path(Path::new(
            false,
            vec![node(400.0, 0.0, NodeKind::Line), node(400.0, 60.0, NodeKind::OffCurve), second, node(500.0, 100.0, NodeKind::Curve)],
        )));
        let ring = [(600.0, 0.0), (700.0, 0.0), (700.0, 100.0), (600.0, 100.0)];
        layer.shapes.push(Shape::Path(Path::new(true, ring.iter().map(|&(x, y)| node(x, y, NodeKind::OffCurve)).collect())));
        layer.anchors.push(Anchor::new("top", 50.0, 300.0));
        layer
    }

    /// The actions of a press at `from` and a release at `to`.
    fn gesture(scene: &Scene<'_>, from: (f64, f64), to: (f64, f64), mods: Modifiers) -> Vec<Action> {
        let mut tool = EraseTool::default();
        let selection = Selection::new();
        let cx = Context { scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        let mut out = tool.pointer(&cx, &PointerEvent::new(PointerKind::Down, from.0, from.1, mods));
        assert!(out.actions.is_empty() && tool.busy(), "nothing goes before the release");
        out.extend(tool.pointer(&cx, &PointerEvent::new(PointerKind::Up, to.0, to.1, mods)));
        assert!(out.handled && !tool.busy());
        out.actions
    }

    fn runs(id: &str, params: Value) -> Vec<Action> {
        vec![Action::Run { invocation: Invocation::new(id, params) }]
    }

    #[test]
    fn a_click_deletes_the_nodes_it_touches_and_alt_click_a_segment() {
        let layer = layer();
        let scene = Scene::new("A", "m01", &layer);
        let click = |x: f64, y: f64, mods: Modifiers| gesture(&scene, (x, y), (x, y), mods);
        assert_eq!(click(101.0, 1.0, NONE), runs("edit.delete", json!({"glyph": "A", "layer": "m01", "points": [[0, 1]]})));
        // The eraser is 40 wide.
        assert_eq!(click(115.0, 0.0, NONE).len(), 1);
        assert_eq!(click(125.0, 0.0, NONE), vec![]);
        let across = gesture(&scene, (-30.0, 0.0), (130.0, 0.0), NONE);
        assert_eq!(across, runs("edit.delete", json!({"glyph": "A", "layer": "m01", "points": [[0, 0], [0, 1]]})), "a drag takes what it passes");
        let segment = |shape: usize, end: usize| runs("path.deleteAndBreak", json!({"glyph": "A", "layer": "m01", "segments": [[shape, end]]}));
        assert_eq!(click(50.0, 0.0, ALT), segment(0, 1));
        assert_eq!(click(0.0, 50.0, ALT), segment(0, 0), "the segment that closes the path");
        assert_eq!(click(400.0, 60.0, ALT), segment(2, 3), "a handle stands for its segment");
    }

    #[test]
    fn what_a_click_leaves_alone() {
        let layer = layer();
        let mut scene = Scene::new("A", "m01", &layer);
        for (x, y, mods, why) in [
            (50.0, 0.0, NONE, "a segment without Alt"),
            (0.0, 0.0, ALT, "a node with Alt"),
            (50.0, 300.0, NONE, "an anchor"),
            (150.0, 500.0, NONE, "empty canvas"),
            (150.0, 500.0, ALT, "empty canvas with Alt"),
            (200.0, 0.0, NONE, "a node of a locked path"),
            (250.0, 0.0, ALT, "a segment of a locked path"),
            (400.0, 60.0, NONE, "a handle"),
            (700.0, 0.0, ALT, "a handle without a segment"),
        ] {
            assert_eq!(gesture(&scene, (x, y), (x, y), mods), vec![], "{why}");
        }
        assert_eq!(gesture(&scene, (50.0, 0.0), (70.0, 0.0), ALT), vec![], "a drag with Alt");

        scene.focus = Some(vec![2]);
        assert_eq!(gesture(&scene, (0.0, 0.0), (0.0, 0.0), NONE), vec![], "a path outside the focus");
        assert_eq!(gesture(&scene, (400.0, 0.0), (400.0, 0.0), NONE).len(), 1, "a path in the focus");
        scene.locked = true;
        assert_eq!(gesture(&scene, (400.0, 0.0), (400.0, 0.0), NONE), vec![], "a locked glyph");
    }

    #[test]
    fn the_pointer_tells_whether_a_click_erases_and_escape_erases_nothing() {
        let layer = layer();
        let scene = Scene::new("A", "m01", &layer);
        let selection = Selection::new();
        let options = ToolOptions { eraser: 20.0, eraser_square: true, ..Default::default() };
        let cx =
            Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings { options, ..ToolSettings::default() } };
        let mut tool = EraseTool::default();
        for (x, y, kind) in [(109.0, -9.0, OverlayKind::Erases), (111.0, 0.0, OverlayKind::Eraser), (209.0, 0.0, OverlayKind::Eraser)] {
            tool.pointer(&cx, &PointerEvent::new(PointerKind::Move, x, y, NONE));
            let corners = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)].map(|(dx, dy)| Point::new(x + dx, y + dy)).to_vec();
            assert_eq!(tool.overlays(), vec![Overlay::Polygon { kind, points: corners }]);
        }
        tool.pointer(&cx, &PointerEvent::new(PointerKind::Down, 0.0, 0.0, NONE));
        assert!(tool.key(&cx, &KeyEvent::press(Key::Escape, NONE)).handled);
        assert!(!tool.busy());
        assert!(tool.pointer(&cx, &PointerEvent::new(PointerKind::Up, 0.0, 0.0, NONE)).actions.is_empty());
    }
}
