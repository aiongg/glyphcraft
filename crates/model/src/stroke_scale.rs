//! How thick the strokes of a scaled component are drawn (`20.2.4`, *Scale Strokes*).
//!
//! A component has a share in percent, kept in its user data, which every source format saves. At 0,
//! the share of a component that states none, a stroke of its base glyph is as thick as there
//! however the component is scaled or slanted; at 100 it is scaled with the component, and the
//! values between interpolate. Turning, mirroring or moving a component changes no thickness.
//!
//! In numbers: the linear part `M` of the component's transform is a turn `R` (or a mirrored one)
//! after a stretch. The stroke is drawn along the transformed path with a pen that is that of the
//! base glyph under [`pen_of`] `= (1 − s) R + s M`, where `s` is the share. At 100 % this is the
//! stroke's outline under `M`.
//!
//! [`place_stroke`] writes the pen into a path: as its stroke's width and height where these can say
//! it, else as [`STROKE_PEN_KEY`] too, a matrix the stroker reads. Such a path is only in the font a
//! build or a drawing reads; a document gets the stroke's outline instead.

use std::borrow::Cow;
use std::collections::HashSet;

use glyphcraft_geom::Affine;
use glyphcraft_plist::{Array, Number, Value};

use crate::nib::{self, Nib};
use crate::node_width::{self, MAX_NODE_WIDTH};
use crate::pinned::{PinnedOutlines, draw_as_paths};
use crate::{Component, Dimension, Extra, Family, Font, Path, Shape, ShapeAttrs, Transform, width_points};

/// The key of a component's share in its user data, in percent.
pub const KEY: &str = "com.glyphcraft.scaleStrokes";
/// The native extra key of a pen that is no upright ellipse: the matrix `[a, b, c, d]` that the
/// stroke's own pen is transformed by, on a path; the whole pen of a component's strokes, on one
/// taken out of another component.
pub const STROKE_PEN_KEY: &str = "strokePen";
/// The stored code of an axis-aligned line cap, which looks different once it is turned.
const AXIS_ALIGNED_CAP: u8 = 4;
/// Two pens closer than this are the same.
const SAME_PEN: f64 = 1e-6;

impl Component {
    /// How much of the component's scale its strokes take, in percent from 0 to 100.
    pub fn scale_strokes(&self) -> f64 {
        let stored = self.info.user_data.get(KEY).and_then(Value::as_num).map_or(0.0, |n| n.as_f64());
        if stored.is_finite() { stored.clamp(0.0, 100.0) } else { 0.0 }
    }

    /// The share the component states, if it states one. Strokes take 0 without one, outlines 100.
    pub fn stated_scale_strokes(&self) -> Option<f64> {
        self.info.user_data.get(KEY).and_then(Value::as_num).map(|n| n.as_f64()).filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0))
    }

    /// States [`Component::stated_scale_strokes`], 0 included.
    pub fn state_scale_strokes(&mut self, percent: f64) {
        if let Some(number) = Number::float(percent.clamp(0.0, 100.0)) {
            self.info.user_data.0.insert(KEY, Value::Number(number));
        }
    }

    /// Sets [`Component::scale_strokes`]; 0 takes the value away.
    pub fn set_scale_strokes(&mut self, percent: f64) {
        match Number::float(percent.clamp(0.0, 100.0)).filter(|_| percent > 0.0) {
            Some(number) => self.info.user_data.0.insert(KEY, Value::Number(number)),
            None if self.info.user_data.get(KEY).is_some() => {
                self.info.user_data.0.retain(|key, _| key != KEY);
                self.info.tidy();
            }
            None => {}
        }
    }

    /// What the pen of a stroke in the base glyph is transformed by.
    pub fn stroke_pen(&self) -> Affine {
        stored_pen(&self.extra).unwrap_or_else(|| pen_of(self.affine(), self.scale_strokes()))
    }

    /// Whether a stroke in the base glyph is drawn otherwise than by placing its outline.
    pub fn keeps_strokes(&self) -> bool {
        !close(self.stroke_pen(), linear(self.affine()))
    }

    /// Whether the pen of the component is one its share cannot say ([`Component::take_out_of`]).
    pub fn has_own_pen(&self) -> bool {
        self.extra.get(Family::Native, STROKE_PEN_KEY).is_some()
    }

    /// Forgets the pen [`Component::take_out_of`] left.
    pub fn drop_own_pen(&mut self) {
        self.extra.remove(Family::Native, STROKE_PEN_KEY);
    }

    /// Places the component, one of the base glyph of another, as that one places it: `outer` is its
    /// transform and `pen` its [`Component::stroke_pen`]. The strokes stay as thick as they were
    /// drawn: by the share that says so, or by a pen of its own where none does.
    pub fn take_out_of(&mut self, outer: Affine, pen: Affine) {
        let wanted = linear(pen * self.stroke_pen());
        self.transform = Transform::Matrix((outer * self.affine()).as_coeffs());
        self.drop_own_pen();
        if same_pen(self.stroke_pen(), wanted) {
            return;
        }
        let was = self.scale_strokes();
        let none = pen_of(self.affine(), 0.0).as_coeffs();
        let all = linear(self.affine()).as_coeffs();
        let dot = |a: [f64; 6], b: [f64; 6]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        let less = |a: [f64; 6]| -> [f64; 6] { std::array::from_fn(|i| a.get(i).unwrap_or(&0.0) - none.get(i).unwrap_or(&0.0)) };
        let range = less(all);
        let share = dot(less(wanted.as_coeffs()), range) / dot(range, range);
        if share.is_finite() {
            self.set_scale_strokes((share * 1e8).round() / 1e6);
            if same_pen(self.stroke_pen(), wanted) {
                return;
            }
        }
        self.set_scale_strokes(was);
        store_pen(&mut self.extra, wanted);
    }
}

