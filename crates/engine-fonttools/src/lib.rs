//! The engine's fonttools area: commands on font files. It builds on `glyphcraft_engine_base` alone, no other area;
//! `glyphcraft_engine` puts its commands into the registry.
#![forbid(unsafe_code)]

pub mod cmd;

pub use glyphcraft_engine_base::*;
