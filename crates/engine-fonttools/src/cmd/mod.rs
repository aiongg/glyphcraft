//! Part of `cmd`: what only this area uses of it.

pub mod cid;
pub mod collection;
pub mod convert_file;
pub mod dehint;
pub mod diff;
pub mod dump;
pub mod encodings;
pub mod freeze;
pub mod glyph_order_file;
pub mod inspect;
pub mod layout_file;
pub mod merge_file;
pub mod metrics_report;
pub mod optimize;
pub mod outlines_file;
pub mod sources;
pub mod subset;
#[cfg(not(target_arch = "wasm32"))]
pub mod subset_source;
pub mod table_tree;
pub mod tables_file;
pub mod tables_import;
pub mod transform_file;
pub mod variations_file;

pub use glyphcraft_engine_base::cmd::*;

use serde::Serialize;
use serde_json::Value;

use crate::params::TargetKind;
use crate::{Result, Session};
