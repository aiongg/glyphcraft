//! The engine's masters area: commands on masters, axes, instances and font info. It builds on `glyphcraft_engine_base` alone, no other area;
//! `glyphcraft_engine` puts its commands into the registry.
#![forbid(unsafe_code)]

pub mod carried_on;
pub mod cmd;
pub mod image_carry;
pub mod ready_letters;

pub use glyphcraft_engine_base::*;

use std::collections::HashMap;

use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::GlyphData;
