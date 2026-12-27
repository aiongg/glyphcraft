//! The engine's spacing area: commands on spacing and kerning. It builds on `glyphcraft_engine_base` alone, no other area;
//! `glyphcraft_engine` puts its commands into the registry.
#![forbid(unsafe_code)]

pub mod cmd;
pub mod joined_letters;
pub mod other_font;
pub mod stem_width;
#[cfg(not(target_arch = "wasm32"))]
pub mod versions;

pub use glyphcraft_engine_base::*;

use glyphcraft_model::glyphdata::GlyphData;
