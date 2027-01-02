//! Versions of a document's file: `file.listVersions`, `file.revertTo`, `file.revertToSaved` (`crate::versions`); and what was
//! changed since the last save, `file.listChangedGlyphs` (`crate::glyph_changes`).
//!
//! The commands are registered on every target. The browser keeps no versions folder: a document
//! there has no versions and `file.revertTo` is refused; `file.revertToSaved` works everywhere.

use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, Renamed};
use serde_json::{Value, json};

use super::*;
use crate::HistoryEntry;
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
            "{version: string} put the version file.listVersions named in place of the active document's font, as one undo step. The document then has unsaved changes; its file is not touched until it is saved. A version that cannot be read or fails the model's checks, or that has a locked glyph drawn otherwise, is refused and the document stays as it was → {version, glyphs, warnings, changed: false when it is the same as now and nothing was done}",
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
        cmd!(
            query "file.listChangedGlyphs",
            "List Changed Glyphs",
            [],
            None,
            "{document?: number (default: the active document as it was last saved or opened)} the glyphs of the active document's font that differ from those of the other font, in font order. A glyph that differs only because it follows another one, as a composite follows its base, is counted and not listed; the time of the last change does not count → {changed: [names] (new ones too), deleted: [names], following: number}",
            has_doc,
            list_changed_glyphs
        ),
    ]
}

/// Why a confined request gets no version of a file outside its folder.
#[cfg(not(target_arch = "wasm32"))]
const NOT_TOLD: &str = "the document's file lies outside the folder this request may read, and so do its earlier versions";

#[cfg(not(target_arch = "wasm32"))]
fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.listVersions", v)?;
    let doc = match p.opt_int("document", 0, i64::MAX)? {
        Some(id) => s.documents().iter().find(|d| i64::try_from(d.id).ok() == Some(id)).ok_or_else(|| p.bad(format!("no document {id} is open")))?,
        None => s.doc()?,
    };
    if let Some(path) = doc.path.as_deref() {
        crate::file_access::check_read(path).map_err(|_| p.bad(NOT_TOLD))?;
    }
    let (Some(dir), Some(path)) = (s.versions_dir_any(), doc.path.as_deref()) else { return Ok(json!({"versions": []})) };
    let versions: Vec<Value> =
        crate::versions::list(dir, path).into_iter().map(|v| json!({"version": v.id, "savedAt": v.saved, "bytes": v.bytes})).collect();
    Ok(json!({"versions": versions}))
}