/// The pen of a component with `transform` whose strokes take `percent` of its scale.
pub fn pen_of(transform: Affine, percent: f64) -> Affine {
    let [a, b, c, d, ..] = transform.as_coeffs();
    let mirrored = a * d - b * c < 0.0;
    // The turn nearest to the transform, or the mirrored turn.
    let (x, y) = if mirrored { (a - d, b + c) } else { (a + d, b - c) };
    let length = x.hypot(y);
    let (x, y) = if length > 0.0 { (x / length, y / length) } else { (1.0, 0.0) };
    let [ta, tb, tc, td] = if mirrored { [x, y, y, -x] } else { [x, y, -y, x] };
    let share = percent / 100.0;
    let mix = |turn: f64, whole: f64| (1.0 - share) * turn + share * whole;
    Affine::new([mix(ta, a), mix(tb, b), mix(tc, c), mix(td, d), 0.0, 0.0])
}

fn linear(transform: Affine) -> Affine {
    let [a, b, c, d, ..] = transform.as_coeffs();
    Affine::new([a, b, c, d, 0.0, 0.0])
}

/// Whether pens `a` and the linear part of `b` are the same.
pub(crate) fn same_scale(a: Affine, b: Affine) -> bool {
    close(a, linear(b))
}

fn close(a: Affine, b: Affine) -> bool {
    a.as_coeffs().iter().zip(b.as_coeffs()).all(|(a, b)| (a - b).abs() <= SAME_PEN * a.abs().max(1.0))
}

/// Whether a round pen looks the same under both. An elliptical one, and an axis-aligned cap, may
/// be turned a little where a component slants a scaled one.
fn same_pen(a: Affine, b: Affine) -> bool {
    let shape = |pen: Affine| {
        let [a, b, c, d, ..] = pen.as_coeffs();
        Affine::new([a * a + c * c, a * b + c * d, 0.0, b * b + d * d, 0.0, 0.0])
    };
    close(shape(a), shape(b))
}

fn stored_pen(extra: &Extra) -> Option<Affine> {
    let items = &extra.get(Family::Native, STROKE_PEN_KEY)?.as_array()?.items;
    let [a, b, c, d] = items.as_slice() else { return None };
    let number = |v: &Value| v.as_num().map(|n| n.as_f64()).filter(|v| v.is_finite());
    Some(Affine::new([number(a)?, number(b)?, number(c)?, number(d)?, 0.0, 0.0]))
}

fn store_pen(extra: &mut Extra, pen: Affine) {
    let items: Option<Vec<Value>> = pen.as_coeffs().iter().take(4).map(|v| Number::float(*v).map(Value::Number)).collect();
    if let Some(items) = items {
        extra.insert(Family::Native, STROKE_PEN_KEY, Value::Array(Array { items, ..Array::default() }));
    }
}

