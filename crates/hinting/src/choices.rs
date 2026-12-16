//! What the pop-ups of the TrueType Instructor offer for a set of selected instructions: the zone and stem
//! choices, the names a direction takes, the rounding modes, and the value a selection shares.
//!
//! Pure functions over a [`Font`]; the Info box (`hint.describeSelection`) and the canvas menu's Set Stem Reference
//! read them.

use std::collections::BTreeSet;

use glyphcraft_model::Font;

use crate::settings::{HintSettings, main_master};
use crate::tt::{Direction, Rounding, StemRef, TtInstruction, TtKind, ZoneRef, tt_instructions};

/// A choice in the zone or stem pop-up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Auto,
    None,
    Named(String),
}

impl Choice {
    /// The value the commands take.
    pub fn param(&self) -> &str {
        match self {
            Choice::Auto => "auto",
            Choice::None => "none",
            Choice::Named(name) => name,
        }
    }
}

/// The rounding modes as commands name them, in the order of the Info box's buttons.
pub const ROUNDINGS: [(Rounding, &str); 5] =
    [(Rounding::Round, "round"), (Rounding::Up, "up"), (Rounding::Down, "down"), (Rounding::NoRounding, "none"), (Rounding::GdiOnly, "gdiOnly")];

/// The value every item gives, if they give one (and there is at least one).
pub fn shared<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    let mut rest = values;
    rest.all(|v| v == first).then_some(first)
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

/// The names of the TT zones that apply to `glyph` (Snap instructions use them in the vertical direction only).
pub fn zone_names_for(font: &Font, settings: &HintSettings, glyph: &str) -> Vec<String> {
    settings.tt_zones_for(font, glyph).into_iter().filter_map(|i| settings.tt_zones.get(i)).map(|z| z.name.clone()).collect()
}

/// The name of TT zone `index`, or its 1-based number when the settings have none there.
pub fn zone_name(settings: Option<&HintSettings>, index: usize) -> String {
    settings.and_then(|s| s.tt_zones.get(index)).map_or_else(|| format!("{}", index + 1), |z| z.name.clone())
}

/// The name of TT stem `index`, or its 1-based number when the settings have none there.
pub fn stem_name(settings: Option<&HintSettings>, index: usize) -> String {
    settings.and_then(|s| s.tt_stems.get(index)).map_or_else(|| format!("{}", index + 1), |z| z.name.clone())
}

/// The zone choice of a Snap instruction.
pub fn zone_choice(settings: Option<&HintSettings>, zone: &ZoneRef) -> Choice {
    match zone {
        ZoneRef::Auto => Choice::Auto,
        ZoneRef::NoZone => Choice::None,
        ZoneRef::Index(i) => Choice::Named(zone_name(settings, *i)),
    }
}

/// The stem choice of a Stem instruction.
pub fn stem_choice(settings: Option<&HintSettings>, stem: &StemRef) -> Choice {
    match stem {
        StemRef::Auto => Choice::Auto,
        StemRef::NoStem => Choice::None,
        StemRef::Index(i) => Choice::Named(stem_name(settings, *i)),
    }
}

/// The hint settings of the main master, the ones the pop-ups read; `None` when they cannot be read.
pub fn main_settings(font: &Font) -> Option<HintSettings> {
    HintSettings::for_master(font, &main_master(font)).ok()
}

/// The stem choices of the instruction menu's Set Stem Reference for instructions `chosen` of layer `layer` of
/// `glyph`: Auto, No Stem, then the TT stems their direction takes (none when the Stem instructions differ in
/// direction), each with whether every chosen Stem instruction has it. Empty when a chosen instruction is not a Stem.
pub fn stem_choices(font: &Font, glyph: &str, layer: &str, chosen: &BTreeSet<usize>) -> Vec<(Choice, bool)> {
    let Some(l) = font.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == layer)) else { return Vec::new() };
    let list: Vec<TtInstruction> = tt_instructions(l).map(|v| v.into_iter().map(|(_, t)| t).collect()).unwrap_or_default();
    let selected: Vec<&TtInstruction> = chosen.iter().filter_map(|&i| list.get(i)).collect();
    if selected.is_empty() || !selected.iter().all(|t| matches!(t.kind, TtKind::Stem { .. })) {
        return Vec::new();
    }
    let settings = main_settings(font);
    let current = shared(selected.iter().filter_map(|t| match &t.kind {
        TtKind::Stem { stem, .. } => Some(stem_choice(settings.as_ref(), stem)),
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
