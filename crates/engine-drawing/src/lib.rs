//! The engine's drawing area: commands on outlines. It builds on `glyphcraft_engine_base` alone, no other area;
//! `glyphcraft_engine` puts its commands into the registry.
#![forbid(unsafe_code)]

pub mod cmd;
pub mod compare_fonts;
pub mod page_work;

pub use glyphcraft_engine_base::*;
