//! The texts of the canvas, which are in the state of the window ([`glyphcraft_window::texts`]): what a font holds of them as it is read,
//! and the rule that is tried in one.

use std::sync::Arc;

use glyphcraft_textlayout::PreviewShaper;
pub use glyphcraft_window::texts::*;

use crate::places::shared::doc::Doc;

/// What the texts that `doc` holds are read with ([`read_texts`], [`read_at`]).
pub fn reader(doc: &Doc) -> Reader<'_> {
    Reader { font: &doc.font, map: doc.charmap(), along: doc.along }
}

/// A line that shows a rule before it is kept: it is shaped with a copy of the font that has the rule.
#[derive(Clone)]
pub struct Trial {
    pub text: TextId,
    pub row: usize,
    pub shaper: Arc<PreviewShaper>,
}

impl Trial {
    pub(super) fn same(&self, other: &Trial) -> bool {
        (self.text, self.row) == (other.text, other.row) && Arc::ptr_eq(&self.shaper, &other.shaper)
    }
}
