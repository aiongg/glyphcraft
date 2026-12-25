//! The masters and interpolation dialogs: the Masters tab's dialogs ([`masters`]), Axis Location and Virtual Master
//! ([`location`]), the size of a corner glyph's layer ([`corner_size`]), the editors of special layers ([`special`]), and
//! the interpolation commands of the Path, Glyph and Font menus ([`variation`]). All are specs.

pub mod corner_size;
pub mod fonts;
pub mod location;
pub mod masters;
pub mod special;
#[cfg(test)]
mod tests;
pub mod variation;

use glyphcraft_engine::{DocState, Session, doc_ref};
use serde_json::{Map, Value};

use super::fields::MAX_CHOICES;
use super::spec::DialogSpec;

pub const SPECS: &[DialogSpec] = &[
    location::AXIS_LOCATION_DIALOG,
    location::VIRTUAL_MASTER_DIALOG,
    corner_size::CORNER_LAYER_SIZE,
    masters::ADD_OTHER_FONT,
    masters::ICON_PICKER,
    masters::ADD_METRIC,
    masters::METRIC_EDITOR,
    masters::STEM_SCOPE,
    special::INTERMEDIATE,
    special::ALTERNATE,
    variation::INTERPOLATE_WITH_BACKGROUND,
    variation::ADJUST_BY_VARIATION,
    variation::SET_MASTER_LOCATIONS,
    variation::ADD_VARIATION,
    variation::MERGE_FONTS,
    fonts::INTERPOLATE_FONTS,
    fonts::GENERATE_INSTANCES,
];

/// The open documents `wanted` takes, at most [`MAX_CHOICES`].
#[derive(Debug, Default)]
pub struct OpenFonts {
    /// The documents' references ([`doc_ref`]).
    pub choices: Vec<String>,
    pub labels: Vec<String>,
}

impl OpenFonts {
    pub fn of(session: &Session, wanted: impl Fn(&DocState) -> bool) -> OpenFonts {
        let (choices, labels) = doc_ref::choices(session, wanted).into_iter().take(MAX_CHOICES).unzip();
        OpenFonts { choices, labels }
    }
}

/// A dialog whose fields keep no step with each other.
pub fn no_link(_: &mut Map<String, Value>, _: &str) {}
