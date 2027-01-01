//! The Knife tool (`E`, sharing its toolbar button with Erase): drag a straight line across
//! outlines to cut them along it (`docs/spec/03a-edit-view-drawing.md` § 12). While the drag goes on the canvas draws the
//! line with a dot at every crossing; the release is one undo step. A line that crosses nothing, and a press that does not
//! move past the drag threshold, change nothing. With `Alt` held every master is cut; `Shift` keeps the line level or
//! upright, in an italic also along the slant or at right angles to it.
//!
//! | The options bar says | A closed path crossed twice, an open one | A closed path crossed once |
//! |---|---|---|
//! | Cut Shape | `path.cutWithLine`: two shapes | `path.openAtLine`: opens there |
//! | Open Path | `path.openAtLine` at every crossing | the same |
//! | Add Nodes | `path.addNodesAtLine` at every crossing | the same |
//!
//! Locked paths, and paths outside the path focus, are left out of the cut: the pointer tools
//! leave them alone.

use glyphcraft_geom::{Point, line_crossings};
use glyphcraft_model::Shape;
use serde_json::{Value, json};

use crate::event::{Key, KeyEvent, Modifiers, PointerEvent, PointerKind};
use crate::geometry::{dist, finite, lock};
use crate::options::Cut;
use crate::output::{Action, Invocation, Output, Overlay, OverlayKind};
use crate::scene::Scene;
use crate::tool::{Context, Tool};

/// Most crossings of one path, and most dots.
const MOST: usize = 1000;
/// Crossings of a path nearer to each other than this, in font units, are one.
const SAME_PLACE: f64 = 0.5;

#[derive(Clone, Copy, Debug)]
struct Press {
    start: Point,
    /// Where the pointer is, and where the line ends.
    pointer: Point,
    current: Point,
    dragged: bool,
}

/// Where the line from `from` ends with the pointer at `to`.
pub fn line_end(from: Point, to: Point, shift: bool, slant: f64) -> Point {
    if shift { lock(from, to, slant).1 } else { to }
}

/// The Knife tool.
#[derive(Clone, Debug, Default)]
pub struct KnifeTool {
    press: Option<Press>,
    /// Where the line crosses paths.
    dots: Vec<Point>,
}

