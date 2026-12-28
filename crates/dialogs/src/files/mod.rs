//! 23.5 The dialogs about files.

pub mod asked;
pub mod drawings;
pub mod fonts;
pub mod languages;
pub mod lost;
pub mod metrics;
pub mod versions;

/// The menu rows that ask for a file first.
pub const ROWS: [glyphcraft_kit::RowDef; 3] = [drawings::IMPORT, drawings::ADD_IMAGE, metrics::ROW];
