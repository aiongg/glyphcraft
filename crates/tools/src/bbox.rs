//! The selection's bounding box, its knobs, and the freehand transform drags the knobs share with
//! the Rotate and Scale tools.
//!
//! Gestures on the box, with the Select tool and `view.showBoundingBox` on (`boundingBox.scaleKnobs`,
//! `boundingBox.skewSides`, `boundingBox.rotateOutside`):
//!
//! | Gesture | Result |
//! |---|---|
//! | drag a knob | `transform.scale` about the opposite knob; a side knob scales one axis |
//! | `Shift` while dragging a knob | the same factor on both axes |
//! | `Alt` while dragging a knob | about the box centre |
//! | `Cmd` while dragging a side knob | `transform.slantRight` (top, bottom) or `transform.slantUp` (left, right): the opposite side stays, with `Alt` the box centre; a corner knob scales |
//! | drag from just outside the box | `transform.rotateCounterclockwise` about the knob opposite the grab position |
//! | `Alt` while rotating | about the box centre |
//! | `Shift` while rotating | steps of 90° |
//! | click just outside the box | what a click on empty canvas does: clear the selection |
//! | drag a knob of one selected smart component | `smartComponent.setValue` of its Width (horizontal) and Height (vertical) property; nothing on an axis without one |
//!
//! An object under the pointer in the band outside the box belongs to the Select tool.
//!
//! Every drag is one interaction. Its previews pass the fixed point as `origin` ([`FixedPoint::param`])
//! and the factors or the angle measured from the press, so each preview replaces the last one.
//!
//! The box is the one the engine measures for a box origin (`docs/spec/04-palette.md`): selected
//! nodes and handles, the curves of whole paths, the outlines of components, then anchors, guides
//! and annotations; for an empty selection (the whole layer), its shapes, or its anchors when it
//! has none. Here a component's outline is measured from its nodes and handles, which can give a
//! larger box than its curves, what is locked counts, and a path of one node brings in the font origin. The Rotate and Scale tools take their
//! point from the engine ([`FixedPoint::Found`]), so theirs is the one its commands go about.

use glyphcraft_geom::{Point, Rect, Shape as _};
use glyphcraft_model::{Node, Shape};
use serde::Serialize;
use serde_json::{Value, json};

use crate::event::{Modifiers, PointerEvent, PointerKind};
use crate::geometry::{dist, finite, near_box, usable};
use crate::hit::{Hit, pick_test};
use crate::output::{Action, Invocation, Output, Overlay, OverlayKind, badge_number, badge_percent};
use crate::scene::Scene;
use crate::selection::Selection;
use crate::tool::Context;

/// How far outside the selection the box and its knobs are drawn, in screen points, so the knobs
/// do not cover the selected nodes.
pub const KNOB_OFFSET: f64 = 6.0;
/// How far outside the drawn box a drag still rotates, in screen points.
pub const ROTATE_BAND: f64 = 16.0;
/// Largest scale a drag sends, in percent (the engine's limit).
const MAX_PERCENT: f64 = 1_000_000.0;
/// Factors and angles are rounded to this many parts per unit, so float noise does not reach the
/// font (a quarter turn is sent as exactly 90).
const PRECISION: f64 = 1e6;
/// The most a side knob skews, in degrees either way: short of the right angle, where the shear has no end.
const MAX_SKEW: f64 = 89.0;

/// One of the eight knobs, named by its place on the box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Knob {
    pub const ALL: [Knob; 8] = [Knob::TopLeft, Knob::Top, Knob::TopRight, Knob::Left, Knob::Right, Knob::BottomLeft, Knob::Bottom, Knob::BottomRight];

    /// Whether this is the knob in the middle of a side.
    pub fn is_side(self) -> bool {
        matches!(self, Knob::Top | Knob::Bottom | Knob::Left | Knob::Right)
    }

    /// The knob's direction from the box centre: −1, 0 or 1 on each axis (y grows upwards).
    pub fn side(self) -> (i8, i8) {
        match self {
            Knob::TopLeft => (-1, 1),
            Knob::Top => (0, 1),
            Knob::TopRight => (1, 1),
            Knob::Left => (-1, 0),
            Knob::Right => (1, 0),
            Knob::BottomLeft => (-1, -1),
            Knob::Bottom => (0, -1),
            Knob::BottomRight => (1, -1),
        }
    }

    /// The knob in direction `side`; `None` for the centre.
    pub fn from_side(side: (i8, i8)) -> Option<Knob> {
        Knob::ALL.into_iter().find(|k| k.side() == (side.0.signum(), side.1.signum()))
    }

    pub fn opposite(self) -> Knob {
        let (x, y) = self.side();
        Knob::from_side((-x, -y)).unwrap_or(self)
    }

    /// The knob's point on `r`. Centres are the mean of the two edges, as the engine computes a
    /// box origin.
    pub fn point_in(self, r: Rect) -> Point {
        let (x, y) = self.side();
        Point::new(coordinate(r.x0, r.x1, x), coordinate(r.y0, r.y1, y))
    }
}

