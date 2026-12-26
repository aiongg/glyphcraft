//! What hangs on copied paths, as a copy holds it and a paste brings it to another font: PostScript hints, TrueType instructions,
//! corner, cap and segment components and brushes.
//!
//! - A copy holds those whose nodes are all copied ([`glyphcraft_hinting::carried`]).
//! - A paste puts them on the pasted shapes, in the same undo step. Each master that gets its own shapes gets its own hints. One that
//!   gets those of the layer in hand gets the components and brushes with them, and the hints and instructions only when hints
//!   count there ([`is_hint_master`]).
//! - A corner, cap, segment or brush of a glyph that the font does not have is left out, and so is one that would be part of its own
//!   glyph.
//! - A TrueType instruction names a zone and a stem by number. The copy says what these are called, and the paste takes the one of
//!   that name, the one with the same number first; where there is none, or several with other numbers, the instruction finds its own.
//! - Delta instructions correct single pixel sizes of one design, so they stay behind when the font is of another family.
//! - Where the font has the family name, the zone names and the stem names that the copy gives, as in the font it is from,
//!   instructions stay as they are.
//! - What a layer has no room for is left out.
//!
//! The reply says what was left out or changed (`warnings`), once for all masters.

use std::collections::BTreeSet;

use glyphcraft_hinting::settings::{is_hint_master, main_master};
use glyphcraft_hinting::{
    Copied, Edge, HintSettings, NodeOrder, PsHint, StemRef, TtInstruction, TtKind, ZoneRef, add_hints, carried, carried_from, hints_on, tt,
};
use glyphcraft_io_svg::clipboard::{Fragment, FragmentHinting, FragmentShape};
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::{Font, Hint, Layer, LayerSide, MAX_LAYER_HINTS, Shape};

/// Most glyphs that one message names.
const MAX_NAMED: usize = 5;
/// Longest glyph name in a message, in characters.
const MAX_SHOWN: usize = 60;

/// What hangs on those shapes of `side` of `layer` that were copied to `shapes`, on the copies.
/// With the index of each in the layer.
pub(super) fn on_copy(layer: &Layer, side: LayerSide, shapes: &[FragmentShape], copied: &[Copied]) -> (Vec<Hint>, Vec<usize>) {
    let hints = hints_on(layer, side);
    if hints.is_empty() {
        return Default::default();
    }
    let to: Vec<Shape> = shapes.iter().cloned().map(FragmentShape::into_shape).collect();
    carried_from(hints, layer.parts(side).shapes, &to, copied)
}

/// What the zones and stems of `font` are called, for a copy that holds `hints`; `None` when none of them is a TrueType
/// instruction.
pub(super) fn hinting_for<'a>(font: &Font, mut hints: impl Iterator<Item = &'a Hint>) -> Option<FragmentHinting> {
    hints.any(tt::is_tt).then(|| hinting_of(font))
}

/// [`hinting_for`] everything that `fragment` holds.
pub(super) fn hinting_for_fragment(font: &Font, fragment: &Fragment) -> Option<FragmentHinting> {
    let others = fragment.masters.iter().flat_map(|masters| &masters.layers).flat_map(|layer| &layer.hints);
    hinting_for(font, fragment.hints.iter().chain(others))
}

fn hinting_of(font: &Font) -> FragmentHinting {
    let family = font.family_name.clone();
    // A font whose settings can't be read has no zone or stem to name.
    let Ok(settings) = HintSettings::for_master(font, &main_master(font)) else { return FragmentHinting { family, ..Default::default() } };
    // A stem of each direction can have the same name.
    let stems = settings.tt_stems.iter().map(|stem| format!("{} {}", if stem.horizontal { "y" } else { "x" }, stem.name)).collect();
    FragmentHinting { family, zones: settings.tt_zones.into_iter().map(|zone| zone.name).collect(), stems }
}

/// Where the zone or stem at index `at` of those called `from` is among `here`.
fn same_name(at: usize, from: &[String], here: &[String]) -> Option<usize> {
    let name = from.get(at)?;
    if here.get(at) == Some(name) {
        return Some(at);
    }
    let mut found = here.iter().enumerate().filter(|(_, one)| *one == name).map(|(i, _)| i);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// Fits what a copy holds to the font and the glyph it is pasted into, and keeps what there is to say of it.
pub(super) struct Fitting<'a> {
    font: &'a Font,
    glyph: &'a str,
    /// `None` for text that says nothing of it.
    from: Option<FragmentHinting>,
    /// Read when an instruction asks for it.
    here: Option<FragmentHinting>,
    said: Said,
}

/// What a paste left out or changed.
#[derive(Default)]
pub(super) struct Said {
    /// The glyphs that the font does not have.
    missing: BTreeSet<String>,
    /// Something would have been part of its own glyph.
    itself: bool,
    renumbered: bool,
    deltas: bool,
    /// The text did not say what font it is from.
    unnamed: bool,
    /// How many hints the layers had no room for.
    pub full: usize,
}

impl<'a> Fitting<'a> {
    pub fn new(font: &'a Font, glyph: &'a str, from: Option<FragmentHinting>) -> Self {
        Fitting { font, glyph, said: Said { unnamed: from.is_none(), ..Said::default() }, from, here: None }
    }

