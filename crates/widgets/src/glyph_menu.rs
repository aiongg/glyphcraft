//! The menu of a glyph cell outside the Glyphs view. The rows are those of the Glyphs view, which hands them over when the
//! window is put together: no part may use another.

use std::sync::OnceLock;

use glyphcraft_kit::{Cx, Ui};

type Rows = fn(&mut Ui, &Cx<'_>, &str);

static ROWS: OnceLock<Rows> = OnceLock::new();

pub fn offer(rows: Rows) {
    let _ = ROWS.set(rows);
}

/// The rows about the glyph `name`, inside a context menu.
pub fn rows(ui: &mut Ui, cx: &Cx<'_>, name: &str) {
    if let Some(rows) = ROWS.get() {
        rows(ui, cx, name);
    }
}