fn coordinate(lo: f64, hi: f64, side: i8) -> f64 {
    match side {
        s if s < 0 => lo,
        0 => (lo + hi) / 2.0,
        _ => hi,
    }
}

/// The centre of `r`, as the engine's box origin `center`.
pub fn center(r: Rect) -> Point {
    Point::new((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)
}

/// One of the nine points of a selection's box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BoxPoint {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl BoxPoint {
    const NAMES: [(&'static str, BoxPoint); 9] = [
        ("topLeft", BoxPoint::TopLeft),
        ("top", BoxPoint::Top),
        ("topRight", BoxPoint::TopRight),
        ("left", BoxPoint::Left),
        ("center", BoxPoint::Center),
        ("right", BoxPoint::Right),
        ("bottomLeft", BoxPoint::BottomLeft),
        ("bottom", BoxPoint::Bottom),
        ("bottomRight", BoxPoint::BottomRight),
    ];

    pub fn parse(s: &str) -> Option<Self> {
        Self::NAMES.iter().find(|(n, _)| *n == s).map(|(_, b)| *b)
    }

    pub fn name(self) -> &'static str {
        Self::NAMES.iter().find(|(_, b)| *b == self).map_or("center", |(n, _)| n)
    }

    /// The point in `r`. Centres are computed as the mean of the two edges, so a box mapped onto
    /// itself (a mirror, a quarter turn) keeps the same centre to the last bit.
    pub fn point_in(self, r: Rect) -> Point {
        use BoxPoint::*;
        let x = match self {
            TopLeft | Left | BottomLeft => r.x0,
            Top | Center | Bottom => (r.x0 + r.x1) / 2.0,
            TopRight | Right | BottomRight => r.x1,
        };
        let y = match self {
            BottomLeft | Bottom | BottomRight => r.y0,
            Left | Center | Right => (r.y0 + r.y1) / 2.0,
            TopLeft | Top | TopRight => r.y1,
        };
        Point::new(x, y)
    }
}

/// An origin that each layer has a place of its own for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NamedOrigin {
    /// A point of the selection's box.
    Box(BoxPoint),
    /// A metric height, by its parameter name.
    Metric(&'static str),
    /// The center of the layer.
    Layer,
}

/// What the Rotate and Scale tools turn and scale about: the origin the shell keeps (`transform.setOrigin`). A drag, the ring
/// on the canvas and `selection.describe` all take the point from [`Self::at`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FixedPoint {
    /// A point of the box measured here, for a host that has no engine to find it.
    Box(BoxPoint),
    /// A place on the layer, whatever is selected.
    At(Point),
    /// Where the engine finds the origin for the selection, as its commands do; `None` with nothing to transform.
    Found(Option<Point>, NamedOrigin),
}

impl Default for FixedPoint {
    fn default() -> Self {
        Self::Box(BoxPoint::Center)
    }
}

impl FixedPoint {
    /// Where the point is for `selection` in `scene`. A placed point is there whatever is selected; any other is `None` with
    /// nothing to transform.
    pub fn at(self, scene: &Scene, selection: &Selection) -> Option<Point> {
        match self {
            Self::Box(point) => selection_box(scene, selection).map(|r| point.point_in(r)),
            Self::At(at) => Some(at),
            Self::Found(at, _) => at.filter(|p| finite(*p)),
        }
    }

    /// The `origin` parameter of the transform commands. A named origin goes by its name, so that a command that runs on
    /// several masters finds it in each.
    pub fn param(self) -> Value {
        match self {
            Self::Box(point) | Self::Found(_, NamedOrigin::Box(point)) => json!({"mode": "box", "boxPoint": point.name()}),
            Self::Found(_, NamedOrigin::Metric(metric)) => json!({"mode": "metrics", "metric": metric}),
            Self::Found(_, NamedOrigin::Layer) => json!({"mode": "layer"}),
            Self::At(at) => json!([at.x, at.y]),
        }
    }
}

