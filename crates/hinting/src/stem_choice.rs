//! The stem a Stem instruction can be set to: Auto, No Stem, or one of the TT stems that suit its direction. The
//! canvas menu's Set Stem Reference and the Info box's stem pop-up list the same choices.

use std::collections::BTreeSet;

use glyphcraft_model::{Font, Layer};

use crate::settings::{HintSettings, main_master};
use crate::tt::{Direction, StemRef, TtInstruction, TtKind, tt_instructions};

/// A choice in the zone or stem pop-up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Auto,
    None,
    Named(String),
}

impl Choice {
    /// The value the commands take: `auto`, `none` or the stem's name.
    pub fn param(&self) -> &str {
        match self {
            Choice::Auto => "auto",
            Choice::None => "none",
            Choice::Named(name) => name,
        }
    }

    /// The label a menu shows.
    pub fn label(&self) -> &str {
        match self {
            Choice::Auto => "Auto",
            Choice::None => "No Stem",
            Choice::Named(name) => name,
        }
    }
}

/// The names of the TT stems that apply to `glyph` and suit Stem instructions of `direction`: a vertical Stem
/// instruction measures a horizontal stem, and the other way round.
pub fn stem_names_for(font: &Font, settings: &HintSettings, glyph: &str, direction: Direction) -> Vec<String> {
    settings
        .tt_stems_for(font, glyph)
        .into_iter()
        .filter_map(|i| settings.tt_stems.get(i))
        .filter(|st| st.horizontal == (direction == Direction::Vertical))
        .map(|st| st.name.clone())
        .collect()
}

/// The stem choices for the instructions `chosen` (positions in the instruction list of `layer`, a layer of
/// `glyph`): Auto, No Stem, then the TT stems their direction takes (none when the Stem instructions differ in
/// direction), each with whether every chosen Stem instruction has it. Empty when nothing is chosen or a chosen
/// instruction is not a Stem.
pub fn stem_choices(font: &Font, glyph: &str, layer: &Layer, chosen: &BTreeSet<usize>) -> Vec<(Choice, bool)> {
    let list: Vec<TtInstruction> = tt_instructions(layer).map(|v| v.into_iter().map(|(_, t)| t).collect()).unwrap_or_default();
    let selected: Vec<&TtInstruction> = chosen.iter().filter_map(|&i| list.get(i)).collect();
    if selected.is_empty() || !selected.iter().all(|t| matches!(t.kind, TtKind::Stem { .. })) {
        return Vec::new();
    }
    let settings = HintSettings::for_master(font, &main_master(font)).ok();
    let stem_name = |i: usize| settings.as_ref().and_then(|s| s.tt_stems.get(i)).map(|z| z.name.clone());
    let current = shared(selected.iter().filter_map(|t| match &t.kind {
        TtKind::Stem { stem: StemRef::Auto, .. } => Some(Choice::Auto),
        TtKind::Stem { stem: StemRef::NoStem, .. } => Some(Choice::None),
        TtKind::Stem { stem: StemRef::Index(i), .. } => stem_name(*i).map(Choice::Named),
        _ => None,
    }));
    let names = match (&settings, shared(selected.iter().map(|t| t.direction))) {
        (Some(s), Some(d)) => stem_names_for(font, s, glyph, d),
        _ => Vec::new(),
    };
    [Choice::Auto, Choice::None]
        .into_iter()
        .chain(names.into_iter().map(Choice::Named))
        .map(|c| {
            let on = current.as_ref() == Some(&c);
            (c, on)
        })
        .collect()
}

/// The value the items share, if they share one.
fn shared<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    let mut rest = values;
    rest.all(|v| v == first).then_some(first)
}
