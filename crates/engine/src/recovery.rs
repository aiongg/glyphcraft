//! Part of `recovery`: what no area uses of it.

#[cfg(not(target_arch = "wasm32"))]
mod copies;
#[cfg(not(target_arch = "wasm32"))]
mod store;

pub use glyphcraft_engine_base::recovery::*;

#[cfg(not(target_arch = "wasm32"))]
pub use copies::{Copies, MAX_AGE, MAX_BYTES, folder, settings_dir_is_own};

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use glyphcraft_format::FormatError;
use glyphcraft_model::Font;

/// The bytes of a copy of `font`. The format in them is the one the font was read from; [`Snapshot::format`] is the one
/// a recovered document is saved in.
pub fn encode(font: &Font) -> Result<Vec<u8>, String> {
    glyphcraft_format::save(font).map_err(|e| e.to_string())
}