/// The box of `selection` in `scene`; for an empty selection, the box of the whole layer.
pub fn selection_box(scene: &Scene, selection: &Selection) -> Option<Rect> {
    let layer = &scene.layer;
    let anchors = |names: Option<&Selection>| {
        glyphcraft_geom::bounds(layer.anchors.iter().filter(|a| names.is_none_or(|s| s.anchors.contains(&a.name))).map(|a| Point::new(a.x, a.y)))
    };
    if selection.is_empty() {
        let shapes = (0..layer.shapes.len()).filter_map(|i| shape_box(scene, i)).reduce(|a, b| a.union(b));
        return shapes.or_else(|| anchors(None));
    }
    // The points of a whole shape count through the shape's box.
    let points = glyphcraft_geom::bounds(
        selection.points.iter().filter(|(s, _)| !selection.shapes.contains(s)).filter_map(|&(s, n)| scene.node(s, n)).map(Node::point),
    );
    let shapes = selection.shapes.iter().filter_map(|&i| shape_box(scene, i)).reduce(|a, b| a.union(b));
    let guides = glyphcraft_geom::bounds(selection.guides.iter().filter_map(|g| {
        let list = match g.scope {
            crate::selection::GuideScope::Local => scene.local_guides(),
            crate::selection::GuideScope::Global => scene.global_guides,
        };
        list.get(g.index).map(|guide| scene.knob(g.scope, guide))
    }));
    let notes = glyphcraft_geom::bounds(selection.annotations.iter().filter_map(|&i| layer.info.annotations.get(i)).map(|a| Point::new(a.x, a.y)));
    [points, shapes, anchors(Some(selection)), guides, notes].into_iter().flatten().reduce(|a, b| a.union(b))
}

/// The box of the shape at `index`: a path's curves, a component's outline, an image's placement.
fn shape_box(scene: &Scene, index: usize) -> Option<Rect> {
    let dot = |p: Point| finite(p).then(|| Rect::from_points(p, p));
    match scene.layer.shapes.get(index)? {
        Shape::Path(p) => match p.to_bez() {
            Ok(b) if !b.elements().is_empty() => Some(b.bounding_box()).filter(|r| rect_finite(*r)),
            _ => glyphcraft_geom::bounds(p.nodes.iter().map(Node::point)),
        },
        Shape::Component(c) => match scene.components().iter().find(|g| g.shape == index) {
            Some(g) if !g.nodes.is_empty() => glyphcraft_geom::bounds(g.nodes.iter().chain(&g.handles).copied()),
            _ => dot(c.affine() * Point::ZERO),
        },
        Shape::Image(img) => dot(img.transform.affine() * Point::ZERO),
        Shape::Raw(_) => None,
    }
}

fn rect_finite(r: Rect) -> bool {
    [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite())
}

/// The box drawn with knobs for `selection`: shown when it holds more than one item or a whole
/// shape, and the box has some extent.
pub fn shown_box(scene: &Scene, selection: &Selection) -> Option<Rect> {
    if selection.len() < 2 && selection.shapes.is_empty() || nodes_in_line(scene, selection) {
        return None;
    }
    let r = selection_box(scene, selection)?;
    (rect_finite(r) && (r.width() > 0.0 || r.height() > 0.0)).then_some(r)
}

/// Whether nothing but nodes and handles is selected, all on one straight line: there the knobs would lie on them and take
/// their clicks.
fn nodes_in_line(scene: &Scene, selection: &Selection) -> bool {
    /// How far off the line, in font units, still counts as on it.
    const OFF: f64 = 0.5;
    if selection.points.len() != selection.len() || !selection.shapes.is_empty() {
        return false;
    }
    let points = || selection.points.iter().filter_map(|&(s, n)| scene.node(s, n)).map(Node::point);
    let Some(first) = points().next() else { return false };
    let far = points().max_by(|a, b| dist(first, *a).total_cmp(&dist(first, *b))).unwrap_or(first);
    let length = dist(first, far);
    length <= OFF || points().all(|p| (((far.x - first.x) * (p.y - first.y) - (far.y - first.y) * (p.x - first.x)) / length).abs() <= OFF)
}

/// `r` grown by [`KNOB_OFFSET`] screen points on each side: where the box and its knobs are drawn.
pub fn drawn_box(r: Rect, units_per_point: f64) -> Rect {
    let d = KNOB_OFFSET * units_per_point;
    Rect::new(r.x0 - d, r.y0 - d, r.x1 + d, r.y1 + d)
}

