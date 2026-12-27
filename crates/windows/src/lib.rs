//! 22.2 The separate windows. A file for each.
#![forbid(unsafe_code)]

mod export;
mod opened;

use glyphcraft_kit::PartDef;

/// The windows by their numbers. One that is missing here shows the names of its rows.
pub const PARTS: &[PartDef] = &[PartDef::new("22.2.1", || Box::<export::Export>::default())];
