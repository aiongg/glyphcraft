//! Part of `cmd::drag_aids`: what more than one area uses of it.

use glyphcraft_geom::{ParamCurve, ParamCurveArclen};
use glyphcraft_model::Shape;

use super::*;

/// The user setting that holds the Power Nudge switch.
pub const POWER_NUDGE_SETTING: &str = "editing.powerNudge";
