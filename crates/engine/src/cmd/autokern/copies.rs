//! Letters that look exactly like another one, as the Cyrillic А like the Latin A: in the groups of `kerning.buildGroups`
//! they go with that one, whatever else is alike.

use std::collections::HashMap;

use glyphcraft_model::{Component, Font, Glyph, MAX_COMPONENT_DEPTH, Master, Shape};
use glyphcraft_spacing::kerning::GroupSide;

use super::shapes::Candidate;

/// The glyph that `glyph` is a copy of: in every master `glyph` has nothing but that one as a component, as it is and at
/// most moved sideways.
pub fn copy_of<'g>(font: &Font, glyph: &'g Glyph) -> Option<&'g str> {
    let part = |master: &Master| match glyph.layer(&master.id)?.shapes.as_slice() {
        [Shape::Component(part)] if is_as_drawn(part) => Some(part.glyph.as_str()),
        _ => None,
    };
    let mut parts = font.masters.iter().map(part);
    let first = parts.next()??;
    parts.all(|other| other == Some(first)).then_some(first)
}

/// Whether `part` shows its glyph as that is drawn in the same master, at the same height.
fn is_as_drawn(part: &Component) -> bool {
    let [xx, yx, xy, yy, _, up] = part.affine().as_coeffs();
    let info = &part.info;
    [xx, yx, xy, yy, up] == [1.0, 0.0, 0.0, 1.0, 0.0] && info.smart_values.is_empty() && info.master_id.is_none() && info.attrs.is_empty()
}

/// For each of `candidates`, the place of the one it is a copy of, itself no copy of another one there. A copy whose `side`
/// is joined to the next letter while that of the other is free, or the other way round, counts as no copy.
pub(super) fn originals(font: &Font, candidates: &[Candidate], side: GroupSide) -> Vec<Option<usize>> {
    let at: HashMap<&str, usize> = candidates.iter().enumerate().map(|(i, one)| (one.name.as_str(), i)).collect();
    let next = |name: &&str| copy_of(font, font.glyph(name)?);
    // The last one in a chain of copies of copies.
    let last = |copy: &Candidate| {
        let chain = std::iter::successors(next(&copy.name.as_str()), next).take(MAX_COMPONENT_DEPTH);
        let there = chain.filter_map(|name| at.get(name).copied());
        there.filter(|i| candidates.get(*i).is_some_and(|one| one.kind.joins_as(&copy.kind, side))).last()
    };
    let found: Vec<Option<usize>> = candidates.iter().map(last).collect();
    let is_original = |i: &usize| found.get(*i) == Some(&None);
    found.iter().map(|one| one.filter(is_original)).collect()
}

/// Where each of `steps`, from one place to the next, ends.
pub(super) fn ends(steps: &[Option<usize>]) -> Vec<Option<usize>> {
    let next = |i: &usize| steps.get(*i).copied().flatten();
    steps.iter().map(|first| std::iter::successors(*first, next).take(MAX_COMPONENT_DEPTH).last()).collect()
}
