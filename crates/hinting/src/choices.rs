//! What the pop-ups of the TrueType Instructor offer for a set of selected instructions: the zone and stem
//! choices, the names a direction takes, the rounding modes, and the value a selection shares.
//!
//! Pure functions over a [`Font`]; the Info box (`hint.describeSelection`) reads them. The stem choices themselves
//! are in [`crate::stem_choice`], which the canvas menu's Set Stem Reference also reads.

use glyphcraft_model::Font;

use crate::settings::{HintSettings, main_master};
pub use crate::stem_choice::{Choice, stem_choices, stem_names_for};
use crate::tt::{Rounding, StemRef, ZoneRef};

/// The rounding modes as commands name them, in the order of the Info box's buttons.
pub const ROUNDINGS: [(Rounding, &str); 5] =
    [(Rounding::Round, "round"), (Rounding::Up, "up"), (Rounding::Down, "down"), (Rounding::NoRounding, "none"), (Rounding::GdiOnly, "gdiOnly")];

/// The value every item gives, if they give one (and there is at least one).
pub fn shared<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    let mut rest = values;
    rest.all(|v| v == first).then_some(first)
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