/// The pen of a path that its stroke's width and height do not say ([`STROKE_PEN_KEY`]).
pub fn path_pen(attrs: &ShapeAttrs) -> Option<Affine> {
    stored_pen(&attrs.extra)
}

/// Sets [`path_pen`], or takes it away.
pub fn set_path_pen(attrs: &mut ShapeAttrs, pen: Option<Affine>) {
    match pen {
        Some(pen) => store_pen(&mut attrs.extra, pen),
        None => {
            attrs.extra.remove(Family::Native, STROKE_PEN_KEY);
        }
    }
}

/// Makes the stroke of `path`, whose nodes a component has just placed, the one drawn with `pen`,
/// the component's [`Component::stroke_pen`]. A path without a stroke, or whose stroke is an
/// expression, is left as it is.
pub fn place_stroke(path: &mut Path, pen: Affine) {
    let Some(width) = path.info.attrs.stroke_width.as_ref().and_then(Dimension::number).filter(|w| *w > 0.0) else { return };
    let height = match &path.info.attrs.stroke_height {
        None => None,
        Some(height) => match height.number() {
            Some(height) => Some(height),
            None => return,
        },
    };
    let mut pen = linear(pen * path_pen(&path.info.attrs).unwrap_or(Affine::IDENTITY));
    let size = pen.determinant().abs().sqrt();
    if !(size.is_finite() && size > 0.0) {
        return;
    }
    if pen.determinant() < 0.0 {
        // The same pen, seen from the other side of the path.
        pen *= Affine::scale_non_uniform(-1.0, 1.0);
        swap_sides(path);
        mirror_angles(path);
        if nib::has_one(&path.info.attrs) {
            let angle = nib::stored(&path.info.attrs).angle;
            nib::set_angle(&mut path.info.attrs, -angle);
        }
    }
    let own = node_width::has_any(path);
    let attrs = &mut path.info.attrs;
    // A stroke of changing width has a round pen and no axis-aligned cap.
    let aligned = [attrs.line_cap_start, attrs.line_cap_end].contains(&Some(AXIS_ALIGNED_CAP));
    let held = nib::drawn(attrs);
    let round = held.is_plain() && (own || (height.is_none_or(|h| h == width) && !aligned));
    let [a, b, c, d, ..] = pen.as_coeffs();
    let near = |x: f64, y: f64| (x - y).abs() <= SAME_PEN * size;
    let (across, up) = (a.hypot(c), b.hypot(d));
    // A nib that is turned or flat takes a turn and an even scale as its own; a level cut on the stroke would turn with it.
    let even = near(a, d) && near(b, -c) && (!aligned || own || held.is_flat() || near(b, 0.0));
    let (across, up, rest) = if !held.is_plain() && even {
        if !near(b, 0.0) {
            nib::set(attrs, Nib { angle: nib::turned(held.angle, pen), ..held });
        }
        (size, size, None)
    } else if held.is_plain() && round && near((a * b + c * d) / size, 0.0) && (!own || near(across, up)) {
        (across, up, None)
    } else if held.is_level_oval() && !own && near(b, 0.0) && near(c, 0.0) {
        (a.abs(), d.abs(), None)
    } else {
        (size, size, Some(Affine::new([a / size, b / size, c / size, d / size, 0.0, 0.0])))
    };
    // What is left of the arithmetic of a turn is no part of a width.
    let snap = |factor: f64| if (factor - 1.0).abs() <= SAME_PEN { 1.0 } else { factor };
    let (across, up) = (snap(across), snap(up));
    if across != 1.0 {
        attrs.stroke_width = Some(Dimension::Number(width * across));
    }
    if (up != 1.0 && height.is_some()) || (up - across).abs() > SAME_PEN {
        attrs.stroke_height = Some(Dimension::Number(height.unwrap_or(width) * up));
    }
    set_path_pen(attrs, rest);
    if own && across != 1.0 {
        let scaled = |sides: [f64; 2]| sides.map(|side| (side * across).min(MAX_NODE_WIDTH));
        for node in &mut path.nodes {
            if let Some(sides) = node_width::get(node) {
                // Sides within the limits are always taken.
                let _ = node_width::set(node, Some(scaled(sides)));
            }
            width_points::change_sides(node, scaled);
        }
    }
}

