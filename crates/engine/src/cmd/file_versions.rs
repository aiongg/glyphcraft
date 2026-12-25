//! Versions of a document's file: `file.listVersions`, `file.revertTo`, `file.revertToSaved` (`crate::versions`).
//!
//! The commands are registered on every target. The browser keeps no versions folder: a document
//! there has no versions and `file.revertTo` is refused; `file.revertToSaved` works everywhere.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::glyph_renames::{self, GlyphRenames};
use crate::locks::Lock;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.listVersions",
            "Browse Versions…",
            ["File"],
            None,
            "{document?: number (default: the active document)} the earlier versions of the document's file that saves kept while the user setting user.useVersions was on, newest first. Each save of a document that has a file keeps what the file held; at most 20 versions, 256 MiB and 90 days are kept per document. A document that was never saved, or a session without a versions folder, has none → {versions: [{version, savedAt, bytes}]} (savedAt in seconds since 1970)",
            has_doc,
            list
        ),
        cmd!(
            "file.revertTo",
            "Revert To Version",
            ["File"],
            None,
            "{version: string} put the version file.listVersions named in place of the active document's font, as one undo step. The document then has unsaved changes; its file is not touched until it is saved. A version that cannot be read or fails the model's checks, or that has a locked glyph drawn otherwise, is refused and the document stays as it was → {version, glyphs, warnings}",
            has_doc,
            revert_to
        ),
        cmd!(
            "file.revertToSaved",
            "Revert to Saved",
            ["File"],
            None,
            "{} put the document as it was last saved or opened in place of its font, as one undo step, so the font has no unsaved changes. Changed texts of included feature files stay. Refused when the font has none, or when a locked glyph is drawn otherwise there → {glyphs}",
            |s: &Session| s.active().filter(|d| d.font_modified()).map(|_| ()).ok_or_else(|| "the font has no unsaved changes".into()),
            revert_to_saved
        ),
    ]
}

#[cfg(not(target_arch = "wasm32"))]
fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.listVersions", v)?;
    let doc = match p.opt_int("document", 0, i64::MAX)? {
        Some(id) => s.documents().iter().find(|d| i64::try_from(d.id).ok() == Some(id)).ok_or_else(|| p.bad(format!("no document {id} is open")))?,
        None => s.doc()?,
    };
    let (Some(dir), Some(path)) = (s.versions_dir_any(), doc.path.as_deref()) else { return Ok(json!({"versions": []})) };
    let versions: Vec<Value> =
        crate::versions::list(dir, path).into_iter().map(|v| json!({"version": v.id, "savedAt": v.saved, "bytes": v.bytes})).collect();
    Ok(json!({"versions": versions}))
}

#[cfg(not(target_arch = "wasm32"))]
fn revert_to(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.revertTo", v)?;
    let id = p.str("version")?;
    let dir = s.versions_dir_any().ok_or_else(|| p.bad("this session keeps no versions"))?;
    let bytes = crate::versions::read(dir, id).map_err(|e| p.bad(e))?;
    let (font, warnings) = glyphcraft_format::load_reporting(&bytes).map_err(|e| p.bad(format!("the version cannot be read: {e}")))?;
    let glyphs = font.glyphs.len();
    let before = Arc::clone(&s.doc()?.font);
    let renamed = renames_to(s.doc()?, &font);
    s.edit_with("Revert To Version", Lock::MayOpen, |f, renames| {
        *renames = renamed;
        // The document keeps the format its file has.
        let format = f.source.clone();
        *f = font;
        f.source = format;
        Ok(())
    })?;
    let (doc, after) = (s.doc()?.id, Arc::clone(&s.doc()?.font));
    s.note_file(doc, before, after);
    Ok(json!({"version": id, "glyphs": glyphs, "warnings": warnings}))
}

/// The browser has no versions folder, so every document there has none.
#[cfg(target_arch = "wasm32")]
fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.listVersions", v)?;
    match p.opt_int("document", 0, i64::MAX)? {
        Some(id) => {
            if !s.documents().iter().any(|d| i64::try_from(d.id).ok() == Some(id)) {
                return Err(p.bad(format!("no document {id} is open")));
            }
        }
        None => {
            s.doc()?;
        }
    }
    Ok(json!({"versions": []}))
}

#[cfg(target_arch = "wasm32")]
fn revert_to(_: &mut Session, _: &Value) -> Result<Value> {
    Err(crate::EngineError::Unsupported("versions of a file on disk in the browser".into()))
}

/// The glyph renames from the document's font back to `earlier`, a font of the same document that no list holds: those
/// the undo steps made, as far as `earlier` has a glyph under the old name and none under the new one.
fn renames_to(doc: &crate::DocState, earlier: &glyphcraft_model::Font) -> Vec<glyphcraft_model::Renamed> {
    // What each glyph renamed later is called now, by its name before the step looked at.
    let mut now_of: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut found: Vec<glyphcraft_model::Renamed> = Vec::new();
    let mut taken = std::collections::HashSet::new();
    for step in doc.history.undo.iter().rev() {
        let back: Vec<(String, String)> =
            step.renames.iter().map(|r| (r.from.clone(), now_of.remove(&r.to).unwrap_or_else(|| r.to.clone()))).collect();
        for (then, now) in back {
            let known = earlier.glyph(&then).is_some() && earlier.glyph(&now).is_none() && doc.font.glyph(&now).is_some();
            if known && !taken.contains(&then) && !taken.contains(&now) {
                taken.extend([then.clone(), now.clone()]);
                found.push(glyphcraft_model::Renamed { from: now.clone(), to: then.clone() });
            }
            now_of.insert(then, now);
        }
    }
    found
}

/// The glyph renames between the document's font and its saved one, all of them while the undo or redo list still holds
/// that.
fn renames_to_saved(doc: &crate::DocState) -> Vec<glyphcraft_model::Renamed> {
    let is_saved = |e: &crate::HistoryEntry| Arc::ptr_eq(&e.font, &doc.saved);
    let (undo, redo) = (&doc.history.undo, &doc.history.redo);
    let mut all = GlyphRenames::default();
    if let Some(at) = undo.iter().rposition(is_saved) {
        undo.iter().skip(at).for_each(|e| all.add(&e.renames));
        return glyph_renames::reversed(&all.pairs());
    }
    if let Some(at) = redo.iter().rposition(is_saved) {
        redo.iter().skip(at).rev().for_each(|e| all.add(&e.renames));
        return all.pairs().to_vec();
    }
    renames_to(doc, &doc.saved)
}

fn revert_to_saved(s: &mut Session, v: &Value) -> Result<Value> {
    let _ = Params::new("file.revertToSaved", v)?;
    let (doc, before, saved) = (s.doc()?.id, Arc::clone(&s.doc()?.font), Arc::clone(&s.doc()?.saved));
    let glyphs = saved.glyphs.len();
    let renamed = renames_to_saved(s.doc()?);
    s.edit_with("Revert to Saved", Lock::MayOpen, |f, renames| {
        *f = glyphcraft_model::Font::clone(&saved);
        *renames = renamed;
        Ok(())
    })?;
    // The same font as the saved one, so the document counts as unchanged.
    s.doc_mut()?.font = Arc::clone(&saved);
    s.note_file(doc, before, saved);
    Ok(json!({"glyphs": glyphs}))
}
