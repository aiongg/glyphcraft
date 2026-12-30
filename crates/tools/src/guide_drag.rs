//! The Select tool's guide gestures (`guides.knobAndSelection`, `guides.angleLock`,
//! `docs/spec/03a` § 20).
//!
//! | Gesture | Result |
//! |---|---|
//! | drag a guide's knob | `guide.setProperties` with the knob's new `x`, `y`, in one interaction; the knob snaps like a node unless `Ctrl` is held |
//! | drag a power guide's knob | the same with `guide.movePowerGuide`, which moves its linked nodes too |
//! | drag the guide elsewhere | `guide.setProperties` with a new `angle`: the guide turns about its knob, following the pointer |
//! | drag an angle-locked guide elsewhere | it moves, as a knob drag does |
//! | drag any guide elsewhere on a canvas with rulers ([`crate::Rulers`]) | it moves; one that lies or stands straight moves across itself only |
//! | drag a moving guide onto its ruler | `guide.remove`; it is back when the drag leaves the ruler again |
//! | `Shift` while a guide moves | it moves only sideways or only up and down, and snaps along that axis; in an italic also along the italic angle or at right angles to it |
//! | `Shift` while a guide turns | it lies or stands at a step of 45°, the italic angle or the right angle to it |
//! | double-click the knob | the guide turns by 90° (an angle-locked guide does not) |
//! | double-click the guide elsewhere | nothing more than a click: the guide is selected |
//!
//! A locked guide does none of these. Neither does a local guide of a locked glyph; a global
//! guide belongs to the master, so a glyph lock leaves it free.

use glyphcraft_geom::Point;
use glyphcraft_model::guide_data::{is_power_guide, keeps_angle};
use glyphcraft_model::{Guide, Layer};
use serde_json::{Map, Value, json};

use crate::event::Modifiers;
use crate::geometry::{Way, dist, finite, lock};
use crate::output::Invocation;
use crate::scene::Scene;
use crate::selection::{GuideRef, GuideScope};
use crate::snap::{HoldAxis, Moving, Snap, snap, snap_along};
use crate::tool::Context;

/// The dialog of a guide's properties, which a menu row opens; the shell registers it.
pub const PROPERTIES_DIALOG: &str = "dialog.guideProperties";

/// Closer to the knob than this (screen points), the pointer gives no usable angle.
const MIN_TURN_RADIUS: f64 = 1.0;

/// The guide at `r` in `scene`.
pub fn guide<'s>(scene: &'s Scene<'_>, r: GuideRef) -> Option<&'s Guide> {
    let list: &'s [Guide] = match r.scope {
        GuideScope::Local => scene.local_guides(),
        GuideScope::Global => scene.global_guides,
    };
    list.get(r.index)
}

/// Whether a gesture may change the guide: it is not locked, and a local one's glyph is not
/// locked either.
pub fn editable(scene: &Scene, r: GuideRef, g: &Guide) -> bool {
    !g.locked && (r.scope == GuideScope::Global || !scene.locked)
}

/// Whether `pos` (font units) is on the guide's knob.
pub fn on_knob(cx: &Context<'_>, scope: GuideScope, g: &Guide, pos: Point) -> bool {
    dist(cx.view.to_screen(cx.scene.knob(scope, g)), cx.view.to_screen(pos)) <= cx.settings.hit_tolerance
}

/// An angle in degrees, kept from 0 to 360 as the guide commands keep it.
fn norm_angle(a: f64) -> f64 {
    let r = a.rem_euclid(360.0);
    if r.is_finite() && r < 360.0 { r } else { 0.0 }
}

/// The angle of a guide that stands at the italic angle of a slant of `slant` sideways for one up, in degrees: kept to
/// thousandths, the angle of the master without the leftovers of the tangent.
pub fn italic_guide_angle(slant: f64) -> f64 {
    norm_angle((1f64.atan2(slant).to_degrees() * 1000.0).round() / 1000.0)
}

/// The angle `Shift` turns a guide to: the nearest of the steps of 45°, the italic angle and the right angle to it.
fn turn_to(a: f64, slant: f64) -> f64 {
    let step = (a / 45.0).round() * 45.0;
    let mut best = step;
    if slant != 0.0 && slant.is_finite() {
        let lean = italic_guide_angle(slant);
        for quarter in [0.0, 90.0, 180.0, 270.0] {
            let to = lean + quarter;
            if ((a - to + 180.0).rem_euclid(360.0) - 180.0).abs() < ((a - best + 180.0).rem_euclid(360.0) - 180.0).abs() {
                best = to;
            }
        }
    }
    norm_angle(best)
}

/// Whether a guide at `angle` degrees lies rather than stands.
pub fn lies(angle: f64) -> bool {
    let (sin, cos) = angle.to_radians().sin_cos();
    sin.abs() <= cos.abs()
}

/// The way a guide at `angle` degrees moves when it keeps its line's direction in view: up and down for one that lies
/// straight, sideways for one that stands straight.
fn across(angle: f64) -> Option<HoldAxis> {
    (angle.rem_euclid(90.0) == 0.0).then(|| if lies(angle) { HoldAxis::Vertical } else { HoldAxis::Horizontal })
}

