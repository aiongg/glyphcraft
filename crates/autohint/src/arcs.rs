//! The extremes of the element ends along any stretch of a subpath, in constant time.
//!
//! otfautohint's `closeSegs` walks the path between two segments for every pair of stem values it
//! compares. The segment cap bounds the pairs but not the walk: elements too short to give a
//! segment lengthen it freely, so a glyph within every other limit could take minutes.

use crate::glyph::{Dim, GlyphData, PeRef};

/// Lowest and highest value of a stretch.
type Extremes = (f64, f64);

/// The end coordinates of a glyph's elements across one dimension, indexed for range extremes.
/// Valid while no element is added, removed or moved.
#[derive(Clone, Debug, Default)]
pub struct ArcExtremes {
    /// Per subpath, per level `k`: the extremes of the `2^k` elements from each element on.
    subpaths: Vec<Vec<Vec<Extremes>>>,
}

impl ArcExtremes {
    pub fn new(glyph: &GlyphData, dim: Dim) -> Self {
        let table = |ends: Vec<Extremes>| {
            let mut levels = vec![ends];
            let mut half = 1usize;
            while let Some(last) = levels.last().filter(|l| l.len() > half) {
                let next = last.iter().zip(last.iter().skip(half)).map(|(a, b)| (a.0.min(b.0), a.1.max(b.1))).collect();
                levels.push(next);
                half = half.saturating_mul(2);
            }
            levels
        };
        let end = |e: f64| (e, e);
        Self { subpaths: glyph.subpaths.iter().map(|sp| table(sp.iter().map(|pe| end(pe.e.o(dim))).collect())).collect() }
    }

    /// Whether every element end from `from` up to, not including, `to` lies between `low` and
    /// `high`, going round the subpath when `to` comes first; an empty stretch does.
    fn within(&self, subpath: usize, from: usize, to: usize, low: f64, high: f64) -> Option<bool> {
        let levels = self.subpaths.get(subpath)?;
        let n = levels.first()?.len();
        if from >= n || to >= n {
            return None;
        }
        let span = |a: usize, b: usize| -> Option<bool> {
            let Some(k) = b.checked_sub(a)?.checked_ilog2() else { return Some(true) };
            let level = levels.get(usize::try_from(k).ok()?)?;
            let (x, y) = (level.get(a)?, level.get(b.checked_sub(1usize << k)?)?);
            Some(x.0.min(y.0) >= low && x.1.max(y.1) <= high)
        };
        if from <= to { span(from, to) } else { Some(span(from, n)? && span(0, to)?) }
    }

    /// Whether one of the two ways round the subpath from element `a` to element `b` stays between
    /// `low` and `high`: forward the ends of `a` and of the elements before `b`, backward those of
    /// the elements between them. `None` when the table does not hold the elements.
    pub fn joined(&self, a: PeRef, b: PeRef, low: f64, high: f64) -> Option<bool> {
        if a.sub.is_some() || b.sub.is_some() {
            return None;
        }
        if a.subpath != b.subpath {
            return Some(false);
        }
        let n = self.subpaths.get(a.subpath)?.first()?.len();
        let after_b = (b.offset + 1).checked_rem(n)?;
        Some(self.within(a.subpath, a.offset, b.offset, low, high)? || self.within(a.subpath, after_b, a.offset, low, high)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glyph::{PathElement, Pt};

    #[test]
    fn both_ways_round_agree_with_a_walk() {
        let ys = [0.0, 3.0, 1.0, 9.0, 2.0, 2.5, 7.0];
        let n = ys.len();
        let sp = (0..n).map(|i| PathElement::line(Pt::new(0.0, ys[(i + n - 1) % n]), Pt::new(10.0, ys[i]))).collect();
        let glyph = GlyphData { subpaths: vec![sp], ..GlyphData::default() };
        let arcs = ArcExtremes::new(&glyph, Dim::H);
        for a in 0..n {
            for b in (0..n).filter(|b| *b != a) {
                for (low, high) in [(0.0, 3.0), (1.0, 9.0), (2.0, 7.0), (0.0, 9.0), (4.0, 5.0)] {
                    let ok = |i: usize| (low..=high).contains(&ys[i % n]);
                    let forward = (0..n).map(|k| a + k).take_while(|i| i % n != b).all(ok);
                    let backward = (1..n).map(|k| a + n - k).take_while(|i| i % n != b).all(ok);
                    let got = arcs.joined(PeRef::new(0, a), PeRef::new(0, b), low, high);
                    assert_eq!(got, Some(forward || backward), "{a} to {b} within {low}..{high}");
                }
            }
        }
        assert_eq!(arcs.joined(PeRef::new(0, 0), PeRef::new(1, 0), 0.0, 9.0), Some(false), "two subpaths never meet");
    }
}
