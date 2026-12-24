//! How near two letters come to each other.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_spacing::profile::{Band, profiles};

use super::reading::{joined, to_left};
use super::values::{Pair, members};
use crate::places::shared::line::Side;
use crate::places::shared::store::{Drawn, View};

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
/// Most pairs of two groups that are compared.
const COMPARED: usize = 2_500;

/// The room beside the ink at each height: left of it, and right of it up to the letter's width.
struct Rooms {
    left: Vec<Option<f64>>,
    right: Vec<Option<f64>>,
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
        let make = || {
            let step = ((HIGH - LOW) * em / ROWS).max(1.0);
            let low = if deep { DEEP } else { LOW };
            let band = Band { bottom: low * em, top: HIGH * em };
            let (left, right) = match profiles(&letter.outline, band, step) {
                Ok((left, right)) => (left.samples, right.samples.iter().map(|x| x.map(|x| letter.width - x)).collect()),
                Err(_) => (Vec::new(), Vec::new()),
            };
            Rc::new(Rooms { left, right })
        };
        Rc::clone(kept.entry((letter.id, deep)).or_insert_with(make))
    }

    /// The distance between two letters that stand `kern` units wider than their widths say; 0 or less when they touch.
    /// `None` when one has no ink or they pass at different heights. `deep` measures further down.
    pub fn gap(&self, left: &Drawn, right: &Drawn, kern: f64, em: f64, deep: bool) -> Option<f64> {
        let (a, b) = (self.rooms(left, em, deep), self.rooms(right, em, deep));
        let step = ((HIGH - LOW) * em / ROWS).max(1.0);
        let mut least: Option<f64> = None;
        for (i, room) in a.right.iter().enumerate() {
            let Some(room) = room else { continue };
            let from = i.saturating_sub(AROUND);
            for (j, other) in b.left.iter().enumerate().skip(from).take(i + AROUND + 1 - from) {
                let Some(other) = other else { continue };
                let across = room + other + kern;
                let far = if i == j { across } else { across.max(0.0).hypot(i.abs_diff(j) as f64 * step) };
                least = Some(least.map_or(far, |l| l.min(far)));
            }
        }
        least
    }
}

/// A pair that shares its kerning with the held one.
#[derive(Clone, Debug)]
pub struct Kin {
    pub pair: Pair,
    pub gap: f64,
    pub value: f64,
    /// It has a value of its own.
    pub own: bool,
    /// The letters touch and should not: joined ones may.
    pub touch: bool,
}

/// Every pair of the two groups, the closest first; on a side that kerns alone only the letter itself. The second is
/// whether every letter was there: at a weight between two drawings they arrive one pass later.
pub fn kin(near: &Near, view: &View, pair: &Pair, alone: super::values::Alone) -> (Vec<Kin>, bool) {
    let of = |side: Side| if alone.has(side) { vec![Arc::clone(super::values::letter(pair, side))] } else { members(view, pair, side) };
    let (mut lefts, mut rights) = (of(Side::Left), of(Side::Right));
    // The groups stand with their plain letters first, so what goes beyond the limit are accented ones.
    while lefts.len().saturating_mul(rights.len()) > COMPARED {
        if lefts.len() > rights.len() {
            lefts.pop();
        } else {
            rights.pop();
        }
    }
    let em = view.em();
    let shared = view.kern(&pair.0, &pair.1);
    let deep = to_left(view, pair);
    let mut out = Vec::with_capacity(lefts.len() * rights.len());
    for l in &lefts {
        let left = view.get(l);
        for r in &rights {
            let value = view.kern(l, r);
            if let Some(gap) = near.gap(&left, &view.get(r), value, em, deep) {
                let pair = (Arc::clone(l), Arc::clone(r));
                let touch = gap <= 0.0 && !joined(&view.doc, &pair);
                out.push(Kin { pair, gap, value, own: (value - shared).abs() > 0.01, touch });
            }
        }
    }
    out.sort_by(|a, b| a.gap.total_cmp(&b.gap));
    let whole = view.weight().is_some_and(|w| w.drawn.is_some()) || out.len() == lefts.len() * rights.len();
    (out, whole)
}
