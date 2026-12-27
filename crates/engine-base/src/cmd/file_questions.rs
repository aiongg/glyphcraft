//! Part of `cmd::file_questions`: what more than one area uses of it.

use std::sync::Arc;

use super::*;
use crate::file_access::Reader;

/// Most warnings a document keeps.
pub const MAX_WARNINGS: usize = 5_000;
/// Longest warning kept, in characters.
pub const MAX_WARNING: usize = 2_000;

/// What a document opened with, kept with it.
pub struct OpenWarnings {
    pub warnings: Arc<Vec<String>>,
    /// Who opened it: the warnings name the files the document reads and say what became of them.
    pub reader: Reader,
    /// The document was saved since: the next open reads the new file.
    pub saved: bool,
}

/// Keeps the warnings `doc` opened with.
pub fn keep_warnings(doc: &mut crate::DocState, warnings: &[String]) {
    let warnings = warnings.iter().take(MAX_WARNINGS).map(|w| w.chars().take(MAX_WARNING).collect()).collect();
    doc.set_ext(OpenWarnings { warnings: Arc::new(warnings), reader: Reader::here(), saved: false });
}
