//! 23.7 The dialogs about the app itself.

pub mod about;
pub mod version;

use glyphcraft_kit::RowDef;

pub const ROWS: [RowDef; 2] = [about::ROW, version::ROW];
