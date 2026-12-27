//! Part of `cmd`: what only this area uses of it.

pub mod bitmap_edit;
pub mod bitmap_region;
pub mod bitmap_strikes;
pub mod bitmap_view;
pub mod color_export;
pub mod color_layer;
pub mod palette;
pub mod palette_dark;
pub mod palette_set;
pub mod palette_settings;
pub mod pixel;

pub use glyphcraft_engine_base::cmd::*;

use serde_json::Value;

use crate::params::TargetKind;
use crate::{Result, Session};
