//! The Erase tool (`E`, sharing its toolbar button with Knife): its pointer is a circle or a square in font units
//! ([`crate::ToolOptions::eraser`]), and it takes away what it covers (`docs/spec/03a-edit-view-drawing.md` § 12).
//!
//! | Gesture | Runs |
//! |---|---|
//! | click | one `path.erase` with the area under the eraser |
//! | drag | one `path.erase` with the area it passed over, on release; `Shift` makes the way horizontal or vertical |
//! | `Escape` during a drag | nothing |
//!
//! With paths selected only those change, else all paths of the side. The eraser looks different where it takes something
//! out. Locked glyphs and paths, and paths outside the path focus, are left alone.

use std::f64::consts::TAU;

use glyphcraft_geom::{BezPath, PathEl, Point, Shape, flatten};
use glyphcraft_pathops::{EraserTip, MAX_ERASER_WAY, eraser_step};
use serde_json::{Value, json};

use crate::event::{Key, KeyEvent, PointerEvent, PointerKind};
use crate::geometry::{dist, finite};
use crate::options::ToolOptions;
use crate::output::{Action, Invocation, Output, Overlay, OverlayKind};
use crate::tool::{Context, Tool};

/// Corners the circle is drawn with.
const CIRCLE: usize = 48;
/// Positions nearer than this many screen points to the last one kept are skipped.
const MIN_STEP: f64 = 1.5;
/// How closely the area follows the pointer, in screen points.
const FOLLOWS: f64 = 1.0;
/// How far a straight piece may lie from the curve it stands for when the eraser looks for what is under it, in font units.
const FLAT: f64 = 0.25;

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

    fn tip(&self) -> EraserTip {
        EraserTip { size: self.half * 2.0, square: self.square }
    }

    /// Whether it touches `p` on its way from `a` to `b`.
    fn touches(&self, a: Point, b: Point, p: Point) -> bool {
        let way = b - a;
        if !self.square {
            let len2 = way.hypot2();
            let t = if len2 > 0.0 { ((p - a).dot(way) / len2).clamp(0.0, 1.0) } else { 0.0 };
            return dist(a + way * t, p) < self.half;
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

/// The outlines the eraser may change.
struct Under {
    /// The shapes to name in the command; `None` for every path.
    shapes: Option<Vec<usize>>,
    closed: Vec<BezPath>,
    /// The outlines in straight pieces, those of lines too.
    pieces: Vec<(Point, Point)>,
}

impl Under {
    fn of(cx: &Context<'_>) -> Self {
        let mut out = Self { shapes: None, closed: Vec::new(), pieces: Vec::new() };
        if cx.scene.locked {
            return out;
        }
        let named = |shape: usize| cx.selection.shapes.contains(&shape) || cx.selection.points.iter().any(|(s, _)| *s == shape);
        let chosen = cx.scene.paths().any(|(shape, _)| named(shape));
        let mut shapes = Vec::new();
        for (shape, path) in cx.scene.paths().filter(|(shape, path)| !path.info.locked && (!chosen || named(*shape))) {
            let Ok(outline) = path.to_bez() else { continue };
            shapes.push(shape);
            let mut from = Point::ZERO;
            let mut start = Point::ZERO;
            flatten(&outline, FLAT, |el| {
                let to = match el {
                    PathEl::MoveTo(p) => {
                        (from, start) = (p, p);
                        return;
                    }
                    PathEl::LineTo(p) => p,
                    _ => start,
                };
                out.pieces.push((from, to));
                from = to;
            });
            if path.closed {
                out.closed.push(outline);
            }
        }
        out.shapes = (chosen || cx.scene.focus.is_some()).then_some(shapes);
        out
    }

    /// Whether `rubber` covers something at `at`: the inside of a shape, or a part of a line.
    fn covered(&self, rubber: Rubber, at: Point) -> bool {
        self.closed.iter().map(|path| path.winding(at)).sum::<i32>() != 0 || self.pieces.iter().any(|&(a, b)| rubber.touches(a, b, at))
    }

    /// Whether `rubber` covers something on its way from `a` to `b`.
    fn covered_on(&self, rubber: Rubber, a: Point, b: Point) -> bool {
        let looks = (dist(a, b) / rubber.half).ceil().clamp(1.0, 256.0) as u32;
        (0..=looks).any(|i| self.covered(rubber, a.lerp(b, f64::from(i) / f64::from(looks))))
    }
}

#[derive(Clone, Debug)]
struct Press {
    /// The positions the pointer passed.
    way: Vec<Point>,
    /// The area of that way, piece by piece.
    area: BezPath,
    /// The end of the straight way while `Shift` is held.
    straight: Option<Point>,
    /// Whether something was under the eraser on the way.
    covers: bool,
    /// Whether letting go now takes something away: on the straight way while there is one.
    takes: bool,
}

impl Press {
    fn start(&self) -> Point {
        self.way.first().copied().unwrap_or_default()
    }

    /// Goes on to `to`; with `straight` only the way from the start straight to there counts, across or up.
    fn go(&mut self, cx: &Context<'_>, under: &Under, to: Point, straight: bool) -> Point {
        let rubber = Rubber::of(cx.settings.options);
        let from = self.way.last().copied().unwrap_or(to);
        let far = dist(cx.view.to_screen(from), cx.view.to_screen(to)) >= MIN_STEP;
        if far && self.way.len() < MAX_ERASER_WAY {
            self.covers |= under.covered_on(rubber, from, to);
            self.area.extend(eraser_step(from, to, rubber.tip()));
            self.way.push(to);
        }
        let start = self.start();
        let d = to - start;
        self.straight = straight.then(|| if d.x.abs() >= d.y.abs() { Point::new(to.x, start.y) } else { Point::new(start.x, to.y) });
        self.takes = self.straight.map_or(self.covers, |end| under.covered_on(rubber, start, end));
        self.straight.unwrap_or(to)
    }

    fn erases(&self, cx: &Context<'_>, under: &Under) -> Option<Invocation> {
        let rubber = Rubber::of(cx.settings.options);
        if !self.takes {
            return None;
        }
        let way = self.straight.map_or_else(|| self.way.clone(), |end| vec![self.start(), end]);
        let mut params = cx.scene.target();
        if let Some(shapes) = &under.shapes {
            params.insert("shapes".into(), json!(shapes));
        }
        params.insert("way".into(), json!(way.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>()));
        params.insert("size".into(), json!(rubber.half * 2.0));
        params.insert("square".into(), json!(rubber.square));
        params.insert("tolerance".into(), json!(cx.view.units(FOLLOWS).clamp(0.05, 1000.0)));
        Some(Invocation::new("path.erase", Value::Object(params)))
    }
}

/// The Erase tool.
#[derive(Clone, Debug, Default)]
pub struct EraseTool {
    press: Option<Press>,
    /// The eraser where it is, and whether something is under it.
    shown: Option<(Rubber, Point, bool)>,
}

impl Tool for EraseTool {
    fn id(&self) -> &'static str {
        "erase"
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        let (rubber, under) = (Rubber::of(cx.settings.options), Under::of(cx));
        let mut at = ev.pos;
        let mut out = Output::default();
        match ev.kind {
            PointerKind::Down => {
                let area = eraser_step(at, at, rubber.tip());
                let covers = under.covered(rubber, at);
                self.press = Some(Press { way: vec![at], area, straight: None, covers, takes: covers });
                out = Output::handled();
            }
            PointerKind::Drag | PointerKind::Up => {
                if let Some(press) = &mut self.press {
                    at = press.go(cx, &under, ev.pos, ev.mods.shift);
                    out = Output::handled();
                }
                if ev.kind == PointerKind::Up
                    && let Some(invocation) = self.press.take().and_then(|press| press.erases(cx, &under))
                {
                    out = Output::with(Action::Run { invocation });
                }
            }
            PointerKind::Move | PointerKind::DoubleClick => {}
        }
        self.shown = Some((rubber, at, under.covered(rubber, at)));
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
        let Some((rubber, at, on)) = self.shown else { return Vec::new() };
        let sign = |takes: bool| if takes { OverlayKind::Erases } else { OverlayKind::Eraser };
        let area = self.press.as_ref().map(|press| {
            let path = press.straight.map_or_else(|| press.area.clone(), |end| eraser_step(press.start(), end, rubber.tip()));
            Overlay::Area { kind: sign(press.takes), path }
        });
        let ring = Overlay::Polygon { kind: sign(on), points: rubber.outline(at) };
        area.into_iter().chain([ring]).collect()
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Layer, Node, NodeKind, Path, Shape as Drawn};

    use super::*;
    use crate::{Modifiers, Scene, Selection, ToolSettings, View};

    const NONE: Modifiers = Modifiers::NONE;
    const SHIFT: Modifiers = Modifiers::SHIFT;

    /// Shape 0: a closed square of 100. Shape 1: the same, locked, 200 to the right. Shape 2: an open line from (400,0) to
    /// (500,0).
    fn layer() -> Layer {
        let mut layer = Layer::new("m01", 600.0);
        layer.shapes.push(Drawn::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        let mut locked = Path::rect(200.0, 0.0, 300.0, 100.0);
        locked.info.locked = true;
        layer.shapes.push(Drawn::Path(locked));
        layer.shapes.push(Drawn::Path(Path::new(false, vec![Node::new(400.0, 0.0, NodeKind::Line), Node::new(500.0, 0.0, NodeKind::Line)])));
        layer
    }

    /// What a press at the first position, a drag over the others and a release at the last one run.
    fn gesture(scene: &Scene<'_>, selection: &Selection, way: &[(f64, f64)], mods: Modifiers) -> Option<Value> {
        let mut tool = EraseTool::default();
        let cx = Context { scene, view: View::default(), selection, settings: ToolSettings::default() };
        let (first, last) = (way[0], way[way.len() - 1]);
        let mut out = tool.pointer(&cx, &PointerEvent::new(PointerKind::Down, first.0, first.1, mods));
        for at in &way[1..] {
            out.extend(tool.pointer(&cx, &PointerEvent::new(PointerKind::Drag, at.0, at.1, mods)));
        }
        assert!(out.actions.is_empty() && tool.busy(), "nothing goes before the release");
        out.extend(tool.pointer(&cx, &PointerEvent::new(PointerKind::Up, last.0, last.1, mods)));
        assert!(out.handled && !tool.busy());
        match &out.actions[..] {
            [] => None,
            [Action::Run { invocation }] if invocation.id == "path.erase" => Some(invocation.params.clone()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_click_and_a_drag_erase_what_the_eraser_covers() {
        let layer = layer();
        let mut scene = Scene::new("A", "m01", &layer);
        let none = Selection::new();
        // The eraser is 40 wide.
        let click = |scene: &Scene<'_>, x: f64, y: f64| gesture(scene, &none, &[(x, y)], NONE);
        assert_eq!(
            click(&scene, 115.0, 50.0),
            Some(json!({"glyph": "A", "layer": "m01", "way": [[115.0, 50.0]], "size": 40.0, "square": false, "tolerance": 1.0}))
        );
        for (x, y, why) in [(50.0, 50.0, "inside a shape"), (450.0, 15.0, "over a line")] {
            assert!(click(&scene, x, y).is_some(), "{why}");
        }
        for (x, y, why) in [(125.0, 50.0, "beside it"), (250.0, 50.0, "a locked path"), (450.0, 25.0, "beside a line")] {
            assert_eq!(click(&scene, x, y), None, "{why}");
        }
        let across = gesture(&scene, &none, &[(-50.0, 50.0), (150.0, 52.0)], NONE).unwrap();
        assert_eq!(across["way"], json!([[-50.0, 50.0], [150.0, 52.0]]), "a shape between two positions counts");
        let level = gesture(&scene, &none, &[(-50.0, 50.0), (40.0, 90.0), (150.0, 80.0)], SHIFT).unwrap();
        assert_eq!(level["way"], json!([[-50.0, 50.0], [150.0, 50.0]]));

        // Only the selected path, when one is selected; outside the focus nothing.
        let mut chosen = Selection::new();
        chosen.points.insert((2, 0));
        assert_eq!(gesture(&scene, &chosen, &[(50.0, 50.0)], NONE), None);
        assert_eq!(gesture(&scene, &chosen, &[(50.0, 50.0), (450.0, 0.0)], NONE).unwrap()["shapes"], json!([2]));
        scene.focus = Some(vec![2]);
        assert_eq!(click(&scene, 50.0, 50.0), None);
        assert_eq!(click(&scene, 400.0, 0.0).unwrap()["shapes"], json!([2]));
        scene.focus = None;
        scene.locked = true;
        assert_eq!(click(&scene, 50.0, 50.0), None, "a locked glyph");
    }

    #[test]
    fn the_pointer_and_the_area_show_what_goes_and_escape_erases_nothing() {
        let layer = layer();
        let scene = Scene::new("A", "m01", &layer);
        let selection = Selection::new();
        let options = ToolOptions { eraser: 20.0, eraser_square: true, ..Default::default() };
        let cx =
            Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings { options, ..ToolSettings::default() } };
        let mut tool = EraseTool::default();
        for (x, y, kind) in [(109.0, -9.0, OverlayKind::Erases), (111.0, 0.0, OverlayKind::Eraser), (250.0, 50.0, OverlayKind::Eraser)] {
            tool.pointer(&cx, &PointerEvent::new(PointerKind::Move, x, y, NONE));
            let corners = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)].map(|(dx, dy)| Point::new(x + dx, y + dy)).to_vec();
            assert_eq!(tool.overlays(), vec![Overlay::Polygon { kind, points: corners }]);
        }
        tool.pointer(&cx, &PointerEvent::new(PointerKind::Down, 0.0, 0.0, NONE));
        tool.pointer(&cx, &PointerEvent::new(PointerKind::Drag, 50.0, 0.0, NONE));
        let shown = tool.overlays();
        assert!(matches!(&shown[0], Overlay::Area { kind: OverlayKind::Erases, path } if path.bounding_box().x1 == 60.0), "{shown:?}");
        assert!(tool.key(&cx, &KeyEvent::press(Key::Escape, NONE)).handled);
        assert!(!tool.busy());
        assert!(tool.pointer(&cx, &PointerEvent::new(PointerKind::Up, 0.0, 0.0, NONE)).actions.is_empty());
    }

    #[test]
    fn over_the_edge_of_a_thick_stroke_nothing_shows_as_erased() {
        let mut layer = layer();
        if let Drawn::Path(line) = &mut layer.shapes[2] {
            line.info.attrs.stroke_width = Some(glyphcraft_model::Dimension::Number(100.0));
        }
        let scene = Scene::new("A", "m01", &layer);
        let selection = Selection::new();
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        let mut tool = EraseTool::default();
        // The eraser reaches 20 units; the stroke 50 to each side of its line.
        for (y, wanted) in [(40.0, OverlayKind::Eraser), (10.0, OverlayKind::Erases)] {
            tool.pointer(&cx, &PointerEvent::new(PointerKind::Down, 420.0, y, NONE));
            tool.pointer(&cx, &PointerEvent::new(PointerKind::Drag, 460.0, y, NONE));
            let shown = tool.overlays();
            let kinds = shown.iter().map(|o| match o {
                Overlay::Area { kind, .. } | Overlay::Polygon { kind, .. } => *kind,
                other => panic!("{other:?}"),
            });
            assert_eq!(kinds.collect::<Vec<_>>(), [wanted, wanted], "{y}");
            tool.cancel();
        }
    }
}
