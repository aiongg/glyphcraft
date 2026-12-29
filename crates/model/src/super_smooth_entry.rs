//! How a file whose format has no super-smooth nodes ([`crate::super_smooth`]) keeps them.
//!
//! Such a file has an ordinary smooth node at the effective place, which every program draws as we
//! do, and beside it an [`Entry`] under [`KEY`] in the node's own data: where the node was drawn,
//! where the file has it, and that it was a corner if it was. As a property-list dictionary:
//! `drawn` and `place`, two numbers each, and `smooth` = 0 for a corner.
//!
//! Reading gives the node its mark and its drawn place back while the file still says what it said
//! when it was written ([`Entry::restore`]). In a file that another program changed, the node is the
//! ordinary one that program left.

use glyphcraft_geom::Point;
use glyphcraft_plist::{Array, Dict, Number, Value};

use crate::{Path, in_range};

/// The key of a node's entry in its user data (`.glyphs`) or its object lib (UFO 3).
pub const KEY: &str = "com.glyphcraft.superSmooth";

/// How far apart two places may be and count as one, in font units: a program that writes
/// coordinates with two or three decimals changes nothing by it.
pub const TOLERANCE: f64 = 0.02;

const DRAWN: &str = "drawn";
const PLACE: &str = "place";
const SMOOTH: &str = "smooth";

/// What a file keeps of one super-smooth node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub drawn: Point,
    /// Where the file has the node: the effective place, or the drawn one when it has none.
    pub place: Point,
    /// The node was drawn as a corner, and the file has it as a smooth node.
    pub corner: bool,
}

fn near(a: Point, b: Point) -> bool {
    (a - b).hypot() <= TOLERANCE
}

fn point_value(p: Point) -> Option<Value> {
    // Adding zero makes a negative zero, which reads back as the other one, a positive one.
    let number = |v: f64| Number::float(v + 0.0).map(Value::Number);
    Some(Value::Array(Array { items: vec![number(p.x)?, number(p.y)?], ..Default::default() }))
}

fn point_of(v: &Value) -> Option<Point> {
    let number = |v: &Value| v.as_num().map(|n| n.as_f64()).filter(|n| in_range(*n));
    match v.as_array()?.items.as_slice() {
        [x, y] => Some(Point::new(number(x)?, number(y)?)),
        _ => None,
    }
}

impl Entry {
    /// The entry of the node `at` of `path`, which has its nodes as they are drawn. `None` for a
    /// node that is not super-smooth.
    pub fn of(path: &Path, at: usize) -> Option<Self> {
        let node = path.nodes.get(at).filter(|n| n.is_super_smooth())?;
        let effective = path.effective_place(at).ok();
        Some(Self { drawn: node.point(), place: effective.unwrap_or(node.point()), corner: effective.is_some() && !node.smooth })
    }

    /// The entry as the file has it. `None` when a coordinate is not finite.
    pub fn to_value(self) -> Option<Value> {
        let mut d = Dict::new();
        d.insert(DRAWN, point_value(self.drawn)?);
        d.insert(PLACE, point_value(self.place)?);
        if self.corner {
            d.insert(SMOOTH, Value::Number(Number::int(0)));
        }
        Some(Value::Dict(d))
    }

    /// The entry `v` holds; `None` when it is not one: a part is missing or of another type, or a
    /// coordinate is not finite or beyond [`crate::MAX_COORDINATE`]. Other keys are ignored.
    pub fn from_value(v: &Value) -> Option<Self> {
        let d = v.as_dict()?;
        let smooth = match d.get(SMOOTH) {
            None => true,
            Some(Value::Bool(b)) => *b,
            Some(v) => match v.as_num()?.as_f64() {
                0.0 => false,
                1.0 => true,
                _ => return None,
            },
        };
        Some(Self { drawn: point_of(d.get(DRAWN)?)?, place: point_of(d.get(PLACE)?)?, corner: !smooth })
    }

    /// Makes the node `at` of `path`, a path as the file has it, super-smooth again and puts it
    /// where it was drawn. `false`, with nothing changed, when the file no longer agrees with the
    /// entry: the node is not at [`Entry::place`], or the outline would not pass it there, because
    /// a handle or a neighbouring segment is another one now.
    pub fn restore(self, path: &mut Path, at: usize) -> bool {
        let Some(node) = path.nodes.get_mut(at).filter(|n| near(n.point(), self.place)) else { return false };
        // Where the outline passes is worked out from the drawn node, so it goes back there first.
        let (x, y) = (node.x, node.y);
        (node.x, node.y) = (self.drawn.x, self.drawn.y);
        let agrees = match path.effective_place(at) {
            Ok(effective) => near(effective, self.place),
            Err(_) => self.place == self.drawn,
        };
        let Some(node) = path.nodes.get_mut(at) else { return false };
        if !agrees {
            (node.x, node.y) = (x, y);
            return false;
        }
        node.smooth &= !self.corner;
        node.set_super_smooth(true);
        curves_to_drawn(path, at);
        true
    }
}

/// Moves the interpolation curves of the super-smooth node `at` from where a file has them, which
/// is beside the effective place, to where they belong beside the drawn node. What
/// [`crate::Node::move_to`] did to them when the path was resolved is undone exactly, so the file
/// is written the same again.
pub fn curves_to_drawn(path: &mut Path, at: usize) {
    if !path.nodes.get(at).is_some_and(|n| n.is_super_smooth() && !n.info.hoi.is_empty()) {
        return;
    }
    let Ok(effective) = path.effective_place(at) else { return };
    let Some(node) = path.nodes.get_mut(at) else { return };
    let by = effective - node.point();
    for axis in &mut node.info.hoi.0 {
        if let Some((x, y)) = axis.curve.position_mut() {
            *x = before(*x, by.x);
            *y = before(*y, by.y);
        }
    }
}

/// The number that gives `moved` when `by` is added. Several may, by rounding; one with few
/// decimals is taken for the one that was there.
fn before(moved: f64, by: f64) -> f64 {
    let exact = moved - by;
    let short = (exact * 1e6).round() / 1e6;
    [short, exact, exact.next_up(), exact.next_down()].into_iter().find(|v| v + by == moved).unwrap_or(exact)
}

#[cfg(test)]
#[path = "super_smooth_entry_tests.rs"]
mod tests;
