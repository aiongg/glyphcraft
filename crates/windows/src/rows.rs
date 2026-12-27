//! The menu rows that act at once.

use glyphcraft_kit::engine::cmd::export_settings::export_all_needs_folder;
use glyphcraft_kit::{Cx, RowDef, RowState, json, plain};

pub const ROWS: &[RowDef] = &[RowDef::new("file.export-all", export_all).when(with_font)];

fn with_font(cx: &Cx<'_>) -> RowState {
    if cx.doc().is_some() { RowState::ON } else { RowState::OFF }
}

/// Every open font, each with the settings of its last export.
fn export_all(cx: &Cx<'_>) {
    cx.work(|session, _, _| {
        if export_all_needs_folder(session) {
            return Some("A font was never exported: use File › Export once, then Export All.".to_owned());
        }
        Some(match session.execute("file.exportAll", &json!({})) {
            Ok(_) => "All fonts exported".to_owned(),
            Err(e) => plain(&e),
        })
    });
}
