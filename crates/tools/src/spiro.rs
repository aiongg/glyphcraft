//! The Spiro tool: a contour drawn as on-curve control points, with a smooth spiral curve through
//! them (`[[tool]] spiro`). The curve comes from [`glyphcraft_geom::spiro`].
//!
//! | Gesture | Result |
//! |---|---|
//! | click | adds a point of the kind chosen in the options bar ([`crate::ToolOptions::spiro`]), at first a G4 curve point |
//! | Shift+click | a G2 curve point, whatever is chosen |
//! | Alt+click | a corner point, whatever is chosen |
//! | Cmd+click | a left point (curve before, straight line after), whatever is chosen |
//! | Cmd+Shift+click | a right point (straight line before, curve after), whatever is chosen |
//! | drag a point, or drag right after adding one | moves it; the whole curve is recomputed |
//! | click the first point | closes the contour and adds it |
//! | Return, Escape, a double-click, or leaving the tool | adds the open contour |
//! | Backspace or Delete | removes the last point |
//!
//! The contour is added with one `path.addPath`: the curve converted to cubic segments within
//! [`TOLERANCE`]. The spiro points are not kept with the path; once added it is an ordinary
//! outline.

use glyphcraft_geom::spiro::{MAX_SPIRO_POINTS, SpiroKind, SpiroPoint, Spline};
use glyphcraft_geom::{BezPath, PathEl, Point};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::draw::params;
use crate::event::{Key, KeyEvent, Modifiers, PointerEvent, PointerKind};
use crate::geometry::{dist, finite};
use crate::output::{Invocation, Output, Overlay, OverlayKind};
use crate::pencil::nodes_of;
use crate::rapid::{lines, node_value, preview_lines};
use crate::scene::Scene;
use crate::stroked::{self, curved};
use crate::tool::{Context, Tool, ToolSettings};

/// How near the added cubics stay to the spiral, in font units.
pub const TOLERANCE: f64 = 0.25;

/// The kind of point a click adds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Spiro {
    /// The smoothest curve (G4).
    #[default]
    Smooth,
    /// A curve that may change its bend faster (G2).
    Loose,
    Corner,
    /// The curve goes over into a straight line, or the line into a curve.
    CurveLine,
    LineCurve,
}

impl Spiro {
    /// The kind a click adds while `mods` are down, with this one chosen: a key wins for as long as it is held.
    pub fn held(self, mods: Modifiers) -> Spiro {
        match (mods.cmd, mods.shift, mods.alt) {
            (true, true, false) => Spiro::LineCurve,
            (true, false, false) => Spiro::CurveLine,
            (false, false, true) => Spiro::Corner,
            (false, true, false) => Spiro::Loose,
            _ => self,
        }
    }