impl Tool for KnifeTool {
    fn id(&self) -> &'static str {
        "knife"
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        match ev.kind {
            PointerKind::Down => {
                self.dots.clear();
                self.press = Some(Press { start: ev.pos, pointer: ev.pos, current: ev.pos, dragged: false });
                Output::handled()
            }
            PointerKind::Drag => {
                let Some(p) = self.press.as_mut() else { return Output::default() };
                p.pointer = ev.pos;
                p.current = line_end(p.start, ev.pos, ev.mods.shift, cx.scene.slant);
                if dist(cx.view.to_screen(p.start), cx.view.to_screen(ev.pos)) >= cx.settings.drag_threshold {
                    p.dragged = true;
                }
                if p.dragged {
                    self.dots = Crossed::of(cx.scene, p.start, p.current).at;
                }
                Output::handled()
            }
            PointerKind::Up => {
                self.dots.clear();
                let Some(p) = self.press.take() else { return Output::default() };
                let end = line_end(p.start, ev.pos, ev.mods.shift, cx.scene.slant);
                if !p.dragged || p.start == end {
                    return Output::handled();
                }
                match cut(cx, p.start, end, ev.mods.alt) {
                    Some(invocation) => Output::with(Action::Run { invocation }),
                    None => Output::handled(),
                }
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

    fn modifiers(&mut self, cx: &Context<'_>, mods: Modifiers) -> Output {
        let Some(p) = self.press.as_mut().filter(|p| p.dragged) else { return Output::default() };
        p.current = line_end(p.start, p.pointer, mods.shift, cx.scene.slant);
        self.dots = Crossed::of(cx.scene, p.start, p.current).at;
        Output::handled()
    }

    fn cancel(&mut self) -> Output {
        self.press = None;
        self.dots.clear();
        Output::default()
    }

    fn busy(&self) -> bool {
        self.press.is_some()
    }

    fn overlays(&self) -> Vec<Overlay> {
        match self.press {
            Some(p) if p.dragged => {
                let line = Overlay::Line { kind: OverlayKind::KnifeLine, from: p.start, to: p.current };
                [line].into_iter().chain(self.dots.iter().map(|&at| Overlay::Marker { kind: OverlayKind::NewNode, at })).collect()
            }
            _ => Vec::new(),
        }
    }
}

/// The locked paths the line from `from` to `to` crosses, which it therefore leaves whole.
pub fn locked_across(shapes: &[Shape], from: Point, to: Point) -> Vec<usize> {
    let crossed = |shape: &Shape| matches!(shape, Shape::Path(path) if path.info.locked && !line_crossings(&path.resolved().segments(), from, to, 1).is_empty());
    shapes.iter().enumerate().filter(|(_, shape)| crossed(shape)).map(|(at, _)| at).collect()
}

/// Where a line crosses the paths of a layer that may be cut.
#[derive(Clone, Debug, Default)]
struct Crossed {
    /// The paths that fall into pieces, and the closed ones that are crossed once.
    through: Vec<usize>,
    once: Vec<usize>,
    at: Vec<Point>,
    /// The paths that may be cut, when some may not.
    usable: Option<Vec<usize>>,
}

impl Crossed {
    fn of(scene: &Scene, from: Point, to: Point) -> Self {
        let mut out = Self::default();
        if scene.locked {
            return out;
        }
        let mut usable = Vec::new();
        let mut left_out = false;
        for (i, shape) in scene.layer.shapes.iter().enumerate() {
            let Shape::Path(path) = shape else { continue };
            if path.info.locked || !scene.shape_editable(i) {
                left_out = true;
                continue;
            }
            usable.push(i);
            let mut own: Vec<Point> = Vec::new();
            for crossing in line_crossings(&path.resolved().segments(), from, to, MOST) {
                // A node on the line is the end of one segment and the start of the next.
                if own.iter().all(|p| dist(*p, crossing.at) > SAME_PLACE) {
                    own.push(crossing.at);
                }
            }
            match own.len() {
                0 => continue,
                1 if path.closed => out.once.push(i),
                _ => out.through.push(i),
            }
            let room = MOST.saturating_sub(out.at.len());
            out.at.extend(own.into_iter().take(room));
        }
        out.usable = left_out.then_some(usable);
        out
    }
}

/// What the line from `from` to `to` does as the options bar says, with `all` in every master; `None` when it crosses
/// nothing that may be cut.
fn cut(cx: &Context<'_>, from: Point, to: Point, all: bool) -> Option<Invocation> {
    let crossed = Crossed::of(cx.scene, from, to);
    if crossed.at.is_empty() {
        return None;
    }
    let line = |shapes: Option<&Vec<usize>>| {
        let mut params = cx.scene.target();
        params.insert("from".into(), json!([from.x, from.y]));
        params.insert("to".into(), json!([to.x, to.y]));
        if let Some(shapes) = shapes {
            params.insert("shapes".into(), json!(shapes));
        }
        params
    };
    // These two take every master as a parameter, the cut through a shape is a command of its own.
    let at_line = |id: &str, shapes: Option<&Vec<usize>>| {
        let mut params = line(shapes);
        if all {
            params.insert("matchLayers".into(), json!(true));
        }
        Invocation::new(id, Value::Object(params))
    };
    let through = |shapes: Option<&Vec<usize>>| {
        Invocation::new(if all { "path.cutWithLineInAllMasters" } else { "path.cutWithLine" }, Value::Object(line(shapes)))
    };
    let usable = crossed.usable.as_ref();
    Some(match cx.settings.options.cut {
        Cut::Open => at_line("path.openAtLine", usable),
        Cut::Nodes => at_line("path.addNodesAtLine", usable),
        Cut::Shape if crossed.once.is_empty() => through(usable),
        Cut::Shape if crossed.through.is_empty() => at_line("path.openAtLine", usable),
        Cut::Shape => {
            // A path that opens at one place stays one path, so the places of the others hold.
            let steps = [at_line("path.openAtLine", Some(&crossed.once)), through(Some(&crossed.through))];
            let steps = steps.map(|step| json!({"command": step.id, "params": step.params}));
            Invocation::new("command.batch", json!({"label": "Cut", "steps": steps}))
        }
    })
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Layer, Path};
    use serde_json::json;

    use super::*;
    use crate::{Modifiers, Scene, Selection, ToolSettings, View};

    fn pointer(knife: &mut KnifeTool, layer: &Layer, kind: PointerKind, x: f64, y: f64) -> Output {
        pointer_with(knife, layer, kind, x, y, Modifiers::NONE)
    }

    fn pointer_with(knife: &mut KnifeTool, layer: &Layer, kind: PointerKind, x: f64, y: f64, mods: Modifiers) -> Output {
        let scene = Scene::new("A", "m01", layer);
        let selection = Selection::new();
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        knife.pointer(&cx, &PointerEvent::new(kind, x, y, mods))
    }

    fn layer() -> Layer {
        let mut layer = Layer::new("m01", 600.0);
        layer.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        let mut locked = Path::rect(200.0, 0.0, 300.0, 100.0);
        locked.info.locked = true;
        layer.shapes.push(Shape::Path(locked));
        layer
    }

    #[test]
    fn a_drag_shows_the_line_and_cuts_once_on_release() {
        let layer = layer();
        let mut knife = KnifeTool::default();
        assert!(pointer(&mut knife, &layer, PointerKind::Down, 50.0, -20.0).actions.is_empty());
        assert!(pointer(&mut knife, &layer, PointerKind::Drag, 50.0, 40.0).actions.is_empty());
        let line = Overlay::Line { kind: OverlayKind::KnifeLine, from: Point::new(50.0, -20.0), to: Point::new(50.0, 40.0) };
        let shown = knife.overlays();
        assert_eq!((shown.len(), shown.first()), (2, Some(&line)));
        assert!(
            matches!(shown.last(), Some(Overlay::Marker { kind: OverlayKind::NewNode, at }) if dist(*at, Point::new(50.0, 0.0)) < 1e-6),
            "{shown:?}"
        );
        let out = pointer(&mut knife, &layer, PointerKind::Up, 50.0, 120.0);
        let expected = json!({"glyph": "A", "layer": "m01", "from": [50.0, -20.0], "to": [50.0, 120.0], "shapes": [0]});
        assert_eq!(out.actions, vec![Action::Run { invocation: Invocation::new("path.cutWithLine", expected) }], "the locked path is left out");
        assert!(!knife.busy() && knife.overlays().is_empty());

        pointer(&mut knife, &layer, PointerKind::Down, 50.0, -20.0);
        pointer(&mut knife, &layer, PointerKind::Drag, 50.0, 40.0);
        let out = pointer_with(&mut knife, &layer, PointerKind::Up, 50.0, 120.0, Modifiers { alt: true, ..Modifiers::NONE });
        assert!(matches!(&out.actions[..], [Action::Run { invocation }] if invocation.id == "path.cutWithLineInAllMasters"), "Alt: {out:?}");
    }

    /// What a drag from the first point to the second runs.
    fn ran(layer: &Layer, cut: Cut, from: (f64, f64), to: (f64, f64)) -> Option<Invocation> {
        let scene = Scene::new("A", "m01", layer);
        let selection = Selection::new();
        let options = crate::ToolOptions { cut, ..Default::default() };
        let cx =
            Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings { options, ..ToolSettings::default() } };
        let mut knife = KnifeTool::default();
        knife.pointer(&cx, &PointerEvent::new(PointerKind::Down, from.0, from.1, Modifiers::NONE));
        knife.pointer(&cx, &PointerEvent::new(PointerKind::Drag, to.0, to.1, Modifiers::NONE));
        let out = knife.pointer(&cx, &PointerEvent::new(PointerKind::Up, to.0, to.1, Modifiers::NONE));
        out.actions.into_iter().find_map(|a| if let Action::Run { invocation } = a { Some(invocation) } else { None })
    }

