//! Part of `cmd::node::moving`: what more than one area uses of it.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;

use glyphcraft_geom::{Affine, Vec2, round_to_grid};
use glyphcraft_model::{Hint, LayerParts, Shape, hint_place};

use crate::params::Targets;

/// The target's points grouped by shape, with each segment's two end nodes added, leaving out
/// shapes that are moved whole.
pub fn points_by_shape(t: &Targets, parts: LayerParts) -> BTreeMap<usize, BTreeSet<usize>> {
    let mut out = super::group(&t.points);
    for (s, ends) in super::group(&t.segments) {
        let Some(path) = parts.path(s) else { continue };
        for seg in path.segments().iter().filter(|g| ends.contains(&g.end)) {
            out.entry(s).or_default().extend([seg.start, seg.end]);
        }
    }
    out.retain(|s, _| !t.shapes.contains(s));
    out
}

/// Moves the numbers that `hints` are stored as.
pub fn shift_hints(hints: &mut [Hint], d: Vec2, step: f64) {
    for hint in hints {
        // A move keeps every hint.
        let Ok(_) = hint_place::map(hint, Affine::translate(d), |v| Ok::<f64, Infallible>(round_to_grid(v, step)));
    }
}
