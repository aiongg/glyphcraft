//! The engine's automation area: macros, scripts, plugins and shortcuts. It builds on `glyphcraft_engine_base` alone, no other area;
//! `glyphcraft_engine` puts its commands into the registry.
#![forbid(unsafe_code)]

pub mod cmd;
pub mod extension_index;
pub mod extension_sync;
pub mod extensions;
pub mod help;
pub mod menu_tables;
pub mod shortcuts;
pub mod window_commands;

pub use glyphcraft_engine_base::*;

use std::path::{Path, PathBuf};

use glyphcraft_model::Font;
use serde_json::{Value, json};
