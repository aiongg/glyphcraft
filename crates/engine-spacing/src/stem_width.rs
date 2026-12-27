//! Part of `stem_width`: what only this area uses of it.

pub use glyphcraft_engine_base::stem_width::*;

use glyphcraft_geom::{BezPath, Shape as _};

/// The usual room between the strokes that run up and down, in font units: the middle one of the narrowest gaps at several
/// heights. `None` for a letter without a gap there.
pub fn counter(outline: &BezPath) -> Option<f64> {
    let cut = Cut::of(outline, Strokes::Upright)?;
    let gaps = |row: &Vec<(f64, f64)>| row.iter().zip(row.iter().skip(1)).map(|(a, b)| b.0 - a.1).filter(|gap| *gap > 0.0).min_by(f64::total_cmp);
    middle(cut.stretches.iter().filter_map(gaps).collect())
}
