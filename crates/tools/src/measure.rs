//! The Measurement tool (`L`): read-only coordinates and a ruler (`[[tool]] measurement`,
//! `docs/spec/03b` questions 9 and 10).
//!
//! | Gesture | Result |
//! |---|---|
//! | select the tool | the canvas labels every point and the deltas between on-curve nodes (`measure.coordinates`) |
//! | drag | a ruler from the press to the pointer; its ends snap unless `Ctrl` is held; the canvas labels its crossings (`measure.ruler`) |
//! | `Shift`+drag | the ruler stays level or upright, in a leaning master also along the slant or at right angles to it, whichever is nearest |
//! | press or drag, for Measure Sidebearings | the ruler lies over the whole width at that height ([`Measures::Sides`]) |
//! | `G` while dragging | a measurement guide along the ruler (`guide.add` and `guide.toggleMeasurement` as one step) |
//! | `Escape` | removes the ruler |
//! | `Cmd` held | the Select tool until it comes up ([`crate::toolbox`]) |
//!
//! `Cmd+Alt+Ctrl` held in another tool gives this tool until the keys come up.
//!
//! The ruler stays after the button comes up, until the next press or a tool change. The tool
//! changes nothing but the guide `G` asks for.

use glyphcraft_geom::{Point, Vec2};
use serde_json::{Value, json};

use crate::event::{Key, KeyEvent, PointerEvent, PointerKind};
use crate::geometry::{dist, finite};
use crate::options::Measures;
use crate::output::{Action, Invocation, Output, Overlay, OverlayKind};
use crate::snap::{Moving, snap};
use crate::tool::{Context, Tool};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Ruler {
    from: Point,
    to: Point,
    /// The pointer moved past the drag threshold.
    dragged: bool,
}

/// The Measurement tool.
#[derive(Clone, Debug, Default)]
pub struct MeasureTool {
    ruler: Option<Ruler>,
    /// The button is down.
    dragging: bool,
    /// The height at which the width of the glyph is measured, and the width ([`Measures::Sides`]).
    sides: Option<(f64, f64)>,
}

/// `p` moved onto the line through `a` that lies nearest to it: level, upright and, for a `slant` of sideways for one up
/// that is not 0, along the slant and at right angles to it.
fn lock(a: Point, p: Point, slant: f64) -> Point {
    let v = p - a;
    let square = if v.x.abs() >= v.y.abs() { Point::new(p.x, a.y) } else { Point::new(a.x, p.y) };
    if slant == 0.0 || !slant.is_finite() {
        return square;
    }
    let lean = Vec2::new(slant, 1.0) / slant.hypot(1.0);
    let across = Vec2::new(lean.y, -lean.x);
    let u = if v.dot(lean).abs() >= v.dot(across).abs() { lean } else { across };
    let leaning = a + u * v.dot(u);
    if dist(leaning, p) < dist(square, p) { leaning } else { square }
}

/// Where a ruler end lands: locked to a direction with `Shift`, else snapped unless `Ctrl` is held.
fn land(cx: &Context<'_>, from: Option<Point>, p: Point, shift: bool, ctrl: bool) -> Point {
    if let (Some(a), true) = (from, shift) {
        return lock(a, p, cx.scene.slant);
    }
    if ctrl {
        return p;
    }
    snap(cx.scene, &cx.view, p, &Moving::default(), cx.settings.snap_distance).point
}

/// The ruler's angle as a guide angle: degrees counter-clockwise from the x axis, 0 to 360.
fn guide_angle(from: Point, to: Point) -> f64 {
    (to.y - from.y).atan2(to.x - from.x).to_degrees().rem_euclid(360.0)
}

/// `command.batch` parameters that add a local guide along the ruler and make it a measurement
/// guide. The new guide's index is the number of local guides now, as `guide.add` appends.
pub fn guide_params(cx: &Context<'_>, from: Point, to: Point) -> Value {
    let index = cx.scene.local_guides().len();
    let mut add = cx.scene.target();
    add.insert("x".into(), json!(from.x));
    add.insert("y".into(), json!(from.y));
    add.insert("angle".into(), json!(guide_angle(from, to)));
    let mut toggle = cx.scene.target();
    toggle.insert("guide".into(), json!({"scope": "local", "index": index}));
    toggle.insert("on".into(), json!(true));
    json!({
        "label": "Add Measurement Guide",
        "steps": [
            {"command": "guide.add", "params": add},
            {"command": "guide.toggleMeasurement", "params": toggle},
        ],
    })
}

