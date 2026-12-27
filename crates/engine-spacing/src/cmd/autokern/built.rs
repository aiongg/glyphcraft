//! Letters built from another one, as ó from o, for `toExisting` of `kerning.buildGroups`: they go with that one.

use std::collections::HashMap;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, MAX_COMPONENT_DEPTH, Shape};
use glyphcraft_spacing::kerning::GroupSide;

use super::shapes::{Candidate, difference};

/// The letter at `side` of `glyph` among its components, as in ǆ, which ends in ž.
fn component(font: &Font, glyph: &Glyph, side: GroupSide, at: &HashMap<&str, usize>) -> Option<usize> {
    let layer = glyph.layer(&font.masters.first()?.id)?;
    let letters = layer.shapes.iter().filter_map(|shape| match shape {
        Shape::Component(part) => {
            let [xx, yx, xy, yy, x, _] = part.affine().as_coeffs();
            let as_drawn = [xx, yx, xy, yy] == [1.0, 0.0, 0.0, 1.0];
            at.get(part.glyph.as_str()).filter(|_| as_drawn).map(|place| (x, *place))
        }
        _ => None,
    });
    let sorted = |one: &(f64, usize), other: &(f64, usize)| one.0.total_cmp(&other.0);
    if side == GroupSide::Right { letters.max_by(sorted) } else { letters.min_by(sorted) }.map(|(_, place)| place)
}

/// The letter that Unicode makes the character of `glyph` from.
fn character(glyph: &Glyph, data: &GlyphData, coded: &HashMap<u32, usize>) -> Option<usize> {
    let first = |code: &u32| data.canonical_decomposition(*code)?.first().copied();
    std::iter::successors(first(glyph.unicodes.first()?), first).take(MAX_COMPONENT_DEPTH).find_map(|code| coded.get(&code).copied())
}

/// For each of `candidates`, the place of the letter it is built from, where their `side` differs by at most `most`: the caron
/// beside a ď keeps its right side apart from that of d.
pub(super) fn letters(font: &Font, data: &GlyphData, candidates: &[Candidate], side: GroupSide, depths: &[f64], most: f64) -> Vec<Option<usize>> {
    let at: HashMap<&str, usize> = candidates.iter().enumerate().map(|(i, one)| (one.name.as_str(), i)).collect();
    let coded: HashMap<u32, usize> =
        candidates.iter().enumerate().filter_map(|(i, one)| Some((*font.glyph(&one.name)?.unicodes.first()?, i))).collect();
    let built = |(i, one): (usize, &Candidate)| {
        let glyph = font.glyph(&one.name)?;
        let from = component(font, glyph, side, &at).or_else(|| character(glyph, data, &coded)).filter(|from| *from != i)?;
        let letter = candidates.get(from)?;
        (one.kind.goes_with(&letter.kind, side) && difference(one, letter, depths) <= most).then_some(from)
    };
    candidates.iter().enumerate().map(built).collect()
}