    fn kind(self) -> SpiroKind {
        match self {
            Spiro::Smooth => SpiroKind::G4,
            Spiro::Loose => SpiroKind::G2,
            Spiro::Corner => SpiroKind::Corner,
            Spiro::CurveLine => SpiroKind::Left,
            Spiro::LineCurve => SpiroKind::Right,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    index: usize,
    /// A press on the first point, which closes the contour if the pointer does not move.
    close: bool,
    start: Point,
    moved: bool,
}

/// The Spiro tool.
#[derive(Clone, Debug, Default)]
pub struct SpiroTool {
    points: Vec<SpiroPoint>,
    held: Option<Held>,
    /// The curve through the points (open), while it can be solved.
    curve: Option<BezPath>,
    /// The command target, from the last event.
    target: Map<String, Value>,
    /// The shapes of the layer as last read, and the settings at the last pointer event.
    shapes: usize,
    settings: ToolSettings,
    /// Where the pointer rests while a click there would add a point, and the curve that would lead to it.
    hover: Option<Point>,
    next: Option<BezPath>,
}

impl SpiroTool {
    /// The points placed so far.
    pub fn points(&self) -> &[SpiroPoint] {
        &self.points
    }

    fn refresh(&mut self) {
        self.curve = Spline::solve(&self.points, false).ok().map(|s| s.to_bez(TOLERANCE));
    }

    /// Works out the curve from the last point to one of the kind `kind` at the pointer; a straight line where there is no
    /// curve through the points.
    fn aim(&mut self, kind: Spiro) {
        self.next = self.hover.zip(self.points.last().map(|p| p.at)).map(|(at, last)| {
            let points: Vec<SpiroPoint> = self.points.iter().copied().chain([SpiroPoint { at, kind: kind.kind() }]).collect();
            let whole = Spline::solve(&points, false).ok().map(|s| s.to_bez(TOLERANCE));
            whole.and_then(|whole| after(&whole, last)).unwrap_or_else(|| {
                let mut line = BezPath::new();
                line.move_to(last);
                line.line_to(at);
                line
            })
        });
    }

    /// Adds the contour and starts a new one. A contour without a curve through it is kept so
    /// its points can be moved, unless `force`; too few points add nothing.
    fn finish(&mut self, closed: bool, force: bool) -> Output {
        (self.held, self.hover, self.next) = (None, None, None);
        let enough = if closed { self.points.len() >= 3 } else { self.points.len() >= 2 };
        if !enough {
            self.points.clear();
            self.curve = None;
            return Output::handled();
        }
        let invocation = Spline::solve(&self.points, closed).ok().and_then(|s| add_path(&self.target, &s.to_bez(TOLERANCE), closed));
        if invocation.is_none() && !force {
            return Output::handled();
        }
        self.points.clear();
        self.curve = None;
        match invocation {
            Some(invocation) => {
                let add = curved(invocation, &self.settings);
                stroked::drawn(add, &self.target, self.shapes, stroked::pen(&self.settings))
            }
            None => Output::handled(),
        }
    }
}

/// The part of the open `path` behind its node nearest to `from`.
fn after(path: &BezPath, from: Point) -> Option<BezPath> {
    let end = |el: &PathEl| match *el {
        PathEl::MoveTo(p) | PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => Some(p),
        PathEl::ClosePath => None,
    };
    let els = path.elements();
    let away = |el: &PathEl| end(el).map_or(f64::INFINITY, |p| dist(p, from));
    // The last element ends at the pointer.
    let nodes = els.get(..els.len().checked_sub(1)?)?;
    let (at, start) = nodes.iter().enumerate().min_by(|a, b| away(a.1).total_cmp(&away(b.1)))?;
    let mut out = BezPath::new();
    out.move_to(end(start)?);
    els.iter().skip(at + 1).for_each(|el| out.push(*el));
    Some(out)
}

/// `path.addPath` for `path`, or `None` when it has too few nodes.
fn add_path(target: &Map<String, Value>, path: &BezPath, closed: bool) -> Option<Invocation> {
    let nodes = nodes_of(path, closed);
    if nodes.iter().filter(|n| n.on_curve()).count() < 2 {
        return None;
    }
    let list: Vec<Value> = nodes.iter().map(node_value).collect();
    Some(Invocation::new("path.addPath", params(target, json!({"closed": closed, "holes": closed, "nodes": list}))))
}

impl Tool for SpiroTool {
    fn id(&self) -> &'static str {
        "spiro"
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        self.target = cx.scene.target();
        (self.shapes, self.settings) = (cx.scene.layer.shapes.len(), cx.settings);
        let tolerance = cx.view.units(cx.settings.hit_tolerance);
        let free = !self.points.is_empty() && self.points.len() < MAX_SPIRO_POINTS && self.points.iter().all(|p| dist(p.at, ev.pos) > tolerance);
        self.hover = (free && ev.kind == PointerKind::Move && !cx.scene.locked).then_some(ev.pos);
        self.aim(cx.settings.options.spiro.held(ev.mods));
        match ev.kind {
            PointerKind::Down => {
                if cx.scene.locked {
                    return Output::handled();
                }
                let hit = self.points.iter().position(|p| dist(p.at, ev.pos) <= tolerance);
                let (index, close) = match hit {
                    Some(0) if self.points.len() >= 3 => (0, true),
                    Some(i) => (i, false),
                    None if self.points.len() < MAX_SPIRO_POINTS => {
                        self.points.push(SpiroPoint { at: ev.pos, kind: cx.settings.options.spiro.held(ev.mods).kind() });
                        self.refresh();
                        (self.points.len() - 1, false)
                    }
                    None => return Output::handled(),
                };
                self.held = Some(Held { index, close, start: ev.pos, moved: false });
                Output::handled()
            }
            PointerKind::Drag => {
                let Some(mut held) = self.held else { return Output::default() };
                if !held.moved && dist(cx.view.to_screen(held.start), cx.view.to_screen(ev.pos)) < cx.settings.drag_threshold {
                    return Output::handled();
                }
                held.moved = true;
                self.held = Some(held);
                if let Some(p) = self.points.get_mut(held.index) {
                    p.at = ev.pos;
                }
                self.refresh();
                Output::handled()
            }
            PointerKind::Up => match self.held.take() {
                Some(Held { close: true, moved: false, .. }) => self.finish(true, false),
                Some(_) => Output::handled(),
                None => Output::default(),
            },
            PointerKind::DoubleClick if !self.points.is_empty() => self.finish(false, false),
            PointerKind::Move | PointerKind::DoubleClick => Output::default(),
        }
    }

    fn follow(&mut self, scene: &Scene<'_>) {
        (self.target, self.shapes) = (scene.target(), scene.layer.shapes.len());
    }

    fn key(&mut self, cx: &Context<'_>, ev: &KeyEvent) -> Output {
        self.follow(cx.scene);
        if !ev.pressed || self.points.is_empty() {
            return Output::default();
        }
        match ev.key {
            Key::Escape | Key::Return => self.finish(false, true),
            Key::Backspace | Key::Delete if self.held.is_none() => {
                self.next = None;
                self.points.pop();
                self.refresh();
                Output::handled()
            }
            _ => Output::default(),
        }
    }

    fn modifiers(&mut self, cx: &Context<'_>, mods: Modifiers) -> Output {
        self.aim(cx.settings.options.spiro.held(mods));
        Output::default()
    }

    /// Leaving the tool adds the contour drawn so far.
    fn cancel(&mut self) -> Output {
        let mut out = self.finish(false, true);
        out.handled = false;
        out
    }

    fn busy(&self) -> bool {
        self.held.is_some()
    }

    fn open(&self) -> bool {
        !self.points.is_empty()
    }

    fn overlays(&self) -> Vec<Overlay> {
        let mut out = match &self.curve {
            Some(curve) => preview_lines(curve),
            // No curve yet (or none through these points): straight lines between the points.
            None => self
                .points
                .windows(2)
                .filter_map(|w| match w {
                    [a, b] => Some(Overlay::Line { kind: OverlayKind::DrawPreview, from: a.at, to: b.at }),
                    _ => None,
                })
                .collect(),
        };
        if let Some(next) = &self.next {
            out.extend(lines(next, OverlayKind::DrawNext));
        }
        for (i, p) in self.points.iter().enumerate() {
            let held = self.held.is_some_and(|h| h.index == i);
            out.push(Overlay::Marker { kind: if held { OverlayKind::Hover } else { OverlayKind::DrawHandle }, at: p.at });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Component, Layer, Shape};

    use super::*;
    use crate::options::ToolOptions;
    use crate::output::Action;
    use crate::{Selection, ToolSettings, View};

    fn event(tool: &mut SpiroTool, layer: &Layer, kind: PointerKind, x: f64, y: f64, mods: Modifiers) -> Output {
        let scene = Scene::new("A", "m01", layer);
        let selection = Selection::new();
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        tool.pointer(&cx, &PointerEvent::new(kind, x, y, mods))
    }

    fn click(tool: &mut SpiroTool, layer: &Layer, x: f64, y: f64, mods: Modifiers) -> Output {
        event(tool, layer, PointerKind::Down, x, y, mods);
        event(tool, layer, PointerKind::Up, x, y, mods)
    }

    fn key(tool: &mut SpiroTool, layer: &Layer, k: Key) -> Output {
        let scene = Scene::new("A", "m01", layer);
        let selection = Selection::new();
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        tool.key(&cx, &KeyEvent::press(k, Modifiers::NONE))
    }

    fn added(out: &Output) -> Value {
        match out.actions.as_slice() {
            [Action::Run { invocation }] if invocation.id == "path.addPath" => invocation.params.clone(),
            other => panic!("expected path.addPath, got {other:?}"),
        }
    }

    #[test]
    fn the_stroke_goes_to_the_new_path_also_when_the_layer_changed_since_the_last_click() {
        let mut three = Layer::new("m01", 600.0);
        three.shapes = vec![Shape::Component(Component::new("a", 0.0, 0.0)); 3];
        let mut two = three.clone();
        two.shapes.pop();
        let options = ToolOptions { as_stroke: true, stroke: 80.0, ..ToolOptions::default() };
        let settings = ToolSettings { options, ..ToolSettings::default() };
        let selection = Selection::new();
        let mut tool = SpiroTool::default();
        let scene = Scene::new("A", "m01", &three);
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings };
        for (x, y) in [(0.0, 0.0), (100.0, 100.0), (200.0, 0.0)] {
            for kind in [PointerKind::Down, PointerKind::Up] {
                tool.pointer(&cx, &PointerEvent::new(kind, x, y, Modifiers::NONE));
            }
        }
        let out = key(&mut tool, &two, Key::Return);
        let Some(Action::Run { invocation }) = out.actions.first() else { panic!("{:?}", out.actions) };
        assert_eq!(invocation.params["steps"][1]["params"]["shapes"], json!([2]));
    }

    #[test]
    fn four_clicks_give_a_closed_g2_curve_as_cubics() {
        let layer = Layer::new("m01", 600.0);
        let mut tool = SpiroTool::default();
        for (x, y) in [(100.0, 0.0), (0.0, 100.0), (-100.0, 0.0), (0.0, -100.0)] {
            assert!(click(&mut tool, &layer, x, y, Modifiers::SHIFT).actions.is_empty());
        }
        assert!(tool.points().iter().all(|p| p.kind == SpiroKind::G2));
        let params = added(&click(&mut tool, &layer, 100.0, 0.0, Modifiers::NONE));
        assert!(tool.points().is_empty());
        assert_eq!(params["closed"], true);
        let nodes = params["nodes"].as_array().unwrap();
        let on: Vec<&Value> = nodes.iter().filter(|n| n["type"] != "offcurve").collect();
        // Cubic segments only, every on-curve node smooth, all of them on the circle.
        assert!(on.len() >= 4 && on.iter().all(|n| n["type"] == "curve" && n["smooth"] == true), "{nodes:?}");
        for n in nodes.iter().filter(|n| n["type"] != "offcurve") {
            let r = n["x"].as_f64().unwrap().hypot(n["y"].as_f64().unwrap());
            assert!((r - 100.0).abs() < 1e-6, "{n}");
        }
        for (x, y) in [(100.0, 0.0), (0.0, 100.0), (-100.0, 0.0), (0.0, -100.0)] {
            assert!(on.iter().any(|n| (n["x"].as_f64().unwrap() - x).abs() < 1e-9 && (n["y"].as_f64().unwrap() - y).abs() < 1e-9));
        }
    }

    #[test]
    fn dragging_a_point_recomputes_the_curve_and_escape_adds_it_open() {
        let layer = Layer::new("m01", 600.0);
        let mut tool = SpiroTool::default();
        click(&mut tool, &layer, 0.0, 0.0, Modifiers::NONE);
        click(&mut tool, &layer, 100.0, 50.0, Modifiers::NONE);
        click(&mut tool, &layer, 200.0, 0.0, Modifiers::NONE);
        let before = tool.overlays();
        event(&mut tool, &layer, PointerKind::Down, 100.0, 50.0, Modifiers::NONE);
        event(&mut tool, &layer, PointerKind::Drag, 100.0, 120.0, Modifiers::NONE);
        event(&mut tool, &layer, PointerKind::Up, 100.0, 120.0, Modifiers::NONE);
        assert_eq!(tool.points().len(), 3);
        assert_eq!(tool.points()[1].at, Point::new(100.0, 120.0));
        assert_ne!(tool.overlays(), before);
        let params = added(&key(&mut tool, &layer, Key::Escape));
        assert_eq!(params["closed"], false);
        let nodes = params["nodes"].as_array().unwrap();
        let x = |n: Option<&Value>| n.and_then(|n| n["x"].as_f64()).unwrap();
        assert!(x(nodes.first()).abs() < 1e-9 && (x(nodes.last()) - 200.0).abs() < 1e-9);
    }

    #[test]
    fn a_held_key_or_the_choice_gives_the_point_kind() {
        let layer = Layer::new("m01", 600.0);
        let mut tool = SpiroTool::default();
        let mods = [Modifiers::NONE, Modifiers::SHIFT, Modifiers::ALT, Modifiers::CMD, Modifiers::CMD.with_shift()];
        for (i, m) in mods.into_iter().enumerate() {
            click(&mut tool, &layer, 100.0 * i as f64, 0.0, m);
        }
        let kinds: Vec<SpiroKind> = tool.points().iter().map(|p| p.kind).collect();
        assert_eq!(kinds, [SpiroKind::G4, SpiroKind::G2, SpiroKind::Corner, SpiroKind::Left, SpiroKind::Right]);
        // What was chosen holds for a plain click, and a held key wins.
        let held = [Modifiers::NONE, Modifiers::SHIFT, Modifiers::CMD].map(|mods| Spiro::Corner.held(mods).kind());
        assert_eq!(held, [SpiroKind::Corner, SpiroKind::G2, SpiroKind::Left]);
    }

    /// The dashed line goes from the last point to the pointer alone, and is straight behind a point that ends a curve.
    #[test]
    fn the_line_to_the_pointer_begins_at_the_last_point() {
        let layer = Layer::new("m01", 600.0);
        let (scene, selection) = (Scene::new("A", "m01", &layer), Selection::new());
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        for (last, straight) in [(Modifiers::NONE, false), (Modifiers::CMD, true)] {
            let mut tool = SpiroTool::default();
            click(&mut tool, &layer, 0.0, 0.0, Modifiers::NONE);
            click(&mut tool, &layer, 100.0, 80.0, last);
            tool.pointer(&cx, &PointerEvent::new(PointerKind::Move, 220.0, 0.0, Modifiers::NONE));
            let next: Vec<(Point, Point)> = tool
                .overlays()
                .iter()
                .filter_map(|o| match o {
                    Overlay::Line { kind: OverlayKind::DrawNext, from, to } => Some((*from, *to)),
                    _ => None,
                })
                .collect();
            let (first, end) = (next.first().unwrap().0, next.last().unwrap().1);
            assert!(dist(first, Point::new(100.0, 80.0)) < 1e-3 && dist(end, Point::new(220.0, 0.0)) < 1e-3, "{first:?} to {end:?}");
            assert_eq!(next.len() == 1, straight);
        }
    }

    #[test]
    fn backspace_leaving_the_tool_and_bad_input() {
        let layer = Layer::new("m01", 600.0);
        let mut tool = SpiroTool::default();
        click(&mut tool, &layer, 0.0, 0.0, Modifiers::NONE);
        click(&mut tool, &layer, 100.0, 0.0, Modifiers::NONE);
        click(&mut tool, &layer, 200.0, 50.0, Modifiers::NONE);
        assert!(key(&mut tool, &layer, Key::Backspace).handled);
        assert_eq!(tool.points().len(), 2);
        for kind in [PointerKind::Down, PointerKind::Drag, PointerKind::Up] {
            assert!(event(&mut tool, &layer, kind, f64::INFINITY, 0.0, Modifiers::NONE).actions.is_empty());
        }
        // Switching tools adds the open contour: two points give one segment.
        let params = added(&tool.cancel());
        assert_eq!(params["nodes"].as_array().unwrap().len(), 2);
        assert!(tool.points().is_empty() && tool.cancel().actions.is_empty());
    }
}