impl Tool for MeasureTool {
    fn id(&self) -> &'static str {
        "measurement"
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        if cx.settings.options.measure == Measures::Sides {
            self.ruler = None;
            self.dragging = matches!(ev.kind, PointerKind::Down | PointerKind::Drag);
            // The height is the options bar's: a press and a drag set it there.
            let height = if self.dragging { ev.pos.y.round() } else { cx.settings.options.measure_height };
            self.sides = Some((height, cx.scene.layer.width));
            return if self.dragging {
                Output::with(Action::Run { invocation: Invocation::new("tool.options", json!({"measureHeight": height})) })
            } else {
                Output::default()
            };
        }
        self.sides = None;
        match ev.kind {
            PointerKind::Down => {
                let at = land(cx, None, ev.pos, false, ev.mods.ctrl);
                self.ruler = Some(Ruler { from: at, to: at, dragged: false });
                self.dragging = true;
                Output::handled()
            }
            PointerKind::Drag | PointerKind::Up => {
                let Some(r) = self.ruler.as_mut().filter(|_| self.dragging) else { return Output::default() };
                r.to = land(cx, Some(r.from), ev.pos, ev.mods.shift, ev.mods.ctrl);
                if dist(cx.view.to_screen(r.from), cx.view.to_screen(ev.pos)) >= cx.settings.drag_threshold {
                    r.dragged = true;
                }
                if ev.kind == PointerKind::Up {
                    self.dragging = false;
                    if !r.dragged {
                        self.ruler = None;
                    }
                }
                Output::handled()
            }
            PointerKind::Move | PointerKind::DoubleClick => Output::default(),
        }
    }

    fn key(&mut self, cx: &Context<'_>, ev: &KeyEvent) -> Output {
        if !ev.pressed {
            return Output::default();
        }
        match ev.key {
            Key::Escape if self.ruler.is_some() => {
                self.ruler = None;
                self.dragging = false;
                Output::handled()
            }
            Key::Char('g') if self.dragging => match self.ruler {
                Some(r) if r.dragged && dist(r.from, r.to) > 0.0 => {
                    Output::with(Action::Run { invocation: Invocation::new("command.batch", guide_params(cx, r.from, r.to)) })
                }
                _ => Output::handled(),
            },
            _ => Output::default(),
        }
    }

    fn cancel(&mut self) -> Output {
        self.sides = None;
        self.ruler = None;
        self.dragging = false;
        Output::default()
    }

    fn busy(&self) -> bool {
        self.dragging
    }

    fn open(&self) -> bool {
        self.ruler.is_some()
    }

    fn overlays(&self) -> Vec<Overlay> {
        if let Some((height, width)) = self.sides {
            return vec![Overlay::Line { kind: OverlayKind::Ruler, from: Point::new(0.0, height), to: Point::new(width, height) }];
        }
        match self.ruler {
            Some(r) if r.dragged => vec![Overlay::Line { kind: OverlayKind::Ruler, from: r.from, to: r.to }],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::Layer;

    use super::*;
    use crate::event::Modifiers;
    use crate::options::ToolOptions;
    use crate::scene::Scene;
    use crate::selection::Selection;
    use crate::tool::ToolSettings;
    use crate::view::View;

    #[test]
    fn shift_locks_to_the_square_and_the_slant() {
        let a = Point::new(100.0, 100.0);
        let slant = 12f64.to_radians().tan();
        // Level, upright, along the slant and at right angles to it, each from a little beside.
        let lean = Vec2::new(slant, 1.0) * 500.0;
        let across = Vec2::new(1.0, -slant) * 500.0;
        assert_eq!(lock(a, Point::new(600.0, 103.0), slant), Point::new(600.0, 100.0));
        assert_eq!(lock(a, Point::new(103.0, 600.0), slant), Point::new(103.0 - 3.0, 600.0));
        assert!(dist(lock(a, a + lean + Vec2::new(3.0, 0.0), slant), a + lean) < 4.0);
        assert!(dist(lock(a, a - across + Vec2::new(0.0, 3.0), slant), a - across) < 4.0);
        let on_lean = lock(a, a + lean + Vec2::new(3.0, 0.0), slant) - a;
        assert!(on_lean.cross(lean).abs() < 1e-6);
        // An upright master keeps to level and upright.
        assert_eq!(lock(a, a + lean, 0.0), Point::new(100.0, 600.0));
    }

    #[test]
    fn over_the_sides_the_ruler_lies_where_one_presses() {
        let layer = Layer::new("m01", 600.0);
        let scene = Scene::new("H", "m01", &layer);
        let options = ToolOptions { measure: Measures::Sides, ..ToolOptions::default() };
        let selection = Selection::new();
        let cx =
            Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings { options, ..ToolSettings::default() } };
        let mut tool = MeasureTool::default();
        let out = tool.pointer(&cx, &PointerEvent { kind: PointerKind::Down, pos: Point::new(50.0, 320.4), mods: Modifiers::NONE });
        let set = Invocation::new("tool.options", json!({"measureHeight": 320.0}));
        assert_eq!(out.actions, [Action::Run { invocation: set }]);
        let line = Overlay::Line { kind: OverlayKind::Ruler, from: Point::new(0.0, 320.0), to: Point::new(600.0, 320.0) };
        assert_eq!(tool.overlays(), [line]);
    }
}
