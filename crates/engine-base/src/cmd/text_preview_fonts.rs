//! Part of `cmd::text_preview_fonts`: what more than one area uses of it.

use std::path::{Path, PathBuf};

use serde_json::Value;
use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;

use super::*;

/// Most font files one answer lists, and the last export keeps.
pub const MAX_FONT_FILES: usize = 64;

/// Most entries of a reply looked at for the fonts an export wrote.
const MAX_REPLIES: usize = 10_000;

/// Whether `path` names a compiled font file, by its extension.
pub fn is_font_file(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    matches!(ext.as_deref(), Some("ttf" | "otf" | "woff" | "woff2" | "ttc" | "otc"))
}

// ---------- the last export ----------

/// The font files the last export wrote, and whether it wrote more than are kept.
#[derive(Default)]
pub struct LastExport {
    pub files: Vec<PathBuf>,
    pub more: bool,
}

/// Whether `reply` is an export's: it lists the fonts, collections or profiles built, itself or in a step of a batch.
fn is_export(reply: &Value) -> bool {
    let lists = |v: &Value| ["fonts", "collections", "profiles"].iter().any(|key| v.get(key).is_some_and(Value::is_array));
    lists(reply) || reply.get("results").and_then(Value::as_array).is_some_and(|steps| steps.iter().take(MAX_REPLIES).any(lists))
}

/// Keeps the font files among `written` as the last export, when a command that succeeded with `reply` exported fonts.
/// A command that wrote none leaves the export before it.
pub fn note_export(s: &mut Session, reply: &Value, written: &[PathBuf]) {
    if written.is_empty() || !is_export(reply) {
        return;
    }
    let mut fonts = written.iter().filter(|p| is_font_file(p)).map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone()));
    let files: Vec<PathBuf> = fonts.by_ref().take(MAX_FONT_FILES).collect();
    if !files.is_empty() {
        let more = fonts.next().is_some();
        *s.slot_mut::<LastExport>() = LastExport { files, more };
    }
}
