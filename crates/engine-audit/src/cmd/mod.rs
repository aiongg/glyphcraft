//! Part of `cmd`: what only this area uses of it.

pub mod audit;
pub mod match_masters;
// M12: whole-file tools and the audit services; file plumbing in `file_io`.
pub mod audit_config_file;
pub mod audit_fix_binary;
pub mod audit_fix_glyph;
pub mod audit_fix_info;
pub mod audit_fix_recalc;
pub mod audit_fix_source;
pub mod audit_profiles;
pub mod audit_reports;
pub mod audit_services;

pub use glyphcraft_engine_base::cmd::*;

use serde::Serialize;
use serde_json::Value;

use crate::{Result, Session};
