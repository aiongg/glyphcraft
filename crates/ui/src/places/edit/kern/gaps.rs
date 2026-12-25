//! Measured pairs in the order of their gaps, and which of them the tab Collisions shows.

use std::sync::Arc;

use super::reading::joined;
use super::values::Pair;
use crate::places::shared::doc::Doc;

/// Most pairs kept: the closest ones.
pub const KEPT: usize = 50_000;
/// How far apart, in parts of the em, two letters stand near each other.
const NEAR: f64 = 0.03;

/// Which pairs the tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shows {
    #[default]
    Touching,
    Near,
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
    /// A pair with a larger gap than this is left out.
    pub far: f64,
}

impl Default for Gaps {
    fn default() -> Gaps {
        Gaps { lefts: Vec::new(), rights: Vec::new(), nearest: Vec::new(), cut: false, far: f64::INFINITY }
    }
}

impl Gaps {
    pub fn of(lefts: Vec<Arc<str>>, rights: Vec<Arc<str>>) -> Gaps {
        Gaps { lefts, rights, ..Gaps::default() }
    }

    /// Puts a pair among the others. They are in order after [`Gaps::settle`].
    pub fn add(&mut self, pair: Measured) {
        self.nearest.push(pair);
        if self.nearest.len() >= 2 * KEPT {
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
    }

    /// The places in [`Gaps::nearest`] of the pairs that `shows` asks for.
    pub fn shown(&self, shows: Shows, em: f64) -> Vec<usize> {
        let near = |far: f64| self.nearest.partition_point(|(gap, ..)| *gap <= far);
        match shows {
            Shows::Touching => {
                let close = self.nearest.iter().take(near(0.0)).enumerate();
                close.filter(|(_, (.., touches))| *touches).map(|(nth, _)| nth).collect()
            }
            Shows::Near => (0..near(em * NEAR)).collect(),
            Shows::All => (0..self.nearest.len()).collect(),
        }
    }

    /// How many are `shown`, with a sign when there are more than are kept.
    pub fn count(&self, shown: &[usize]) -> String {
        let more = self.cut && shown.last().is_some_and(|last| last + 1 == self.nearest.len());
        format!("{}{}", shown.len(), if more { "+" } else { "" })
    }

    pub fn pair(&self, nth: usize) -> Option<Pair> {
        let (_, left, right, _) = self.nearest.get(nth)?;
        Some((Arc::clone(self.lefts.get(*left)?), Arc::clone(self.rights.get(*right)?)))
    }
}

/// Whether two letters at this distance touch and should not: joined ones may.
pub fn touch(doc: &Doc, gap: Option<f64>, left: &Arc<str>, right: &Arc<str>) -> bool {
    gap.is_some_and(|gap| gap <= 0.0) && !joined(doc, &(Arc::clone(left), Arc::clone(right)))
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
}