    pub fn fit(&mut self, hints: Vec<Hint>) -> Vec<Hint> {
        hints.into_iter().filter_map(|hint| self.one(hint)).collect()
    }

    pub fn said(self) -> Said {
        self.said
    }

    fn one(&mut self, hint: Hint) -> Option<Hint> {
        if let Some((_, name)) = used_glyph(&hint) {
            if name == self.glyph {
                self.said.itself = true;
                return None;
            }
            if self.font.glyph(name).is_none() {
                self.said.missing.insert(name.to_string());
                return None;
            }
            return Some(hint);
        }
        // Which nodes it names plays no part here, so they may count in any order.
        let order = NodeOrder::default();
        let Some(Ok(mut instruction)) = TtInstruction::from_hint(0, &hint, &order) else { return Some(hint) };
        let here = self.here.get_or_insert_with(|| hinting_of(self.font));
        if self.from.as_ref() == Some(&*here) {
            return Some(hint);
        }
        let unknown = FragmentHinting::default();
        let from = self.from.as_ref().unwrap_or(&unknown);
        let changed = match &mut instruction.kind {
            TtKind::Delta { .. } if from.family != here.family || from.family.is_empty() => {
                self.said.deltas = true;
                return None;
            }
            TtKind::Snap { zone } => match zone {
                ZoneRef::Index(at) => {
                    let now = same_name(*at, &from.zones, &here.zones);
                    let same = now == Some(*at);
                    self.said.renumbered |= now.is_none();
                    *zone = now.map_or(ZoneRef::Auto, ZoneRef::Index);
                    !same
                }
                _ => false,
            },
            TtKind::Stem { stem, .. } => match stem {
                StemRef::Index(at) => {
                    let now = same_name(*at, &from.stems, &here.stems);
                    let same = now == Some(*at);
                    self.said.renumbered |= now.is_none();
                    *stem = now.map_or(StemRef::Auto, StemRef::Index);
                    !same
                }
                _ => false,
            },
            _ => false,
        };
        Some(if changed { instruction.to_hint(hint.family, &order) } else { hint })
    }
}

impl Said {
    /// One sentence for each kind.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.missing.is_empty() {
            let mut names: Vec<String> = self.missing.iter().take(MAX_NAMED).map(|name| name.chars().take(MAX_SHOWN).collect()).collect();
            let more = self.missing.len().saturating_sub(names.len());
            if more > 0 {
                names.push(format!("{more} more"));
            }
            out.push(format!("Pasted without the corners, caps, segments and brushes whose glyphs this font does not have: {}", names.join(", ")));
        }
        if self.itself {
            out.push("Pasted without the corners, caps, segments and brushes that use this glyph itself".into());
        }
        if self.renumbered {
            out.push(if self.unnamed {
                "Pasted TrueType instructions now find their own zone or stem: the text does not say what these are called".into()
            } else {
                "Pasted TrueType instructions whose zone or stem this font does not have now find their own".into()
            });
        }
        if self.deltas {
            out.push(if self.unnamed {
                "Pasted without the Delta instructions: the text does not say what font they are for".into()
            } else {
                "Pasted without the Delta instructions: they are for the pixel sizes of another font".into()
            });
        }
        if self.full > 0 {
            let hints = glyphcraft_model::noun(self.full, "hint", "hints");
            out.push(format!("Pasted without {} {hints}: a layer holds at most {MAX_LAYER_HINTS}", self.full));
        }
        out
    }
}

/// Whether a PostScript hint has numbers alone.
pub(super) fn is_loose(hint: &Hint) -> bool {
    let Some(Ok(stem)) = PsHint::from_hint(0, hint, &NodeOrder::default()) else { return false };
    std::iter::once(&stem.origin).chain(&stem.other).all(|edge| matches!(edge, Edge::Value(_)))
}

/// Those of `hints`, which hang on shapes that one layer of `font` got, that go with the same shapes to a layer of `master`.
pub(super) fn for_filled(font: &Font, master: &str, hints: &[Hint]) -> Vec<Hint> {
    let all = !hints.is_empty() && is_hint_master(font, master);
    hints.iter().filter(|hint| all || used_glyph(hint).is_some()).cloned().collect()
}

/// Puts `hints`, which count the shapes `pasted`, on these shapes in `side` of `layer`, where they begin at index `first`. `turned`
/// has the indexes there of the paths that were turned round since. Returns how many the layer had no room for.
pub(super) fn put(layer: &mut Layer, side: LayerSide, (first, pasted): (usize, &[Shape]), hints: &[Hint], turned: &[usize]) -> usize {
    if hints.is_empty() {
        return 0;
    }
    let copied = |i: usize| {
        let to = first.saturating_add(i);
        Copied { turned: turned.contains(&to), ..Copied::whole(i, to) }
    };
    let copied: Vec<Copied> = (0..pasted.len()).map(copied).collect();
    let new = carried(hints, pasted, layer.parts(side).shapes, &copied);
    add_hints(layer, side, new)
}

#[cfg(test)]
#[path = "clipboard_hints_tests.rs"]
mod tests;