/// The angle in degrees of the line from `from` to `to`.
fn heading(from: Point, to: Point) -> f64 {
    (to.y - from.y).atan2(to.x - from.x).to_degrees()
}

/// `{glyph, layer, guide}`: the address `guide.setProperties` takes.
fn target(scene: &Scene, r: GuideRef) -> Map<String, Value> {
    let mut m = scene.target();
    m.insert("guide".into(), json!({"scope": r.scope.as_str(), "index": r.index}));
    m
}

/// The sidebearing reference as `guide.setProperties` takes it.
fn relative_to(g: &Guide) -> &'static str {
    glyphcraft_model::guide_follow::reference(g).name()
}

/// The parameters the properties dialog opens with: the guide's address and its present
/// properties, named as `guide.setProperties` names them.
pub fn properties(scene: &Scene, r: GuideRef, g: &Guide) -> Map<String, Value> {
    let mut m = target(scene, r);
    m.insert("x".into(), json!(scene.knob(r.scope, g).x));
    m.insert("y".into(), json!(g.y));
    m.insert("angle".into(), json!(norm_angle(g.angle)));
    m.insert("angleLocked".into(), json!(g.angle_locked));
    m.insert("relativeTo".into(), json!(relative_to(g)));
    m.insert("measurement".into(), json!(g.show_measurement));
    m.insert("name".into(), json!(g.name.clone().unwrap_or_default()));
    m.insert("color".into(), json!(g.color.clone().unwrap_or_default()));
    m
}

