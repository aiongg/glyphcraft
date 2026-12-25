//! How near two letters come to each other.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use glyphcraft_spacing::profile::{Band, profiles};

use crate::places::shared::store::Drawn;

/// Heights a letter is measured at.
const ROWS: f64 = 72.0;
/// The heights, in parts of the em.
const LOW: f64 = -0.3;
const HIGH: f64 = 1.1;
/// Where the heights begin for letters read from right to left: Arabic ones go deep.
const DEEP: f64 = -0.7;
/// Rows above and below that count as near.
const AROUND: usize = 3;
/// Most profiles kept; past it they are made anew.
const KEPT: usize = 20_000;

/// The room beside the ink of a letter at each height: left of it, and right of it up to the letter's width.
pub struct Rooms {
    left: Vec<Option<f64>>,
    right: Vec<Option<f64>>,
    /// The least of each; without ink there is no end to it.
    least_left: f64,
    least_right: f64,
}

/// How far two heights lie apart.
fn step(em: f64) -> f64 {
    ((HIGH - LOW) * em / ROWS).max(1.0)
}

impl Rooms {
    /// Measures a letter, further down when it is `deep`.
    pub fn of(letter: &Drawn, em: f64, deep: bool) -> Rooms {
        let low = if deep { DEEP } else { LOW };
        let band = Band { bottom: low * em, top: HIGH * em };
        let (left, right): (Vec<Option<f64>>, Vec<Option<f64>>) = match profiles(&letter.outline, band, step(em)) {
            Ok((left, right)) => (left.samples, right.samples.iter().map(|x| x.map(|x| letter.width - x)).collect()),
            Err(_) => (Vec::new(), Vec::new()),
        };
        let least = |rooms: &[Option<f64>]| rooms.iter().flatten().copied().fold(f64::INFINITY, f64::min);
        let (least_left, least_right) = (least(&left), least(&right));
        Rooms { left, right, least_left, least_right }
    }

    /// [`Near::gap`] between this letter and `next` at its right.
    pub fn gap(&self, next: &Rooms, kern: f64, em: f64) -> Option<f64> {
        let step = step(em);
        let mut least: Option<f64> = None;
        for (i, room) in self.right.iter().enumerate() {
            let Some(room) = room else { continue };
            let from = i.saturating_sub(AROUND);
            for (j, other) in next.left.iter().enumerate().skip(from).take(i + AROUND + 1 - from) {
                let Some(other) = other else { continue };
                let across = room + other + kern;
                let far = if i == j { across } else { across.max(0.0).hypot(i.abs_diff(j) as f64 * step) };
                least = Some(least.map_or(far, |l| l.min(far)));
            }
        }
        least
    }

    /// The gap to `next` is no smaller than this, which costs much less to say.
    pub fn at_least(&self, next: &Rooms, kern: f64) -> f64 {
        self.least_right + next.least_left + kern
    }
}

/// The measured letters.
#[derive(Default)]
pub struct Near {
    /// By letter, and whether its deep parts are measured.
    kept: RefCell<HashMap<(u64, bool), Rc<Rooms>>>,
}

impl Near {
    fn rooms(&self, letter: &Drawn, em: f64, deep: bool) -> Rc<Rooms> {
        let mut kept = self.kept.borrow_mut();
        if kept.len() > KEPT {
            kept.clear();
        }
        Rc::clone(kept.entry((letter.id, deep)).or_insert_with(|| Rc::new(Rooms::of(letter, em, deep))))
    }

    /// The distance between two letters that stand `kern` units wider than their widths say; 0 or less when they touch.
    /// `None` when one has no ink or they pass at different heights. `deep` measures further down.
    pub fn gap(&self, left: &Drawn, right: &Drawn, kern: f64, em: f64, deep: bool) -> Option<f64> {
        self.rooms(left, em, deep).gap(&self.rooms(right, em, deep), kern, em)
    }
}
