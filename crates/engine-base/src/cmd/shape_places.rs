//! Part of `cmd::shape_places`: what more than one area uses of it.

use glyphcraft_model::Shape;
use glyphcraft_model::attach::{self};

use super::*;

/// What the fitting takes for each unit of [`attach::fitting_cost`], in work units.
pub const FIT_WORK: usize = 20;

/// Takes `units` off `work`; false once it is spent, which is then 0.
pub fn spend(work: &mut usize, units: usize) -> bool {
    let left = work.checked_sub(units).filter(|left| *left > 0);
    *work = left.unwrap_or(0);
    left.is_some()
}