/// Where each knob is drawn, in font units. A flat box, such as that of a straight line, has no knobs in the middle of its
/// long sides: they would lie on the line and take every drag of it.
pub fn knob_points(r: Rect, units_per_point: f64) -> Vec<(Knob, Point)> {
    /// The least extent, in screen points, that is scaled by a knob of its own.
    const FLAT: f64 = 8.0;
    let outer = drawn_box(r, units_per_point);
    let shown = |knob: &Knob| match knob {
        Knob::Top | Knob::Bottom => r.height() >= FLAT * units_per_point,
        Knob::Left | Knob::Right => r.width() >= FLAT * units_per_point,
        _ => true,
    };
    Knob::ALL.into_iter().filter(shown).map(|k| (k, k.point_in(outer))).collect()
}

/// A percentage from a factor, rounded, within the engine's limit; 100 when it is not a number.
fn percent(factor: f64) -> f64 {
    let p = round(factor * 100.0);
    if p.is_finite() { p.clamp(-MAX_PERCENT, MAX_PERCENT) } else { 100.0 }
}

fn round(v: f64) -> f64 {
    (v * PRECISION).round() / PRECISION + 0.0
}

/// The factors that take `from` to `to` about `fixed`, on the axes `axes` turns on (others keep
/// 1). An axis where `from` lies within `min` of `fixed` keeps 1. `proportional`: both axes take
/// the factor that differs more from 1.
pub fn scale_factors(fixed: Point, from: Point, to: Point, axes: (bool, bool), proportional: bool, min: f64) -> (f64, f64) {
    let axis = |f: f64, a: f64, b: f64, on: bool| {
        let span = a - f;
        (on && span != 0.0 && span.abs() > min).then(|| (b - f) / span).filter(|v| v.is_finite())
    };
    let fx = axis(fixed.x, from.x, to.x, axes.0);
    let fy = axis(fixed.y, from.y, to.y, axes.1);
    if proportional {
        let s = match (fx, fy) {
            (Some(x), Some(y)) => {
                if (x - 1.0).abs() >= (y - 1.0).abs() {
                    x
                } else {
                    y
                }
            }
            (Some(v), None) | (None, Some(v)) => v,
            (None, None) => 1.0,
        };
        (s, s)
    } else {
        (fx.unwrap_or(1.0), fy.unwrap_or(1.0))
    }
}

/// The counter-clockwise angle in degrees, in (−180, 180], that turns `from` to `to` about
/// `pivot`. 0 when either lies on the pivot.
pub fn rotation_angle(pivot: Point, from: Point, to: Point) -> f64 {
    let (ax, ay) = (from.x - pivot.x, from.y - pivot.y);
    let (bx, by) = (to.x - pivot.x, to.y - pivot.y);
    let a = round((ax * by - ay * bx).atan2(ax * bx + ay * by).to_degrees());
    if a.is_finite() { a } else { 0.0 }
}

/// `angle` to the nearest multiple of `step` degrees.
pub fn snap_angle(angle: f64, step: f64) -> f64 {
    if step > 0.0 { (angle / step).round() * step + 0.0 } else { angle }
}

/// `transform.scale` of `selection` by the factors about `origin`.
pub fn scale_invocation(scene: &Scene, selection: &Selection, (fx, fy): (f64, f64), origin: FixedPoint) -> Invocation {
    let mut m = selection.targets(scene);
    m.insert("x".into(), json!(percent(fx)));
    m.insert("y".into(), json!(percent(fy)));
    m.insert("origin".into(), origin.param());
    Invocation::new("transform.scale", Value::Object(m))
}

/// The skew of `selection` that takes the side of `knob` from `from` along itself as far as `to` is, about `origin`:
/// `transform.slantRight` for the top and the bottom, `transform.slantUp` for the left and the right. A box without extent
/// across that side does not skew.
pub fn skew_invocation(scene: &Scene, selection: &Selection, knob: Knob, from: Point, to: Point, origin: Point) -> Invocation {
    let (id, along, across) = match knob.side() {
        (0, _) => ("transform.slantRight", to.x - from.x, from.y - origin.y),
        _ => ("transform.slantUp", to.y - from.y, from.x - origin.x),
    };
    let angle = if across == 0.0 { 0.0 } else { (along / across).atan().to_degrees() };
    let angle = if angle.is_finite() { round(angle.clamp(-MAX_SKEW, MAX_SKEW)) } else { 0.0 };
    let mut m = selection.targets(scene);
    m.insert("angle".into(), json!(angle));
    m.insert("origin".into(), FixedPoint::At(origin).param());
    Invocation::new(id, Value::Object(m))
}

