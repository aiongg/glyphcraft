//! The white between two glyphs as Auto Kern judges it. Auto Kern's own rules (targets, how far a value goes) are in
//! `glyphcraft_engine`'s `cmd/autokern/auto.rs`.
//!
//! [`white`] turns a side profile into the white at every height, counted from a vertical line (the origin for the left
//! side, the advance width for the right). Ink counts at the heights around it too, `slope` units further away per unit of
//! height: a serif, a full stop or the bar of a T limits the white near its own height, and heights without ink have a
//! value. [`gap`] is the harmonic mean over the rows of the white of two facing sides, each row counting at most `most`:
//! close rows count more, and a deep notch or counter counts only so far. [`closest`] is the smallest row.
//!
//! ```text
//! white(profile: &SideProfile, line: f64, slope: f64) -> Option<Vec<f64>>
//! gap(right: &[f64], left: &[f64], rows: Range<usize>, least: f64, most: f64) -> Option<f64>
//! closest(right: &[f64], left: &[f64]) -> Option<f64>
//! ```

use std::ops::Range;

use crate::profile::{Side, SideProfile};

/// The white between `profile` and the vertical line at `line`, one value per row; negative where ink crosses the line.
/// `None` without ink, or when `line` or `slope` is not a finite number (`slope` at least 0).
pub fn white(profile: &SideProfile, line: f64, slope: f64) -> Option<Vec<f64>> {
    if !(line.is_finite() && slope.is_finite() && slope >= 0.0) || profile.inked_rows() == 0 {
        return None;
    }
    let mut out: Vec<f64> = profile
        .samples
        .iter()
        .map(|s| match (s, profile.side) {
            (None, _) => f64::INFINITY,
            (Some(x), Side::Left) => x - line,
            (Some(x), Side::Right) => line - x,
        })
        .collect();
    // The nearest ink below, then above: two passes give the smallest over all rows.
    let rise = slope * profile.step;
    let mut nearest = f64::INFINITY;
    for w in &mut out {
        nearest = (nearest + rise).min(*w);
        *w = nearest;
    }
    nearest = f64::INFINITY;
    for w in out.iter_mut().rev() {
        nearest = (nearest + rise).min(*w);
        *w = nearest;
    }
    Some(out)
}

/// The harmonic mean of the white between two facing sides over `rows`, each row held between `least` (more than 0) and
/// `most`. `None` without rows, or when the two were not sampled over the same rows.
pub fn gap(right: &[f64], left: &[f64], rows: Range<usize>, least: f64, most: f64) -> Option<f64> {
    if right.len() != left.len() || !(least > 0.0 && least <= most && most.is_finite()) {
        return None;
    }
    let (right, left) = (right.get(rows.clone())?, left.get(rows)?);
    if right.is_empty() {
        return None;
    }
    let sum: f64 = right.iter().zip(left).map(|(r, l)| 1.0 / (r + l).clamp(least, most)).sum();
    Some(right.len() as f64 / sum).filter(|g| g.is_finite())
}

/// The smallest white between two facing sides over all their rows.
pub fn closest(right: &[f64], left: &[f64]) -> Option<f64> {
    if right.len() != left.len() {
        return None;
    }
    right.iter().zip(left).map(|(r, l)| r + l).reduce(f64::min).filter(|c| c.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(side: Side, samples: &[Option<f64>]) -> SideProfile {
        SideProfile { side, bottom: 5.0, step: 10.0, samples: samples.to_vec() }
    }

    #[test]
    fn ink_limits_the_white_at_the_heights_around_it() {
        // Ink 20 from the line in the lowest row only: 10 units of height further up it counts 20 more.
        let left = white(&side(Side::Left, &[Some(20.0), None, None, Some(30.0)]), 0.0, 2.0).unwrap();
        assert_eq!(left, [20.0, 40.0, 50.0, 30.0]);
        let right = white(&side(Side::Right, &[Some(480.0), None, None, Some(470.0)]), 500.0, 2.0).unwrap();
        assert_eq!(right, left, "the right side mirrors the left");
        assert_eq!(white(&side(Side::Left, &[None, None]), 0.0, 2.0), None);
        assert_eq!(white(&side(Side::Left, &[Some(1.0)]), 0.0, f64::NAN), None);
    }

    #[test]
    fn close_rows_count_more_and_deep_ones_only_so_far() {
        assert_eq!(gap(&[50.0; 4], &[50.0; 4], 0..4, 1.0, 500.0), Some(100.0));
        // 100 and 300: the harmonic mean is 150, the plain one 200.
        assert!((gap(&[50.0, 150.0], &[50.0, 150.0], 0..2, 1.0, 500.0).unwrap() - 150.0).abs() < 1e-9);
        assert_eq!(gap(&[1000.0], &[1000.0], 0..1, 1.0, 500.0), Some(500.0));
        assert_eq!(gap(&[-80.0], &[10.0], 0..1, 1.0, 500.0), Some(1.0), "overlapping ink counts as closed");
        assert_eq!(gap(&[1.0], &[1.0, 2.0], 0..1, 1.0, 500.0), None);
        assert_eq!(gap(&[1.0], &[1.0], 0..2, 1.0, 500.0), None);
        assert_eq!(gap(&[], &[], 0..0, 1.0, 500.0), None);
        assert_eq!(closest(&[50.0, 20.0], &[50.0, 30.0]), Some(50.0));
    }
}
