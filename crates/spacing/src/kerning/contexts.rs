//! Contextual kerning: pairs whose value counts only beside certain letters
//! ([`glyphcraft_model::KernPattern`]).
//!
//! A context's value stands in the place of the pair's ordinary value; it is not added to it. Where
//! several contexts fit, the one that names the most letters counts, then the one an ordinary
//! lookup would try first (glyph–glyph, glyph–group, group–glyph, group–group), then the one stored
//! first. Contexts are for left-to-right text. One that names a glyph or a group the font lacks
//! never applies.

use std::collections::HashMap;

use glyphcraft_model::{Font, KernPattern, side_group};

use super::lookup::Step;
use super::sides::Side;

/// Most contexts of a font that are applied, and that commands let a font have.
pub const MAX_CONTEXTS: usize = 2_000;

/// The context that applies to a pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contextual<'a> {
    pub value: f64,
    pub step: Step,
    /// As stored; [`KernPattern::parse`] reads it.
    pub context: &'a str,
}

/// The step an ordinary lookup finds the pair of a context in.
pub fn context_step(pattern: &KernPattern<'_>) -> Step {
    match (side_group(pattern.first).is_some(), side_group(pattern.second).is_some()) {
        (false, false) => Step::GlyphGlyph,
        (false, true) => Step::GlyphGroup,
        (true, false) => Step::GroupGlyph,
        (true, true) => Step::GroupGroup,
    }
}

/// Whether two contexts name the same pair beside the same letters, however their groups are spelled.
pub fn same_context(a: &KernPattern<'_>, b: &KernPattern<'_>) -> bool {
    let side = |x: &str, y: &str| x == y || Side::from_stored(x) == Side::from_stored(y);
    a.before == b.before && a.after == b.after && side(a.first, b.first) && side(a.second, b.second)
}

struct Entry {
    /// Glyph ids from the pair outwards.
    before: Vec<usize>,
    after: Vec<usize>,
    step: Step,
    context: String,
    values: Vec<(String, f64)>,
}

/// The contexts of a font by the side keys of their pair, those with the most letters first.
#[derive(Default)]
pub(super) struct Contexts(HashMap<(u32, u32), Vec<Entry>>);

impl Contexts {
    pub(super) fn new(font: &Font, side_key: &dyn Fn(&str) -> Option<u32>, glyph: &dyn Fn(&str) -> Option<usize>) -> Self {
        let mut by_pair: HashMap<(u32, u32), Vec<Entry>> = HashMap::new();
        for c in font.kerning.context.iter().take(MAX_CONTEXTS) {
            let Some(p) = KernPattern::parse(&c.context) else { continue };
            let ids = |names: &mut dyn Iterator<Item = &&str>| names.map(|n| glyph(n)).collect::<Option<Vec<usize>>>();
            let (Some(first), Some(second)) = (side_key(p.first), side_key(p.second)) else { continue };
            let (Some(before), Some(after)) = (ids(&mut p.before.iter().rev()), ids(&mut p.after.iter())) else { continue };
            let values = c.values.iter().filter(|(_, v)| v.is_finite()).cloned().collect();
            let entry = Entry { before, after, step: context_step(&p), context: c.context.clone(), values };
            by_pair.entry((first, second)).or_default().push(entry);
        }
        for list in by_pair.values_mut() {
            list.sort_by_key(|e| std::cmp::Reverse(e.before.len() + e.after.len()));
        }
        Self(by_pair)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The context of `master` that applies to the pair whose sides have the `keys`, in lookup order. `before` and
    /// `after` give the glyph at a distance from the pair, 0 for the one beside it.
    pub(super) fn find(
        &self,
        master: &str,
        keys: impl IntoIterator<Item = (u32, u32)>,
        before: &dyn Fn(usize) -> Option<usize>,
        after: &dyn Fn(usize) -> Option<usize>,
    ) -> Option<Contextual<'_>> {
        let mut best: Option<(usize, Contextual<'_>)> = None;
        for key in keys {
            for e in self.0.get(&key).into_iter().flatten() {
                let letters = e.before.len().saturating_add(e.after.len());
                if best.as_ref().is_some_and(|(most, _)| *most >= letters) {
                    break;
                }
                let Some((_, value)) = e.values.iter().find(|(m, _)| m == master) else { continue };
                let fits = |ids: &[usize], at: &dyn Fn(usize) -> Option<usize>| ids.iter().enumerate().all(|(i, id)| at(i) == Some(*id));
                if fits(&e.before, before) && fits(&e.after, after) {
                    best = Some((letters, Contextual { value: *value, step: e.step, context: &e.context }));
                    break;
                }
            }
        }
        best.map(|(_, found)| found)
    }
}
