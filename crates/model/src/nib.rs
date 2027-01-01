//! The nib of a stroke: its angle and its tip (`docs/spec/03a-edit-view-drawing.md` § 17, *Nibs*).
//!
//! A stroke that states a height is drawn with a nib as wide as the stroke and as thick as that height; one that states none is
//! an even line. The angle and the tip have no model field and no known key in the reference format: they are native extra
//! entries of the path's attributes, which both source formats save. A stroke without them has a level, oval nib. One that states
//! its oval tip keeps its height where nodes and width points have widths of their own; without that it is even there.

use glyphcraft_geom::Affine;
use glyphcraft_plist::{Number, Str, Value};

use crate::{Dimension, Extra, Family, ShapeAttrs};

/// The native extra key of a nib's angle, in degrees counter-clockwise.
pub const ANGLE_KEY: &str = "nibAngle";
/// The native extra key of a nib's tip: `oval` or `flat`.
pub const TIP_KEY: &str = "nibTip";
/// Angles this near to a multiple of 90 degrees after a turn are that one.
const SAME_ANGLE: f64 = 1e-7;

/// The shape of a nib.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tip {
    /// Not stated: oval. A level one leaves a stroke with widths of its own at nodes even.
    #[default]
    Unstated,
    /// An ellipse.
    Oval,
    /// A rectangle.
    Flat,
}

impl Tip {
    /// The word it is stored as.
    fn name(self) -> Option<&'static str> {
        match self {
            Tip::Unstated => None,
            Tip::Oval => Some("oval"),
            Tip::Flat => Some("flat"),
        }
    }

    fn from_name(name: &str) -> Option<Tip> {
        [Tip::Oval, Tip::Flat].into_iter().find(|tip| tip.name() == Some(name))
    }
}

/// A nib, without its sides.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Nib {
    /// Degrees, counter-clockwise, from level.
    pub angle: f64,
    pub tip: Tip,
}

impl Nib {
    /// Level and with no stated tip: what a stroke that says nothing of its nib has.
    pub fn is_plain(&self) -> bool {
        *self == Nib::default()
    }

    pub fn is_flat(&self) -> bool {
        self.tip == Tip::Flat
    }

    /// Oval and with its sides level and upright.
    pub fn is_level_oval(&self) -> bool {
        self.angle == 0.0 && !self.is_flat()
    }
}

/// What a path is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// No stroke.
    Off,
    /// A stroke as wide in every direction.
    Even,
    Oval,
    Flat,
}

impl Kind {
    /// The kind of the stroke of `attrs`. A level nib as thick as it is wide whose tip is not stated is
    /// an even line.
    pub fn of(attrs: &ShapeAttrs) -> Kind {
        let number = |d: &Option<Dimension>| d.as_ref().and_then(Dimension::number);
        let width = number(&attrs.stroke_width);
        if attrs.stroke_width.is_none() || width.is_some_and(|width| width <= 0.0) {
            return Kind::Off;
        }
        let nib = stored(attrs);
        match () {
            _ if !has_one(attrs) => Kind::Even,
            _ if nib.is_flat() => Kind::Flat,
            _ if nib.is_plain() && width.is_some() && width == number(&attrs.stroke_height) => Kind::Even,
            _ => Kind::Oval,
        }
    }
}

/// The angle a nib begins with, in degrees.
pub const FIRST_ANGLE: f64 = 30.0;
/// How thick a nib begins, as a share of its width.
pub const FIRST_THICKNESS: f64 = 0.25;

/// Draws the stroke of `attrs` with `kind`. A nib on a path without one begins at [`FIRST_ANGLE`] and [`FIRST_THICKNESS`]; from
/// one nib to the other the numbers stay. The tip is stated, also where the stroke has that nib already. A path without a stroke gets one `start` wide. [`Kind::Off`] changes nothing here:
/// what goes with a stroke is more than a nib.
pub fn change(attrs: &mut ShapeAttrs, kind: Kind, start: f64) {
    let was = Kind::of(attrs);
    if kind == Kind::Off || (kind == Kind::Even && kind == was) {
        return;
    }
    if was == Kind::Off {
        attrs.stroke_width = Some(Dimension::Number(start));
    }
    if kind == Kind::Even {
        attrs.stroke_height = None;
        set(attrs, Nib::default());
        return;
    }
    if matches!(was, Kind::Off | Kind::Even) {
        let width = attrs.stroke_width.as_ref().and_then(Dimension::number).unwrap_or(start);
        let height = width * FIRST_THICKNESS;
        attrs.stroke_height = Some(Dimension::Number(if height >= 1.0 { height.round() } else { height }));
        set_angle(attrs, FIRST_ANGLE);
    }
    set_tip(attrs, if kind == Kind::Flat { Tip::Flat } else { Tip::Oval });
}

/// The angle and tip that `attrs` state, whether or not their stroke has a nib.
pub fn stored(attrs: &ShapeAttrs) -> Nib {
    let angle = attrs.extra.get(Family::Native, ANGLE_KEY).and_then(Value::as_num).map_or(0.0, |n| n.as_f64());
    let tip = attrs.extra.get(Family::Native, TIP_KEY).and_then(Value::as_str).and_then(Tip::from_name).unwrap_or_default();
    Nib { angle: if angle.is_finite() { angle } else { 0.0 }, tip }
}

