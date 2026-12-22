//! Registry entries of the in-vehicle legibility checks (P12.cli.20).

use super::LAYER_OUTLINES;
use crate::Profile::Legibility;
use crate::Severity::Warn;
use crate::checks::legibility;
use crate::{CheckGroup, CheckScope, CheckSpec, Runner};

/// The fields every legibility check shares.
const ISO15008: CheckSpec =
    CheckSpec { group: CheckGroup::Vendor, scope: CheckScope::Binary, family: None, severity: Warn, profile: Legibility, ..LAYER_OUTLINES };

pub(super) const CHECKS: &[CheckSpec] = &[
    CheckSpec {
        id: "check.vendor.iso15008Proportions",
        label: "In-vehicle legibility: letter proportion",
        description: "The H is narrower than 0.65 or wider than 0.80 times its height (ISO 15008).",
        codes: &["h-proportion"],
        run: Runner::Binary(legibility::proportions),
        ..ISO15008
    },
    CheckSpec {
        id: "check.vendor.iso15008StemWidth",
        label: "In-vehicle legibility: stem weight",
        description: "The stem of the l is lighter than 0.10 or heavier than 0.20 times the ascender (ISO 15008).",
        codes: &["stem-to-ascender"],
        run: Runner::Binary(legibility::stem_width),
        ..ISO15008
    },
    CheckSpec {
        id: "check.vendor.iso15008PairSpacing",
        label: "In-vehicle legibility: letter spacing",
        description: "The space between two stems is outside 1.5 to 2.4 stem widths, between a stem and a diagonal 0.85 stem widths or less, or two diagonals touch (ISO 15008).",
        codes: &["stem-stem-spacing", "stem-diagonal-spacing", "diagonals-touch"],
        run: Runner::Binary(legibility::pair_spacing),
        ..ISO15008
    },
    CheckSpec {
        id: "check.vendor.iso15008SpaceWidth",
        label: "In-vehicle legibility: word spacing",
        description: "The space between words is outside 2.5 to 3 times the space between the letters l and m (ISO 15008).",
        codes: &["word-spacing"],
        run: Runner::Binary(legibility::space_width),
        ..ISO15008
    },
    CheckSpec {
        id: "check.vendor.iso15008LineSpacing",
        label: "In-vehicle legibility: line spacing",
        description: "Descenders and the ascenders of the next line are less than one stem width apart with the typographic line metrics (ISO 15008).",
        codes: &["line-spacing"],
        run: Runner::Binary(legibility::line_spacing),
        ..ISO15008
    },
];
