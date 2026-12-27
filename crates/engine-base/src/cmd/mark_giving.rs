//! Part of `cmd::mark_giving`: what more than one area uses of it.

use glyphcraft_geom::Point;
use glyphcraft_model::Shape;

/// How far a part or the width may be from where alignment has it before that counts: files round.
pub const ROUNDING: f64 = 1.0;

/// Whether two places are more than `by` from each other, across or up.
pub fn apart(a: Point, b: Point, by: f64) -> bool {
    (a.x - b.x).abs() > by || (a.y - b.y).abs() > by
}
