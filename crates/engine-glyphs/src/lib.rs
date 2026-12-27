//! The engine's glyphs area: commands on glyphs, components, the font and edit views. It builds on `glyphcraft_engine_base` alone, no other area;
//! `glyphcraft_engine` puts its commands into the registry.
#![forbid(unsafe_code)]

pub mod cmd;
pub mod color_drawing;
pub mod finished;
pub mod font_record;
pub mod live_lines;
pub mod preview_shapers;
pub mod text_session;

pub use glyphcraft_engine_base::*;

use glyphcraft_model::Font;
use serde_json::Value;