#[cfg(not(target_arch = "wasm32"))]
fn revert_to(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.revertTo", v)?;
    let id = p.str("version")?;
    if crate::file_access::current().is_some() {
        // A version is a file's earlier content: a confined request gets those of the active document's own file, inside its
        // folder.
        let own = s.doc()?.path.as_deref().filter(|path| crate::file_access::check_read(path).is_ok()).ok_or_else(|| p.bad(NOT_TOLD))?;
        let dir = s.versions_dir_any().ok_or_else(|| p.bad("this session keeps no versions"))?;
        if !crate::versions::list(dir, own).iter().any(|v| v.id == id) {
            return Err(p.bad("the active document's file has no such version"));
        }
    }
    let dir = s.versions_dir_any().ok_or_else(|| p.bad("this session keeps no versions"))?;
    let bytes = crate::versions::read(dir, id).map_err(|e| p.bad(e))?;
    let (font, warnings) = glyphcraft_format::load_reporting(&bytes).map_err(|e| p.bad(format!("the version cannot be read: {e}")))?;
    let glyphs = font.glyphs.len();
    let before = Arc::clone(&s.doc()?.font);
    // The document can have another format version now than the file had then.
    let (font, names) = glyphcraft_io_glyphs::names_in(&font, &before);
    let warnings: Vec<String> = warnings.into_iter().chain(names.into_iter().map(|line| line.text)).collect();
    let renamed = renames_to(s.doc()?, &font);
    // A version is read back from a file, which notes some things otherwise than the open font has them: a glyph that
    // is the same as now stays as it is, so it isn't marked as changed, and a version that is all the same changes nothing.
    let data = s.glyph_data()?;
    use crate::stated_placement::{comparable, without_kept_dates};
    let read = |font: &Font| without_kept_dates(comparable(font, &data)).as_file().into_owned();
    let (now, then) = (read(&before), read(&font.with_ids_of(&[&before])));
    if now.as_file().same_as(&then) {
        return Ok(json!({"version": id, "glyphs": glyphs, "warnings": warnings, "changed": false}));
    }
    let found = crate::glyph_changes::glyph_changes(&Arc::new(now), &Arc::new(then), &data);
    let differ: std::collections::HashSet<String> = found.changed.into_iter().chain(found.following).collect();
    s.edit_told("Revert To Version", |f, told| {
        (told.renames, told.stands, told.lock) = (renamed, true, Lock::MayOpen);
        // The document keeps the format its file has.
        let format = f.source.clone();
        *f = font.with_ids_of(&[f]).into_owned();
        f.source = format;
        let stays = |glyph: &Arc<Glyph>| before.glyph(&glyph.name).filter(|_| !differ.contains(&glyph.name)).unwrap_or(glyph).clone();
        f.glyphs = glyphcraft_model::GlyphTable::from_glyphs(f.glyphs.as_arcs().iter().map(stays).collect());
        Ok(())
    })?;
    s.replaced_the_font(&before);
    let (doc, after) = (s.doc()?.id, Arc::clone(&s.doc()?.font));
    s.note_file(doc, before, after);
    Ok(json!({"version": id, "glyphs": glyphs, "warnings": warnings, "changed": true}))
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

/// The glyph renames from the document's font to `earlier`, a font it had: known while the undo or redo list holds a
/// font with the same glyphs and drawings (a version is read from its file). Names alone don't tell: another glyph
/// may have had one of them in between.
fn renames_to(doc: &crate::DocState, earlier: &Font) -> Vec<Renamed> {
    let (undo, redo) = (&doc.history.undo, &doc.history.redo);
    if undo.iter().chain(redo.iter()).all(|e| e.renames.is_empty()) {
        return Vec::new();
    }
    let mut known = vec![std::ptr::null(); earlier.glyphs.len()];
    let mut like_it = |e: &HistoryEntry| same_drawings(&e.font, earlier, &mut known);
    let mut all = GlyphRenames::default();
    if let Some(at) = undo.iter().rposition(&mut like_it) {
        undo.iter().skip(at).for_each(|e| all.add(&e.renames));
        return glyph_renames::reversed(&all.pairs());
    }
    if let Some(at) = redo.iter().rposition(&mut like_it) {
        redo.iter().skip(at).rev().for_each(|e| all.add(&e.renames));
    }
    all.pairs().to_vec()
}

/// Whether the two have the same glyphs in the same order, drawn alike. `known` keeps, for each glyph of `b`, the last one
/// found to be like it: the fonts of a history share most of their glyphs, so each is looked into about once.
fn same_drawings(a: &Font, b: &Font, known: &mut [*const Glyph]) -> bool {
    a.glyphs.len() == b.glyphs.len()
        && a.glyphs.iter().zip(b.glyphs.iter()).zip(known).all(|((a, b), known)| {
            if *known == Arc::as_ptr(a) {
                return true;
            }
            let same = a.name == b.name && a.layers == b.layers && a.info.metrics_keys == b.info.metrics_keys;
            if same {
                *known = Arc::as_ptr(a);
            }
            same
        })
}

fn list_changed_glyphs(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.listChangedGlyphs", v)?;
    let doc = s.doc()?;
    let other = match p.opt_int("document", 0, i64::MAX)? {
        Some(id) => {
            &s.documents().iter().find(|d| i64::try_from(d.id).ok() == Some(id)).ok_or_else(|| p.bad(format!("no document {id} is open")))?.font
        }
        None => &doc.saved_whole(),
    };
    let found = crate::glyph_changes::glyph_changes(other, &doc.font, &*s.glyph_data()?);
    Ok(json!({"changed": found.changed, "deleted": found.deleted, "following": found.following.len()}))
}

fn revert_to_saved(s: &mut Session, v: &Value) -> Result<Value> {
    let _ = Params::new("file.revertToSaved", v)?;
    let (doc, before, saved) = (s.doc()?.id, Arc::clone(&s.doc()?.font), Arc::clone(&s.doc()?.saved));
    // A file without masks and adjustments has pictures in their place.
    let whole = s.doc()?.saved_whole();
    let glyphs = saved.glyphs.len();
    let renamed = glyph_renames::reversed(&s.doc()?.renames_since_saved());
    s.edit_told("Revert to Saved", |f, told| {
        told.lock = Lock::MayOpen;
        *f = glyphcraft_model::Font::clone(&whole);
        (told.renames, told.stands) = (renamed, true);
        Ok(())
    })?;
    s.replaced_the_font(&before);
    // The same font as the saved one, so the document counts as unchanged. With what its file cannot hold it stays unsaved, as it
    // was after the save.
    let now = s.doc_mut()?;
    now.font = Arc::clone(&whole);
    now.set_saved(saved);
    s.note_file(doc, before, whole);
    Ok(json!({"glyphs": glyphs}))
}