/// What a double-click at `pos` on guide `r` runs: a quarter turn on the knob. `None` elsewhere on the guide, and when it
/// may not turn.
pub fn double_click(cx: &Context<'_>, r: GuideRef, pos: Point) -> Option<Invocation> {
    let g = guide(cx.scene, r)?;
    if !editable(cx.scene, r, g) || !on_knob(cx, r.scope, g, pos) || keeps_angle(g) || !g.angle.is_finite() {
        return None;
    }
    let mut params = target(cx.scene, r);
    params.insert("angle".into(), json!(norm_angle(g.angle + 90.0)));
    Some(Invocation::new("guide.setProperties", Value::Object(params)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Move,
    Turn,
}

/// A guide drag, from the press to the release.
#[derive(Clone, Debug)]
pub struct GuideDrag {
    guide: GuideRef,
    mode: Mode,
    down: Point,
    /// The point that snaps while moving: the knob, or the pressed point of the line.
    grab: Point,
    /// The knob and the angle at the press.
    knob: Point,
    angle: f64,
    pub last_pos: Point,
    last_sent: Option<(f64, f64, f64)>,
    /// The one way the guide moves, when its line was pressed.
    across: Option<HoldAxis>,
    /// It carries linked nodes along.
    power: bool,
    /// The drag is on the guide's ruler: the guide is taken out.
    gone: bool,
    pub snap: Option<Snap>,
}

impl GuideDrag {
    /// The drag a press at `pos` on guide `r` starts; `at` is the nearest point of the guide's
    /// line. `None` when the guide may not change.
    pub fn press(cx: &Context<'_>, r: GuideRef, pos: Point, at: Point) -> Option<Self> {
        let g = guide(cx.scene, r)?;
        let k = cx.scene.knob(r.scope, g);
        if !editable(cx.scene, r, g) || !finite(k) || !finite(pos) || !g.angle.is_finite() {
            return None;
        }
        let knob = on_knob(cx, r.scope, g, pos);
        let across = if knob || cx.settings.rulers.is_none() { None } else { across(g.angle) };
        let (mode, grab) = if knob {
            (Mode::Move, k)
        } else if keeps_angle(g) || cx.settings.rulers.is_some() {
            (Mode::Move, if finite(at) { at } else { pos })
        } else {
            (Mode::Turn, pos)
        };
        // A power guide carries its linked nodes along, which only `guide.movePowerGuide` does.
        let power = mode == Mode::Move && is_power_guide(g);
        Some(Self {
            guide: r,
            mode,
            down: pos,
            grab,
            knob: k,
            angle: g.angle,
            last_pos: pos,
            last_sent: None,
            across,
            power,
            gone: false,
            snap: None,
        })
    }

    /// The guide that is dragged.
    pub fn guide(&self) -> GuideRef {
        self.guide
    }

    /// Whether the drag is on the guide's ruler, which takes the guide out.
    pub fn gone(&self) -> bool {
        self.gone
    }

    /// What a badge beside the pointer says: where the guide is, or its angle while it turns.
    pub fn badge(&self) -> Option<String> {
        let (x, y, angle) = self.last_sent?;
        let number = crate::output::badge_number;
        Some(match self.mode {
            Mode::Turn => format!("{}°", number(angle)),
            Mode::Move => match across(angle) {
                Some(HoldAxis::Vertical) => number(y),
                Some(HoldAxis::Horizontal) => number(x),
                None => format!("{}, {}", number(x), number(y)),
            },
        })
    }

    /// The undo step's label.
    pub fn label(&self) -> &'static str {
        match self.mode {
            Mode::Move => "Move Guide",
            Mode::Turn => "Rotate Guide",
        }
    }

    /// Takes the drag to `pos` and returns the preview to run, when it differs from the last
    /// one. `Ctrl` suspends snapping; `Shift` holds a move to an axis.
    pub fn update(&mut self, cx: &Context<'_>, pos: Point, mods: Modifiers) -> Option<Invocation> {
        if !finite(pos) {
            return None;
        }
        self.last_pos = pos;
        if self.mode == Mode::Move && cx.settings.rulers.is_some_and(|r| r.take(self.angle, cx.view.to_screen(pos))) {
            self.snap = None;
            self.last_sent = None;
            if std::mem::replace(&mut self.gone, true) {
                return None;
            }
            let mut params = cx.scene.target();
            params.insert("guides".into(), json!([{"scope": self.guide.scope.as_str(), "index": self.guide.index}]));
            return Some(Invocation::new("guide.remove", Value::Object(params)));
        }
        // While it was taken out its address was another guide's.
        let own = (!std::mem::take(&mut self.gone)).then_some(self.guide);
        let mut params = target(cx.scene, self.guide);
        let sent = match self.mode {
            Mode::Move => {
                let to = Point::new(self.grab.x + pos.x - self.down.x, self.grab.y + pos.y - self.down.y);
                let held = (self.across.is_none() && mods.shift).then(|| lock(self.grab, to, cx.scene.slant));
                let axis = self.across.or_else(|| held.filter(|(way, _)| *way == Way::Square).map(|_| HoldAxis::of(self.grab, to)));
                let to = held.map_or_else(|| axis.map_or(to, |a| a.hold(self.grab, to)), |(_, at)| at);
                // Nothing snaps a guide held along the italic angle or at right angles to it: it would leave its line.
                let leaves = held.is_some() && axis.is_none();
                self.snap = if mods.ctrl || leaves { None } else { Some(snap_apart(cx, own, to, axis)) };
                let to = self.snap.as_ref().map_or(to, |s| s.point);
                let (x, y) = (self.knob.x + to.x - self.grab.x, self.knob.y + to.y - self.grab.y);
                if !(x.is_finite() && y.is_finite()) {
                    return None;
                }
                params.insert("x".into(), json!(x));
                params.insert("y".into(), json!(y));
                (x, y, self.angle)
            }
            Mode::Turn => {
                if dist(cx.view.to_screen(self.knob), cx.view.to_screen(pos)) < MIN_TURN_RADIUS {
                    return None;
                }
                // The pressed side of the knob follows the pointer, so the guide does not jump
                // when the drag starts.
                let mut a = norm_angle(self.angle + heading(self.knob, pos) - heading(self.knob, self.down));
                if mods.shift {
                    a = turn_to(a, cx.scene.slant);
                }
                params.insert("angle".into(), json!(a));
                (self.knob.x, self.knob.y, a)
            }
        };
        if self.last_sent == Some(sent) {
            return None;
        }
        self.last_sent = Some(sent);
        let id = if self.power { "guide.movePowerGuide" } else { "guide.setProperties" };
        Some(Invocation::new(id, Value::Object(params)))
    }
}

/// Snaps `p` as a node would snap, along `axis` only when there is one, except to the guide being
/// dragged, at `own` in the scene while the scene has it.
fn snap_apart(cx: &Context<'_>, own: Option<GuideRef>, p: Point, axis: Option<HoldAxis>) -> Snap {
    let (moving, distance) = (Moving::default(), cx.settings.snap_distance);
    let snap_in = |scene: &Scene<'_>| match axis {
        Some(axis) => snap_along(scene, &cx.view, p, axis, &moving, distance),
        None => snap(scene, &cx.view, p, &moving, distance),
    };
    let Some(r) = own.filter(|_| cx.scene.guides_shown) else { return snap_in(cx.scene) };
    match r.scope {
        GuideScope::Local => {
            let mut layer: Layer = (*cx.scene.layer).clone();
            if r.index < layer.info.guides.len() {
                layer.info.guides.remove(r.index);
            }
            snap_in(&with_parts(cx.scene, &layer, cx.scene.global_guides))
        }
        GuideScope::Global => {
            let mut globals = cx.scene.global_guides.to_vec();
            if r.index < globals.len() {
                globals.remove(r.index);
            }
            let mut without = with_parts(cx.scene, &cx.scene.layer, &globals);
            // The indices after the dragged guide move down by one.
            without.hidden_global_guides =
                cx.scene.hidden_global_guides.iter().filter(|&&i| i != r.index).map(|&i| if i > r.index { i - 1 } else { i }).collect();
            snap_in(&without)
        }
    }
}

/// `scene` with another layer and other global guides.
fn with_parts<'b>(scene: &Scene<'b>, layer: &'b Layer, globals: &'b [Guide]) -> Scene<'b> {
    let mut s = scene.clone();
    s.layer = std::borrow::Cow::Borrowed(layer);
    s.global_guides = globals;
    s
}