/// `transform.rotateCounterclockwise` of `selection` by `degrees` about `origin`.
pub fn rotate_invocation(scene: &Scene, selection: &Selection, degrees: f64, origin: FixedPoint) -> Invocation {
    let mut m = selection.targets(scene);
    m.insert("angle".into(), json!(degrees));
    m.insert("origin".into(), origin.param());
    Invocation::new("transform.rotateCounterclockwise", Value::Object(m))
}

/// What a press on the box took hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    /// A knob: the drag scales, or skews.
    Knob(Knob),
    /// The band just outside the box, nearest this knob: the drag rotates about the opposite one.
    Outside(Knob),
}

/// What lies under `pos` on the box of the Select tool's selection: `None` when the box is not
/// showing or the pointer is elsewhere.
pub fn grab_at(cx: &Context<'_>, pos: Point) -> Option<(Rect, Grab)> {
    if !cx.settings.bounding_box || cx.scene.locked || !finite(pos) {
        return None;
    }
    let r = shown_box(cx.scene, cx.selection)?;
    let units = cx.view.units(1.0);
    let tolerance = cx.view.units(cx.settings.hit_tolerance);
    let nearest = knob_points(r, units)
        .into_iter()
        .map(|(k, at)| (k, dist(at, pos)))
        .filter(|(_, d)| d.is_finite() && *d <= tolerance)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((k, _)) = nearest {
        return Some((r, Grab::Knob(k)));
    }
    let outer = drawn_box(r, units);
    let inside = (outer.x0..=outer.x1).contains(&pos.x) && (outer.y0..=outer.y1).contains(&pos.y);
    if inside || !near_box(pos, (Point::new(outer.x0, outer.y0), Point::new(outer.x1, outer.y1)), ROTATE_BAND * units) {
        return None;
    }
    // An object in the band is the Select tool's to click or drag.
    if pick_test(cx.scene, &cx.view, pos, cx.settings.hit_tolerance, false).is_some() {
        return None;
    }
    let side = |v: f64, lo: f64, hi: f64| {
        if v < lo {
            -1
        } else if v > hi {
            1
        } else {
            0
        }
    };
    let k = Knob::from_side((side(pos.x, outer.x0, outer.x1), side(pos.y, outer.y0, outer.y1)))?;
    Some((r, Grab::Outside(k)))
}

/// The smart component the selection is, when it is exactly one.
fn smart_size<'s>(scene: &'s Scene, selection: &Selection) -> Option<&'s crate::SmartSize> {
    let items = selection.items();
    let [crate::selection::Item::Shape(shape)] = items.as_slice() else { return None };
    scene.smart_sizes.iter().find(|s| s.shape == *shape)
}

/// `smartComponent.setValue` for the box scaled by `factors`: the Width property for the
/// horizontal extent and the Height property for the vertical one, on the axes the knob moves.
/// Both at once go in one `command.batch`; `None` when the knob moves no axis with a property.
fn smart_invocation(scene: &Scene, smart: &crate::SmartSize, rect: Rect, (fx, fy): (f64, f64), (x, y): (bool, bool)) -> Option<Invocation> {
    let step = |axis: &crate::SmartAxis, size: f64| -> Option<Value> {
        let value = round(axis.value_for(size)?);
        Some(json!({"command": "smartComponent.setValue", "params": {
            "glyph": scene.glyph, "layer": scene.layer.id, "component": smart.shape, "property": axis.property, "value": value,
        }}))
    };
    let mut steps = Vec::new();
    if x && let Some(axis) = &smart.width {
        steps.extend(step(axis, rect.width() * fx));
    }
    if y && let Some(axis) = &smart.height {
        steps.extend(step(axis, rect.height() * fy));
    }
    match steps.len() {
        0 => None,
        1 => {
            let mut step = steps.pop()?;
            Some(Invocation::new("smartComponent.setValue", step.get_mut("params")?.take()))
        }
        _ => Some(Invocation::new("command.batch", json!({"label": "Set Smart Values", "steps": steps}))),
    }
}

/// A press or drag on the bounding box, handed over by the Select tool.
#[derive(Clone, Debug)]
pub struct BoxDrag {
    grab: Grab,
    /// The selection's box at the press; the previews change the font, not this.
    rect: Rect,
    down: Point,
    selection: Selection,
    started: bool,
    last_pos: Point,
    last_sent: Option<Invocation>,
}

