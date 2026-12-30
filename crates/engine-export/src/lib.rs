//! The engine's export area: commands that compile and export fonts. It builds on `glyphcraft_engine_base` alone, no other area;
//! `glyphcraft_engine` puts its commands into the registry.
#![forbid(unsafe_code)]

pub use glyphcraft_compile::lost_kerning;
pub mod cmd;

pub use glyphcraft_engine_base::*;