    #[test]
    fn the_bar_says_what_a_crossing_does_and_a_path_crossed_once_opens() {
        let mut layer = Layer::new("m01", 600.0);
        layer.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        layer.shapes.push(Shape::Path(Path::rect(200.0, 0.0, 300.0, 100.0)));
        let id = |cut: Cut, to: f64| ran(&layer, cut, (-20.0, 50.0), (to, 50.0)).map(|i| i.id);
        assert_eq!(id(Cut::Shape, 120.0).as_deref(), Some("path.cutWithLine"));
        assert_eq!(id(Cut::Shape, 50.0).as_deref(), Some("path.openAtLine"));
        assert_eq!(id(Cut::Open, 120.0).as_deref(), Some("path.openAtLine"));
        assert_eq!(id(Cut::Nodes, 50.0).as_deref(), Some("path.addNodesAtLine"));
        assert_eq!(id(Cut::Shape, -5.0), None, "nothing is crossed");
        // Through the first shape and into the second.
        let both = ran(&layer, Cut::Shape, (-20.0, 50.0), (250.0, 50.0)).map(|i| i.params);
        let shapes = |at: &str| both.as_ref().and_then(|p| p.pointer(at)).cloned();
        assert_eq!((shapes("/steps/0/params/shapes"), shapes("/steps/1/params/shapes")), (Some(json!([1])), Some(json!([0]))));
    }

    #[test]
    fn a_click_or_escape_cuts_nothing() {
        let layer = layer();
        let mut knife = KnifeTool::default();
        pointer(&mut knife, &layer, PointerKind::Down, 50.0, -20.0);
        assert_eq!(pointer(&mut knife, &layer, PointerKind::Up, 50.5, -20.0).actions, vec![]);

        pointer(&mut knife, &layer, PointerKind::Down, 50.0, -20.0);
        pointer(&mut knife, &layer, PointerKind::Drag, 50.0, 120.0);
        let scene = Scene::new("A", "m01", &layer);
        let selection = Selection::new();
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        assert!(knife.key(&cx, &KeyEvent::press(Key::Escape, Modifiers::NONE)).handled);
        assert!(!knife.busy());
        assert!(pointer(&mut knife, &layer, PointerKind::Up, 50.0, 120.0).actions.is_empty());
    }
}
