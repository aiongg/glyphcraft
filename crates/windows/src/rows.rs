//! The menu rows that act at once.

use glyphcraft_kit::{Cx, RowDef, RowState};

pub const ROWS: &[RowDef] = &[RowDef::new("file.export-all", crate::export::all).when(with_font)];

fn with_font(cx: &Cx<'_>) -> RowState {
    if cx.doc().is_some() { RowState::ON } else { RowState::OFF }
}