/// Whether the stroke of `attrs` states a height, and so has a nib.
pub fn has_one(attrs: &ShapeAttrs) -> bool {
    attrs.stroke_height.is_some()
}

/// The nib the stroke of `attrs` is drawn with, its angle above −90 and at most 90 degrees: plain for an even line, and level for
/// an oval nib as wide as it is thick.
pub fn drawn(attrs: &ShapeAttrs) -> Nib {
    if !has_one(attrs) {
        return Nib::default();
    }
    let number = |d: &Option<Dimension>| d.as_ref().and_then(Dimension::number);
    let nib = stored(attrs);
    if !nib.is_flat() && number(&attrs.stroke_width) == number(&attrs.stroke_height) {
        return Nib::default();
    }
    Nib { angle: half_turn(nib.angle), ..nib }
}

/// `degrees` above −90 and at most 90: a nib looks the same after a half turn.
pub fn half_turn(degrees: f64) -> f64 {
    let angle = degrees.rem_euclid(180.0);
    if angle > 90.0 { angle - 180.0 } else { angle }
}

/// States the angle; 0 takes the entry away.
pub fn set_angle(attrs: &mut ShapeAttrs, degrees: f64) {
    match Number::float(degrees).filter(|_| degrees != 0.0) {
        Some(number) => attrs.extra.insert(Family::Native, ANGLE_KEY, Value::Number(number)),
        None => {
            attrs.extra.remove(Family::Native, ANGLE_KEY);
        }
    }
}

/// States the tip; [`Tip::Unstated`] takes the entry away.
pub fn set_tip(attrs: &mut ShapeAttrs, tip: Tip) {
    match tip.name() {
        Some(name) => attrs.extra.insert(Family::Native, TIP_KEY, Value::String(Str::from(name))),
        None => {
            attrs.extra.remove(Family::Native, TIP_KEY);
        }
    }
}

/// States that the tip is oval where nothing is stated.
pub fn state_tip(attrs: &mut ShapeAttrs) {
    if stored(attrs).tip == Tip::Unstated {
        set_tip(attrs, Tip::Oval);
    }
}

/// States both.
pub fn set(attrs: &mut ShapeAttrs, nib: Nib) {
    set_angle(attrs, nib.angle);
    set_tip(attrs, nib.tip);
}

/// Whether `key` is one of these entries and `value` one it can have.
pub fn is_value(key: &str, value: &Value) -> bool {
    match key {
        ANGLE_KEY => value.as_num().is_some_and(|n| n.as_f64().is_finite()),
        TIP_KEY => value.as_str().and_then(Tip::from_name).is_some(),
        _ => false,
    }
}

/// The entries of `extra` that are a nib's.
pub fn entries(extra: &Extra) -> impl Iterator<Item = (&'static str, &Value)> {
    [ANGLE_KEY, TIP_KEY].into_iter().filter_map(|key| Some((key, extra.get(Family::Native, key).filter(|v| is_value(key, v))?)))
}

/// The angle of a nib of `degrees` on a path that `map` transforms: turned with the path and mirrored with it. A scale or a slant
/// that keeps uprights upright leaves it.
pub fn turned(degrees: f64, map: Affine) -> f64 {
    let [a, b, c, d, ..] = map.as_coeffs();
    let size = [a, b, c, d].iter().map(|v| v.abs()).fold(0.0, f64::max);
    if !(size > 0.0 && size.is_finite()) {
        return degrees;
    }
    let mirrored = a * d - b * c < 0.0;
    let turn = if c.abs() <= 1e-12 * size { 0.0 } else { b.atan2(a).to_degrees() };
    if turn == 0.0 && !mirrored {
        return degrees;
    }
    let angle = half_turn(turn + if mirrored { -degrees } else { degrees });
    // What is left of the arithmetic of a turn is no part of an angle.
    let whole = (angle / 90.0).round() * 90.0;
    if (angle - whole).abs() <= SAME_ANGLE { half_turn(whole) } else { (angle * 1e9).round() / 1e9 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nib_turns_and_mirrors_with_its_path_and_keeps_its_angle_under_a_scale_or_slant() {
        let turn = |degrees: f64| Affine::rotate(degrees.to_radians());
        let mirror = Affine::scale_non_uniform(-1.0, 1.0);
        let cases = [
            (30.0, turn(20.0), 50.0),
            (30.0, turn(90.0), -60.0),
            (30.0, turn(180.0), 30.0),
            (30.0, mirror, -30.0),
            (30.0, Affine::scale_non_uniform(1.0, -1.0), -30.0),
            (30.0, turn(20.0) * mirror, -10.0),
            (30.0, Affine::scale_non_uniform(2.0, 0.5), 30.0),
            (30.0, Affine::new([1.0, 0.0, 0.3, 1.0, 5.0, 5.0]), 30.0),
            (0.0, turn(90.0), 90.0),
        ];
        for (angle, map, want) in cases {
            assert!((turned(angle, map) - want).abs() < 1e-6, "{angle} {map:?}: {}", turned(angle, map));
        }
    }
}
