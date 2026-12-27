//! Part of `stem_width`: what only this area uses of it.

pub use glyphcraft_engine_base::stem_width::*;

use glyphcraft_geom::BezPath;

/// The usual room between the strokes that run up and down, in font units: the middle one of the narrowest gaps at several
/// heights. `None` for a letter without a gap there.
pub fn counter(outline: &BezPath) -> Option<f64> {
    let cut = Cut::of(outline, Strokes::Upright)?;
    let gaps = |row: &Vec<(f64, f64)>| row.iter().zip(row.iter().skip(1)).map(|(a, b)| b.0 - a.1).filter(|gap| *gap > 0.0).min_by(f64::total_cmp);
    middle(cut.stretches.iter().filter_map(gaps).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_geom::{Rect, Shape as _};

    fn rects(list: &[(f64, f64, f64, f64)]) -> BezPath {
        list.iter().flat_map(|r| Rect::new(r.0, r.1, r.2, r.3).to_path(0.1)).collect()
    }

    #[test]
    fn the_counter_is_the_room_between_the_stems() {
        // m has two counters and a bar over them; l has none.
        let m = rects(&[(50.0, 0.0, 130.0, 400.0), (250.0, 0.0, 330.0, 400.0), (460.0, 0.0, 540.0, 400.0), (50.0, 400.0, 540.0, 500.0)]);
        assert_eq!(counter(&m), Some(120.0));
        assert_eq!(counter(&rects(&[(50.0, 0.0, 130.0, 700.0)])), None);
    }
}