impl BoxDrag {
    /// A press at `ev` that takes hold of the box, or `None`.
    pub fn press(cx: &Context<'_>, ev: &PointerEvent) -> Option<Self> {
        let (rect, grab) = grab_at(cx, ev.pos)?;
        Some(Self { grab, rect, down: ev.pos, selection: cx.selection.clone(), started: false, last_pos: ev.pos, last_sent: None })
    }

    pub fn grab(&self) -> Grab {
        self.grab
    }

    /// The fixed point for the modifiers `mods`.
    fn fixed(&self, mods: Modifiers) -> Point {
        let knob = match self.grab {
            Grab::Knob(k) | Grab::Outside(k) => k,
        };
        if mods.alt { center(self.rect) } else { knob.opposite().point_in(self.rect) }
    }

    fn invocation(&self, cx: &Context<'_>, pos: Point, mods: Modifiers) -> Option<Invocation> {
        let fixed = self.fixed(mods);
        match self.grab {
            Grab::Knob(k) => {
                let from = k.point_in(self.rect);
                let to = Point::new(from.x + pos.x - self.down.x, from.y + pos.y - self.down.y);
                if mods.cmd && k.is_side() {
                    return Some(skew_invocation(cx.scene, &self.selection, k, from, to, fixed));
                }
                let (sx, sy) = k.side();
                let factors = scale_factors(fixed, from, to, (sx != 0, sy != 0), mods.shift, 0.0);
                match smart_size(cx.scene, &self.selection) {
                    Some(smart) => smart_invocation(cx.scene, smart, self.rect, factors, (sx != 0, sy != 0)),
                    None => Some(scale_invocation(cx.scene, &self.selection, factors, FixedPoint::At(fixed))),
                }
            }
            Grab::Outside(_) => {
                let angle = rotation_angle(fixed, self.down, pos);
                let angle = if mods.shift { snap_angle(angle, 90.0) } else { angle };
                Some(rotate_invocation(cx.scene, &self.selection, angle, FixedPoint::At(fixed)))
            }
        }
    }

    /// The preview for the pointer at `pos`, when it differs from the last one sent.
    fn update(&mut self, cx: &Context<'_>, pos: Point, mods: Modifiers) -> Option<Invocation> {
        if !finite(pos) {
            return None;
        }
        self.last_pos = pos;
        let inv = self.invocation(cx, pos, mods)?;
        if self.last_sent.as_ref() == Some(&inv) {
            return None;
        }
        self.last_sent = Some(inv.clone());
        Some(inv)
    }

    fn label(&self, mods: Modifiers) -> &'static str {
        match self.grab {
            Grab::Knob(k) if mods.cmd && k.is_side() => "Skew",
            Grab::Knob(_) => "Scale",
            Grab::Outside(_) => "Rotate",
        }
    }

    fn drag(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        let mut out = Output::handled();
        if !self.started {
            if dist(cx.view.to_screen(self.down), cx.view.to_screen(ev.pos)) < cx.settings.drag_threshold {
                return out;
            }
            self.started = true;
            out.push(Action::Begin { label: self.label(ev.mods).into() });
        }
        if let Some(inv) = self.update(cx, ev.pos, ev.mods) {
            out.push(Action::Preview { invocation: inv });
        }
        out
    }

    fn up(mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        let mut out = Output::handled();
        if self.started {
            if let Some(inv) = self.update(cx, ev.pos, ev.mods) {
                out.push(Action::Preview { invocation: inv });
            }
            out.push(Action::Commit);
        } else if matches!(self.grab, Grab::Outside(_)) && !ev.mods.shift && !cx.selection.is_empty() {
            out.push(Action::Select { selection: Selection::new() });
        }
        out
    }

    /// The modifiers changed while the pointer stood still.
    pub fn modifiers(&mut self, cx: &Context<'_>, mods: Modifiers) -> Output {
        let mut out = Output::handled();
        if self.started
            && let Some(inv) = self.update(cx, self.last_pos, mods)
        {
            out.push(Action::Preview { invocation: inv });
        }
        out
    }

    fn cancel(self) -> Output {
        if self.started { Output::with(Action::Cancel) } else { Output::default() }
    }

    /// While dragging: beside the pointer, a knob's percentages and the new width and height, or
    /// the angle of a skew or of a turn from outside the box.
    pub fn overlays(&self) -> Vec<Overlay> {
        if !self.started {
            return Vec::new();
        }
        self.last_sent.as_ref().and_then(|inv| transform_badge(inv, self.last_pos, Some(self.rect))).into_iter().collect()
    }
}

