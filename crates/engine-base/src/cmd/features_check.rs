//! Part of `cmd::features_check`: what more than one area uses of it.

use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_compile::automatic::AutomaticCode;
use glyphcraft_fea::{CompileRequest, Diagnostic, GlyphOrder, IncludeTexts, VirtualFiles};
use glyphcraft_features::var_info::StaticLocation;
use glyphcraft_features::{EntryDiagnostic, FeatureError, MasterValues};
use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::GlyphData;

use super::features_compile::{Entries, Includes, Prepared, compiler_order, feature_error, prepare, request_diagnostic};
use super::*;
use crate::params::Params;
use crate::prelude::*;
use crate::{Result, Session};

/// What a check reads besides the font: the glyph data and the folder included files are read from.
#[derive(Clone)]
pub struct CheckContext {
    pub glyph_data: Arc<GlyphData>,
    pub include_dir: Option<PathBuf>,
    /// The included files changed in the document and not written yet.
    pub include_texts: IncludeTexts,
    /// Stands for the included files as they were before the check ([`crate::kept_files::IncludesSeen::key`]), for a
    /// result that is kept.
    pub includes_key: u64,
    /// The automatic code last written, which the next check takes while it still holds.
    pub automatic: AutomaticCode,
}

impl CheckContext {
    pub fn includes(&self) -> Includes<'_> {
        Includes { dir: self.include_dir.as_deref(), texts: &self.include_texts }
    }
}

/// The context of the active document, as `font.features.compile` reads it.
pub fn check_context(s: &Session) -> Result<CheckContext> {
    let doc = s.doc()?;
    Ok(CheckContext {
        glyph_data: s.glyph_data_of(doc)?,
        include_dir: doc.path.as_deref().and_then(super::shared::source_feature_dir),
        include_texts: doc.changed_includes().clone(),
        includes_key: s.includes_seen(doc).key,
        automatic: s.automatic_code_of(doc),
    })
}

/// The diagnostics of `files` compiled for the master of `values`, whose location its variable syntax is read at.
fn compile_at(files: &VirtualFiles, order: &GlyphOrder, values: &MasterValues) -> Vec<Diagnostic> {
    let at = StaticLocation::of_target(values);
    let mut request = CompileRequest::new(files, order);
    request.instance = at.as_ref().map(StaticLocation::instance);
    match glyphcraft_fea::compile(&request) {
        Ok(compiled) => compiled.warnings,
        Err(found) => found,
    }
}

/// The compiled diagnostics of `entries` for `master`, placed in the entries as stored.
pub fn compile_entries(
    font: &Font,
    entries: &Entries<'_>,
    master: &str,
    cx: &CheckContext,
    values: &MasterValues,
    p: &Params,
) -> Result<Vec<EntryDiagnostic>> {
    let found = match prepare(font, entries, master, &cx.includes(), values) {
        Err(FeatureError::Code(found)) => found,
        Err(e @ (FeatureError::NotYetImplemented(_) | FeatureError::Unsupported(_))) => return Err(feature_error(p, e)),
        Err(other) => vec![request_diagnostic(other.to_string())],
        Ok(Prepared { map, files, .. }) => match compiler_order(font, &cx.glyph_data) {
            Err(d) => vec![EntryDiagnostic { place: None, diagnostic: d }],
            Ok(order) => compile_at(&files, &order, values).into_iter().map(|d| map.map(d)).collect(),
        },
    };
    Ok(found.into_iter().map(|d| entries.place(d)).collect())
}