/// Turns `path` round without changing how its stroke is drawn.
pub fn turn_stroked(path: &mut Path) {
    path.reverse();
    if path.info.attrs.stroke_width.is_none() {
        return;
    }
    if !path.closed && path.info.attrs.line_cap_start != path.info.attrs.line_cap_end {
        let attrs = &mut path.info.attrs;
        std::mem::swap(&mut attrs.line_cap_start, &mut attrs.line_cap_end);
    }
    swap_sides(path);
}

/// A mirrored drawing turns every angle the other way.
fn mirror_angles(path: &mut Path) {
    for node in &mut path.nodes {
        if let Some(pen) = node_width::pen(node) {
            // The mirrored angle is within the limits too.
            let _ = node_width::set_pen(node, node_width::Pen { angle: -pen.angle, ..pen });
        }
        width_points::change_angles(node, |angle| -angle);
    }
}

/// Puts what the stroke has on the left of the path on the right.
fn swap_sides(path: &mut Path) {
    if let Some(position) = path.info.attrs.stroke_pos.as_ref().and_then(Dimension::number).filter(|p| *p != 0.0) {
        path.info.attrs.stroke_pos = Some(Dimension::Number(-position));
    }
    for node in &mut path.nodes {
        if let Some([left, right]) = node_width::get(node).filter(|[left, right]| left != right) {
            // Sides within the limits are always taken.
            let _ = node_width::set(node, Some([right, left]));
        }
        width_points::change_sides(node, |[left, right]| [right, left]);
    }
}

/// Whether the strokes that `c` draws have to be drawn by themselves: its base glyph, or a part of
/// it, has some on any layer, and placing their outlines would not give the thickness wanted.
pub fn is_restroked(font: &Font, c: &Component) -> bool {
    (c.keeps_strokes() && has_strokes(font, &c.glyph)) || crate::kept_outline::is_kept(font, c)
}

/// Whether `glyph` or a part of it has a closed path without a stroke on any layer.
pub fn has_outlines(font: &Font, glyph: &str) -> bool {
    holds(font, glyph, |shape| matches!(shape, Shape::Path(p) if crate::kept_outline::is_outline(p)))
}

/// Whether `glyph` or a part of it has a stroked path on any layer.
pub fn has_strokes(font: &Font, glyph: &str) -> bool {
    holds(font, glyph, is_stroked)
}

fn is_stroked(shape: &Shape) -> bool {
    matches!(shape, Shape::Path(p) if p.info.attrs.stroke_width.as_ref().is_some_and(|w| w.number().is_none_or(|w| w > 0.0)))
}

fn is_mask(shape: &Shape) -> bool {
    let attrs = match shape {
        Shape::Path(p) => &p.info.attrs,
        Shape::Component(c) => &c.info.attrs,
        Shape::Image(_) | Shape::Raw(_) => return false,
    };
    attrs.mask.is_some_and(|m| m != 0)
}

fn holds(font: &Font, glyph: &str, wanted: fn(&Shape) -> bool) -> bool {
    let mut seen = HashSet::from([glyph]);
    let mut todo = vec![glyph];
    while let Some(glyph) = todo.pop().and_then(|name| font.glyph(name)) {
        for shape in glyph.layers.iter().flat_map(|l| &l.shapes) {
            if wanted(shape) {
                return true;
            }
            if let Shape::Component(c) = shape
                && font.glyph(&c.glyph).is_some()
                && seen.insert(&c.glyph)
            {
                todo.push(&c.glyph);
            }
        }
    }
    false
}

/// `font` with the components whose strokes are drawn by themselves ([`is_restroked`]) as paths, on
/// every layer of the glyphs that have one, as [`crate::pinned::draw_pinned_components`] writes
/// pinned ones; borrowed when there are none. A mask and a component with one in it stay, for a
/// mask cuts only what is beside it in its own glyph.
pub fn draw_restroked_components(font: &Font) -> (Cow<'_, Font>, PinnedOutlines) {
    let wants = |s: &Shape| is_stroked(s) || matches!(s, Shape::Component(c) if c.keeps_outlines());
    if !font.glyphs.iter().any(|g| g.layers.iter().any(|l| l.shapes.iter().any(wants))) {
        return (Cow::Borrowed(font), PinnedOutlines::default());
    }
    draw_as_paths(font, |c, _| is_restroked(font, c) && !c.info.attrs.mask.is_some_and(|m| m != 0) && !holds(font, &c.glyph, is_mask))
}