/// The Select tool's hook: gives a pointer event to the box gesture in `slot`, or starts one. `None`
/// when the event is the Select tool's own.
pub fn route(slot: &mut Option<BoxDrag>, cx: &Context<'_>, ev: &PointerEvent) -> Option<Output> {
    if slot.is_none() {
        // Shift-click adds a node to the selection or takes it out, also where a knob lies over it.
        let node = || pick_test(cx.scene, &cx.view, ev.pos, cx.settings.hit_tolerance, true).is_some_and(|hit| matches!(hit.hit, Hit::Node { .. }));
        if ev.mods.shift && matches!(ev.kind, PointerKind::Down | PointerKind::DoubleClick) && node() {
            return None;
        }
        return match ev.kind {
            PointerKind::Down => {
                *slot = Some(BoxDrag::press(cx, ev)?);
                Some(Output::handled())
            }
            // A double click on a knob is two presses on it, not a node edit.
            PointerKind::DoubleClick => grab_at(cx, ev.pos).map(|_| Output::handled()),
            _ => None,
        };
    }
    match ev.kind {
        PointerKind::Drag => slot.as_mut().map(|d| d.drag(cx, ev)),
        PointerKind::Move => Some(Output::handled()),
        PointerKind::Up => slot.take().map(|d| d.up(cx, ev)),
        // A press without its release: the Select tool cancels the old gesture first.
        PointerKind::Down | PointerKind::DoubleClick => None,
    }
}

/// Ends the box gesture in `slot`, undoing its previews.
pub fn cancel(slot: &mut Option<BoxDrag>) -> Output {
    slot.take().map_or_else(Output::default, BoxDrag::cancel)
}

// ── The Rotate and Scale tools ─────────────────────────────────────────────────────────────────

/// What a freehand drag does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreeKind {
    Rotate,
    Scale,
}

#[derive(Clone, Debug)]
struct FreeDrag {
    down: Point,
    /// The fixed point, and where it is, taken at the press.
    fixed: FixedPoint,
    origin: Option<Point>,
    selection: Selection,
    started: bool,
    last_pos: Point,
    last_sent: Option<Invocation>,
}

/// The Rotate and Scale tools' shared state machine: a click places the reference point and makes it the origin of every
/// transformation (`transform.setOrigin` with `point`), a drag transforms the selection about that origin
/// ([`ToolSettings::origin`](crate::ToolSettings::origin)).
#[derive(Clone, Debug)]
pub struct Freehand {
    kind: FreeKind,
    drag: Option<FreeDrag>,
}

impl Freehand {
    pub fn new(kind: FreeKind) -> Self {
        Self { kind, drag: None }
    }

    /// The point a drag would transform about now.
    pub fn origin(&self, cx: &Context<'_>) -> Option<Point> {
        cx.settings.origin.at(cx.scene, cx.selection)
    }

    fn invocation(&self, cx: &Context<'_>, drag: &FreeDrag, origin: Point, pos: Point, mods: Modifiers) -> Invocation {
        let mut invocation = match self.kind {
            FreeKind::Rotate => {
                let mut angle = rotation_angle(origin, drag.down, pos);
                if mods.shift {
                    angle = snap_angle(angle, 90.0);
                }
                rotate_invocation(cx.scene, &drag.selection, angle, drag.fixed)
            }
            FreeKind::Scale => {
                let min = cx.view.units(cx.settings.drag_threshold);
                let factors = scale_factors(origin, drag.down, pos, (true, true), mods.shift, min);
                scale_invocation(cx.scene, &drag.selection, factors, drag.fixed)
            }
        };
        if cx.settings.options.transform_copy
            && let Some(params) = invocation.params.as_object_mut()
        {
            params.insert("copy".into(), json!(true));
        }
        invocation
    }

    fn update(&mut self, cx: &Context<'_>, pos: Point, mods: Modifiers) -> Option<Invocation> {
        let drag = self.drag.as_ref()?;
        let origin = drag.origin?;
        if !finite(pos) {
            return None;
        }
        let inv = self.invocation(cx, drag, origin, pos, mods);
        let drag = self.drag.as_mut()?;
        drag.last_pos = pos;
        if drag.last_sent.as_ref() == Some(&inv) {
            return None;
        }
        drag.last_sent = Some(inv.clone());
        Some(inv)
    }

