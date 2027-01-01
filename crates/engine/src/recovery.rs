//! Part of `recovery`: what no area uses of it.

#[cfg(not(target_arch = "wasm32"))]
mod copies;
#[cfg(not(target_arch = "wasm32"))]
mod pictures;
#[cfg(not(target_arch = "wasm32"))]
mod store;

pub use glyphcraft_engine_base::recovery::*;

#[cfg(not(target_arch = "wasm32"))]
pub use copies::{Copies, MAX_AGE, MAX_BYTES, folder, settings_dir_is_own};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pictures::put_back;

use glyphcraft_model::Font;

/// The bytes of a copy of `font`. The format in them is the one the font was read from; [`Snapshot::format`] is the one
/// a recovered document is saved in.
pub fn encode(font: &Font) -> Result<Vec<u8>, String> {
    glyphcraft_format::save(font).map_err(|e| e.to_string())
}
