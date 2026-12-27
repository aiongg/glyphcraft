//! Letters that are built from another one, as an accented letter or an Arabic letter with its dots: in the groups of
//! `kerning.buildGroups` they go with that one on each side where no mark reaches out, whatever else is alike.

use std::collections::HashMap;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Component, Font, Glyph, MAX_COMPONENT_DEPTH, Master, Shape, glyph_props};
use glyphcraft_spacing::kerning::GroupSide;
use glyphcraft_spacing::measure;

use super::shapes::{Candidate, Kind};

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

/// The letter that `glyph` is built from, with nothing but marks added: in every master one component that is as drawn and at
/// most moved sideways, and for the rest marks that reach out over it on `side` by at most `most`. A copy adds none.
fn letter_of<'g>(font: &Font, data: &GlyphData, glyph: &'g Glyph, side: GroupSide, most: f64) -> Option<&'g str> {
    let is_mark = |name: &str| font.glyph(name).is_some_and(|g| glyph_props(g, data, false).category.as_deref() == Some("Mark"));
    let mut letter: Option<&str> = None;
    for master in font.masters.iter() {
        let layer = glyph.layer(&master.id)?;
        let mut part: Option<&Component> = None;
        for shape in &layer.shapes {
            let Shape::Component(one) = shape else { return None };
            if !is_mark(&one.glyph) && part.replace(one).is_some() {
                return None;
            }
        }
        let part = part.filter(|part| is_as_drawn(part) && letter.is_none_or(|letter| letter == part.glyph))?;
        letter = Some(&part.glyph);
        if layer.shapes.len() > 1 {
            let base = font.glyph(&part.glyph)?;
            let own = measure::glyph_bounds(font, base, base.layer(&master.id)?).ok()??;
            let all = measure::glyph_bounds(font, glyph, layer).ok()??;
            let moved = part.affine().translation().x;
            let out = if side == GroupSide::Left { own.x0 + moved - all.x0 } else { all.x1 - (own.x1 + moved) };
            if out > most {
                return None;
            }
        }
    }
    letter
}

/// Looks for the letters that others are built from, for one side.
pub(super) struct Built<'f> {
    pub(super) font: &'f Font,
    pub(super) data: &'f GlyphData,
    pub(super) side: GroupSide,
    /// How far a mark may reach out over the letter.
    pub(super) most: f64,
    /// A letter many others are built from is looked at once.
    pub(super) kinds: HashMap<&'f str, Kind>,
}

impl<'f> Built<'f> {
    /// The letter that `glyph`, of the kind `kind`, is built from ([`letter_of`]), the one that one is built from, and so on.
    /// Only letters whose kinds go together count, so a Cyrillic А made of the Latin A is not with that one; and parts of no
    /// script, such as `_beh`, unless they are `there`, among the glyphs one looks at.
    fn letters(&mut self, glyph: &str, kind: &Kind, there: impl Fn(&str) -> bool) -> Vec<&'f str> {
        let mut out = Vec::new();
        let mut glyph = self.font.glyph(glyph);
        for _ in 0..MAX_COMPONENT_DEPTH {
            let base = glyph.and_then(|g| letter_of(self.font, self.data, g, self.side, self.most)).and_then(|name| self.font.glyph(name));
            let Some(base) = base else { break };
            let own = self.kinds.entry(base.name.as_str()).or_insert_with(|| Kind::of(base, self.data));
            let part = own.is_of_no_script() && !there(&base.name);
            if !part && !own.goes_with(kind, self.side) {
                break;
            }
            out.push(base.name.as_str());
            glyph = Some(base);
        }
        out
    }

    /// The group of the nearest letter `glyph` is built from that has one.
    pub(super) fn group_of_letter(&mut self, glyph: &str, kind: &Kind) -> Option<&'f str> {
        let (font, side) = (self.font, self.side);
        let group = |name: &str| font.glyph(name).and_then(|g| side.of(&g.kern_groups));
        self.letters(glyph, kind, |name| group(name).is_some()).into_iter().find_map(group)
    }

    /// For each of `candidates`, the place of the one it is built from, itself built from no other one there. Of letters built
    /// from one that is not among them, the first takes its place.
    pub(super) fn originals(&mut self, candidates: &[Candidate]) -> Vec<Option<usize>> {
        let at: HashMap<&str, usize> = candidates.iter().enumerate().map(|(i, one)| (one.name.as_str(), i)).collect();
        let mut found: Vec<Option<usize>> = Vec::with_capacity(candidates.len());
        let mut first_from: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, one) in candidates.iter().enumerate() {
            let letters = self.letters(&one.name, &one.kind, |name| at.contains_key(name));
            let there = letters.iter().rev().find_map(|name| at.get(name).copied()).filter(|there| *there != i);
            found.push(there.or_else(|| {
                let firsts = first_from.entry(letters.last().copied()?).or_default();
                let goes = |k: &usize| candidates.get(*k).is_some_and(|other| other.kind.goes_with(&one.kind, self.side));
                let same = firsts.iter().copied().find(goes);
                if same.is_none() {
                    firsts.push(i);
                }
                same
            }));
        }
        let is_original = |i: &usize| found.get(*i) == Some(&None);
        found.iter().map(|one| one.filter(is_original)).collect()
    }
}

/// Where each of `steps`, from one place to the next, ends.
pub(super) fn ends(steps: &[Option<usize>]) -> Vec<Option<usize>> {
    let next = |i: &usize| steps.get(*i).copied().flatten();
    steps.iter().map(|first| std::iter::successors(*first, next).take(MAX_COMPONENT_DEPTH).last()).collect()
}