    fn label(&self) -> &'static str {
        match self.kind {
            FreeKind::Rotate => "Rotate",
            FreeKind::Scale => "Scale",
        }
    }

    pub fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        match ev.kind {
            PointerKind::Move => Output::default(),
            PointerKind::Down | PointerKind::DoubleClick => {
                let mut out = self.cancel();
                out.handled = true;
                if ev.kind == PointerKind::Down {
                    // Hints alone are nothing to transform, and a command without targets would take the whole layer.
                    let something = cx.selection.is_empty() || selection_box(cx.scene, cx.selection).is_some();
                    let origin = self.origin(cx).filter(|_| something);
                    self.drag = Some(FreeDrag {
                        down: ev.pos,
                        fixed: cx.settings.origin,
                        origin,
                        selection: cx.selection.clone(),
                        started: false,
                        last_pos: ev.pos,
                        last_sent: None,
                    });
                }
                out
            }
            PointerKind::Drag => {
                let mut out = Output::handled();
                let Some(drag) = self.drag.as_mut() else { return Output::default() };
                if !drag.started {
                    let moved = dist(cx.view.to_screen(drag.down), cx.view.to_screen(ev.pos));
                    if moved < cx.settings.drag_threshold || cx.scene.locked || drag.origin.is_none() {
                        return out;
                    }
                    drag.started = true;
                    out.push(Action::Begin { label: self.label().into() });
                }
                if let Some(inv) = self.update(cx, ev.pos, ev.mods) {
                    out.push(Action::Preview { invocation: inv });
                }
                out
            }
            PointerKind::Up => {
                let mut out = Output::handled();
                let Some(started) = self.drag.as_ref().map(|d| d.started) else { return Output::default() };
                if started {
                    if let Some(inv) = self.update(cx, ev.pos, ev.mods) {
                        out.push(Action::Preview { invocation: inv });
                    }
                    out.push(Action::Commit);
                } else if usable(ev.pos) {
                    out.push(Action::Run {
                        invocation: Invocation::new("transform.setOrigin", json!({"mode": "reference", "point": [ev.pos.x, ev.pos.y]})),
                    });
                }
                self.drag = None;
                out
            }
        }
    }

    pub fn modifiers(&mut self, cx: &Context<'_>, mods: Modifiers) -> Output {
        let mut out = Output::default();
        if let Some(pos) = self.drag.as_ref().filter(|d| d.started).map(|d| d.last_pos)
            && let Some(inv) = self.update(cx, pos, mods)
        {
            out.push(Action::Preview { invocation: inv });
        }
        out
    }

    pub fn cancel(&mut self) -> Output {
        match self.drag.take() {
            Some(d) if d.started => Output::with(Action::Cancel),
            _ => Output::default(),
        }
    }

    pub fn busy(&self) -> bool {
        self.drag.is_some()
    }

    /// While dragging: a line from the fixed point to the pointer, and the angle or the
    /// percentages beside the pointer.
    pub fn overlays(&self) -> Vec<Overlay> {
        match &self.drag {
            Some(FreeDrag { started: true, origin: Some(origin), last_pos, last_sent, .. }) => {
                let mut out = vec![Overlay::Line { kind: OverlayKind::Hover, from: *origin, to: *last_pos }];
                out.extend(last_sent.as_ref().and_then(|inv| transform_badge(inv, *last_pos, None)));
                out
            }
            _ => Vec::new(),
        }
    }
}

/// The badge of a rotate, skew or scale preview with the pointer at `at`: the angle (`15°`), or the
/// two percentages (`120.0%/80.0%`) followed by the new width and height of `rect` when it is
/// given (`360×160`). `None` for any other command.
pub fn transform_badge(inv: &Invocation, at: Point, rect: Option<Rect>) -> Option<Overlay> {
    let number = |key: &str| inv.params.get(key).and_then(Value::as_f64);
    let text = match inv.id.as_str() {
        "transform.rotateCounterclockwise" | "transform.slantRight" | "transform.slantUp" => format!("{}°", badge_number(number("angle")?)),
        "transform.scale" => {
            let (px, py) = (number("x")?, number("y")?);
            let percents = format!("{}/{}", badge_percent(px), badge_percent(py));
            match rect {
                Some(r) => {
                    let (w, h) = ((r.width() * px / 100.0).abs(), (r.height() * py / 100.0).abs());
                    format!("{percents} {}×{}", badge_number(w), badge_number(h))
                }
                None => percents,
            }
        }
        _ => return None,
    };
    Some(Overlay::Badge { at, text })
}
