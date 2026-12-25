//! Measured pairs in the order of their gaps, and which of them the tab Collisions shows.

use std::sync::Arc;

use super::near::Near;
use super::reading::joined;
use super::values::Pair;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Kind;
use crate::places::shared::store::View;

/// Most pairs kept: the closest ones, and of those that stand far apart the widest ones.
pub const KEPT: usize = 50_000;
/// How far apart, in parts of the em, two letters stand near each other.
const NEAR: f64 = 0.03;
/// How much more than usual, in parts of the em, two letters far apart have between them at least.
const OVER: f64 = 0.05;
/// Most letters the usual distance is read from.
const SAMPLED: usize = 200;

/// Which pairs the tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shows {
    #[default]
    Touching,
    Near,
    Far,
    All,
}

/// A measured pair: its gap, the places of its letters in the two lists, and whether they touch and should not. Letters that
/// pass each other at different heights have no end to their gap.
pub type Measured = (f64, usize, usize, bool);

/// Pairs that were measured, the closest first.
pub struct Gaps {
    pub lefts: Vec<Arc<str>>,
    pub rights: Vec<Arc<str>>,
    pub nearest: Vec<Measured>,
    /// Some that stand further apart are left out.
    pub cut: bool,
    /// A pair with a larger gap than this is not among the closest ones.
    pub far: f64,
    /// The pairs with a larger gap than `apart_from`, the widest first. A place in [`Gaps::shown`] past those of
    /// `nearest` is one of these.
    pub apart: Vec<Measured>,
    /// From which gap on two letters stand far apart ([`far_from`]); without end while that is not looked for.
    pub apart_from: f64,
    /// Some that stand far apart are left out.
    pub apart_cut: bool,
}

impl Default for Gaps {
    fn default() -> Gaps {
        let (lefts, rights, nearest, apart) = Default::default();
        Gaps { lefts, rights, nearest, cut: false, far: f64::INFINITY, apart, apart_from: f64::INFINITY, apart_cut: false }
    }
}

impl Gaps {
    pub fn of(lefts: Vec<Arc<str>>, rights: Vec<Arc<str>>) -> Gaps {
        Gaps { lefts, rights, ..Gaps::default() }
    }

    /// Puts a pair among the others. They are in order after [`Gaps::settle`].
    pub fn add(&mut self, pair: Measured) {
        // Letters that pass each other have no distance to call far.
        if pair.0.is_finite() && pair.0 > self.apart_from {
            self.apart.push(pair);
        }
        self.nearest.push(pair);
        if self.nearest.len() >= 2 * KEPT || self.apart.len() >= 2 * KEPT {
            self.settle();
        }
    }

    /// Puts the pairs in order and leaves out what is over the limit.
    pub fn settle(&mut self) {
        self.nearest.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        self.cut |= self.nearest.len() > KEPT;
        self.nearest.truncate(KEPT);
        if self.nearest.len() == KEPT {
            self.far = self.nearest.last().map_or(f64::INFINITY, |(gap, ..)| *gap);
        }
        self.apart.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        self.apart_cut |= self.apart.len() > KEPT;
        self.apart.truncate(KEPT);
    }

    /// The places of the pairs that `shows` asks for, as [`Gaps::pair`] takes them.
    pub fn shown(&self, shows: Shows, em: f64) -> Vec<usize> {
        let near = |far: f64| self.nearest.partition_point(|(gap, ..)| *gap <= far);
        match shows {
            Shows::Touching => {
                let close = self.nearest.iter().take(near(0.0)).enumerate();
                close.filter(|(_, (.., touches))| *touches).map(|(nth, _)| nth).collect()
            }
            Shows::Near => (0..near(em * NEAR)).collect(),
            Shows::Far => (self.nearest.len()..self.nearest.len() + self.apart.len()).collect(),
            Shows::All => (0..self.nearest.len()).collect(),
        }
    }

    /// How many are `shown`, with a sign when there are more than are kept.
    pub fn count(&self, shown: &[usize]) -> String {
        let closest = self.nearest.len();
        let more = shown.last().is_some_and(|last| if *last < closest { self.cut && last + 1 == closest } else { self.apart_cut });
        format!("{}{}", shown.len(), if more { "+" } else { "" })
    }

    pub fn pair(&self, nth: usize) -> Option<Pair> {
        let pair = match nth.checked_sub(self.nearest.len()) {
            None => self.nearest.get(nth),
            Some(nth) => self.apart.get(nth),
        };
        let (_, left, right, _) = pair?;
        Some((Arc::clone(self.lefts.get(*left)?), Arc::clone(self.rights.get(*right)?)))
    }
}

/// Whether two letters at this distance touch and should not: joined ones may.
pub fn touch(doc: &Doc, gap: Option<f64>, left: &Arc<str>, right: &Arc<str>) -> bool {
    gap.is_some_and(|gap| gap <= 0.0) && !joined(doc, &(Arc::clone(left), Arc::clone(right)))
}

/// The gap from which two letters of the font stand much too far apart: twice what its letters usually have between
/// them without kerning, and at least [`OVER`] of the em more than that. Without ink to measure nothing is far.
pub fn far_from(near: &Near, view: &View) -> f64 {
    // Between two drawings the letters are made only after they were asked for.
    let view = match view.weight() {
        Some(weight) if weight.drawn.is_none() => view.at(view.doc.start),
        _ => view.clone(),
    };
    let letters = view.doc.order.entries.iter().filter(|e| matches!(e.kind, Kind::Upper | Kind::Lower | Kind::Letter));
    let mut gaps: Vec<f64> = letters
        .take(SAMPLED)
        .filter_map(|entry| {
            let letter = view.get(&entry.name);
            near.gap(&letter, &letter, 0.0, view.em(), false)
        })
        .collect();
    gaps.sort_unstable_by(f64::total_cmp);
    gaps.get(gaps.len() / 2).map_or(f64::INFINITY, |middle| {
        let usual = middle.max(0.0);
        (2.0 * usual).max(usual + view.em() * OVER)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn of_too_many_pairs_the_closest_are_kept() {
        let mut gaps = Gaps::default();
        for i in 0..3 * KEPT {
            let gap = (3 * KEPT - i) as f64;
            if gap > gaps.far {
                gaps.cut = true;
            } else {
                gaps.add((gap, i, 0, false));
            }
        }
        gaps.settle();
        assert_eq!((gaps.nearest.len(), gaps.nearest[0].0, gaps.nearest[KEPT - 1].0), (KEPT, 1.0, KEPT as f64));
        assert_eq!(gaps.count(&gaps.shown(Shows::All, 1000.0)), format!("{KEPT}+"));
        assert_eq!(gaps.count(&gaps.shown(Shows::Near, 1000.0)), "30");
    }

    #[test]
    fn of_the_pairs_far_apart_the_widest_come_first() {
        let mut gaps = Gaps { apart_from: 10.0, ..Gaps::default() };
        for (i, gap) in [5.0, 40.0, f64::INFINITY, 10.0, 90.0].into_iter().enumerate() {
            gaps.add((gap, i, 0, false));
        }
        gaps.settle();
        let shown = gaps.shown(Shows::Far, 1000.0);
        let (first, second) = (gaps.apart[0].0, gaps.apart[1].0);
        assert_eq!((shown, first, second, gaps.nearest.len()), (vec![5, 6], 90.0, 40.0, 5));
    }
}
