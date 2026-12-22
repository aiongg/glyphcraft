//! The Erase tool (`E`, sharing its toolbar button with Knife): a click takes one thing off an
//! outline (`docs/spec/03a-edit-view-drawing.md` § 12).
//!
//! | Click | On | Runs |
//! |---|---|---|
//! | plain | a node or a handle | `edit.delete` on that point: the path stays closed and the segment is refitted; without its handle a segment is a line |
//! | with `Alt` | a segment or one of its handles | `path.deleteAndBreak` on that segment |
//!
//! A click acts on release, at the place of the press, and is one undo step. A press that moves
//! past the drag threshold erases nothing, nor does a click on anything else. Locked glyphs,
//! paths and points, and paths outside the path focus, are left alone.

use glyphcraft_geom::Point;
use serde_json::{Value, json};

use crate::event::{Key, KeyEvent, PointerEvent, PointerKind};
use crate::geometry::{dist, finite};
use crate::hit::{Hit, hit_test};
use crate::output::{Action, Invocation, Output};
use crate::tool::{Context, Tool};

#[derive(Clone, Copy, Debug)]
struct Press {
    start: Point,
    dragged: bool,
}

/// The Erase tool.
#[derive(Clone, Debug, Default)]
pub struct EraseTool {
    press: Option<Press>,
}

impl Tool for EraseTool {
    fn id(&self) -> &'static str {
        "erase"
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        let moved = |p: &Press| dist(cx.view.to_screen(p.start), cx.view.to_screen(ev.pos)) >= cx.settings.drag_threshold;
        match ev.kind {
            PointerKind::Down => {
                self.press = Some(Press { start: ev.pos, dragged: false });
                Output::handled()
            }
            PointerKind::Drag => {
                let Some(p) = self.press.as_mut() else { return Output::default() };
                let dragged = moved(&*p);
                p.dragged |= dragged;
                Output::handled()
            }
            PointerKind::Up => {
                let Some(p) = self.press.take() else { return Output::default() };
                if p.dragged || moved(&p) {
                    return Output::handled();
                }
                let invocation = if ev.mods.alt { erase_segment(cx, p.start) } else { erase_point(cx, p.start) };
                invocation.map_or_else(Output::handled, |invocation| Output::with(Action::Run { invocation }))
            }
            PointerKind::Move | PointerKind::DoubleClick => Output::default(),
        }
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
        self.press = None;
        Output::default()
    }

    fn busy(&self) -> bool {
        self.press.is_some()
    }
}

/// What lies at `pos` and may be edited.
fn editable_hit(cx: &Context<'_>, pos: Point) -> Option<Hit> {
    hit_test(cx.scene, &cx.view, pos, cx.settings.hit_tolerance).filter(|r| !r.locked).map(|r| r.hit)
}

/// `edit.delete` on the node or handle at `pos`.
fn erase_point(cx: &Context<'_>, pos: Point) -> Option<Invocation> {
    let (Hit::Node { shape, node } | Hit::Handle { shape, node }) = editable_hit(cx, pos)? else { return None };
    let mut params = cx.scene.target();
    params.insert("points".into(), json!([[shape, node]]));
    Some(Invocation::new("edit.delete", Value::Object(params)))
}

/// `path.deleteAndBreak` on the segment at `pos`, or on the segment of the handle there.
fn erase_segment(cx: &Context<'_>, pos: Point) -> Option<Invocation> {
    let (shape, end) = match editable_hit(cx, pos)? {
        Hit::Segment { shape, node, .. } => (shape, node),
        // A contour of handles only has no segments, so there `find` gives nothing.
        Hit::Handle { shape, node } => (shape, cx.scene.path(shape)?.segments().into_iter().find(|s| s.handles.contains(&node))?.end),
        _ => return None,
    };
    let mut params = cx.scene.target();
    params.insert("segments".into(), json!([[shape, end]]));
    Some(Invocation::new("path.deleteAndBreak", Value::Object(params)))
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
    fn a_click_deletes_a_point_and_alt_click_a_segment() {
        let layer = layer();
        let scene = Scene::new("A", "m01", &layer);
        let click = |x: f64, y: f64, mods: Modifiers| gesture(&scene, (x, y), (x, y), mods);
        assert_eq!(click(101.0, 1.0, NONE), runs("edit.delete", json!({"glyph": "A", "layer": "m01", "points": [[0, 1]]})));
        assert_eq!(click(400.0, 60.0, NONE), runs("edit.delete", json!({"glyph": "A", "layer": "m01", "points": [[2, 1]]})), "a handle");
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
            (440.0, 100.0, NONE, "a locked handle"),
            (700.0, 0.0, ALT, "a handle without a segment"),
        ] {
            assert_eq!(gesture(&scene, (x, y), (x, y), mods), vec![], "{why}");
        }
        assert_eq!(gesture(&scene, (0.0, 0.0), (40.0, 0.0), NONE), vec![], "a drag");

        scene.focus = Some(vec![2]);
        assert_eq!(gesture(&scene, (0.0, 0.0), (0.0, 0.0), NONE), vec![], "a path outside the focus");
        assert_eq!(gesture(&scene, (400.0, 0.0), (400.0, 0.0), NONE).len(), 1, "a path in the focus");
        scene.locked = true;
        assert_eq!(gesture(&scene, (400.0, 0.0), (400.0, 0.0), NONE), vec![], "a locked glyph");
    }

    #[test]
    fn a_drag_back_to_the_press_or_escape_erases_nothing() {
        let layer = layer();
        let scene = Scene::new("A", "m01", &layer);
        let selection = Selection::new();
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        let at = |kind: PointerKind, x: f64| PointerEvent::new(kind, x, 0.0, NONE);
        let mut tool = EraseTool::default();
        tool.pointer(&cx, &at(PointerKind::Down, 0.0));
        tool.pointer(&cx, &at(PointerKind::Drag, 40.0));
        assert!(tool.pointer(&cx, &at(PointerKind::Up, 0.0)).actions.is_empty());

        tool.pointer(&cx, &at(PointerKind::Down, 0.0));
        assert!(tool.key(&cx, &KeyEvent::press(Key::Escape, NONE)).handled);
        assert!(!tool.busy());
        assert!(tool.pointer(&cx, &at(PointerKind::Up, 0.0)).actions.is_empty());
    }
}
