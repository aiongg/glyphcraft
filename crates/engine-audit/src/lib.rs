//! The engine's audit area: the font checks and their fixes. It builds on `glyphcraft_engine_base` alone, no other area;
//! `glyphcraft_engine` puts its commands into the registry.
#![forbid(unsafe_code)]

pub mod audit_grade;
pub mod cmd;
pub mod extensions;
pub mod module_input;

pub use glyphcraft_engine_base::*;

pub use cmd::audit::AuditMemory;
pub use cmd::audit_services::NOT_COMPILED as AUDIT_NOT_COMPILED;

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_model::Font;
use serde_json::{Value, json};

/// The extension traits of the base and of this area.
pub mod prelude {
    pub use glyphcraft_engine_base::prelude::*;

    pub use crate::cmd::audit::DocAuditExt;
}
