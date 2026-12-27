//! The engine's features area: commands on OpenType features. It builds on `glyphcraft_engine_base` alone, no other area;
//! `glyphcraft_engine` puts its commands into the registry.
#![forbid(unsafe_code)]

pub mod cmd;
pub mod include_files;

pub use glyphcraft_engine_base::*;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
