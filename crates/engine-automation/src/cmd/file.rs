//! Part of `cmd::file`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::file::*;

use std::sync::Arc;

use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::*;
use crate::params::Params;

pub fn open(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("file.open", p)?;
    let text = p.str("path")?;
    let path = crate::io::font_path(std::path::PathBuf::from(text));
    if crate::project::is_project_file(&path) {
        return super::project::open_project(s, &json!({ "path": text }));
    }
    let face = p.opt_int("face", 0, i64::from(u16::MAX))?.map(|f| f as u32);
    let faces = match p.opt_array("faces")? {
        None => None,
        Some(list) => {
            let mut out: Vec<u32> = Vec::new();
            for v in list {
                let n = v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n <= u32::from(u16::MAX));
                out.push(n.ok_or_else(|| p.bad("`faces` must be a list of member numbers"))?);
            }
            if face.is_some() || out.iter().collect::<std::collections::HashSet<_>>().len() != out.len() {
                return Err(p.bad("`faces` lists each member once and cannot be combined with `face`"));
            }
            Some(out)
        }
    };
    let by_setting = s.settings().get_bool(super::import_naming::KEEP_GLYPH_NAMES).unwrap_or(false);
    let keep_names = if p.get("keepGlyphNames").is_some() { Some(p.bool_or("keepGlyphNames", false)?) } else { None };
    // A file that is already open is shown, not opened a second time (`file.openTwiceActivates`).
    let open_already = if faces.is_some() { None } else { super::shared::find_open_face(s, &path, face) };
    if let Some(i) = open_already {
        s.set_active(i)?;
        remember(s, &path);
        let doc = s.doc()?;
        return Ok(
            json!({ "title": doc.title, "path": doc.path.as_ref().map(|p| p.to_string_lossy()), "alreadyOpen": true, "glyphs": doc.font.glyphs.len() }),
        );
    }
    let module = super::format_module::for_open(s, &p, &path)?;
    let found = crate::io::stamp_unread(&path);
    if module.is_some() && (face.is_some() || faces.is_some()) {
        return Err(p.bad("`face` and `faces` choose members of a font collection, which no format module reads"));
    }
    let mut native = false;
    let mut metrics_from = None;
    let mut newer = None;
    let mut through = None;
    let (font, mut warnings) = match (&faces, &module) {
        (Some(list), _) => super::collection_masters::open(&path, list)?,
        (None, Some(id)) => {
            let (font, warnings, opened) = super::format_module::open(s, &p, id, &path)?;
            through = Some(opened);
            (font, warnings)
        }
        (None, None) => crate::io::open_source_reporting(&path, face, &mut native, &mut metrics_from, Some(&mut newer))?,
    };
    let font = match p.opt_str("layer")? {
        Some(name) => with_layer(&p, font, name, &mut warnings)?,
        None => font,
    };
    // What is wrong with the files beside the source is said when the document gets them.
    let data = crate::project::glyph_data_for(&s.user_glyph_data, &font, &path, &mut Vec::new())?;
    // A module's font cannot make the host read other files.
    let font = match &module {
        Some(_) => font,
        None => crate::linked::resolve(&font, Some(&path), &data, &mut warnings)?.unwrap_or(font),
    };
    // A native file holds its composites' alignment and its glyphs' names, whatever format its
    // font was first read from.
    let as_written = native || module.is_some();
    let (font, unaligned) = if as_written { (font, 0) } else { super::shared::keep_placement(s, &data, font) };
    // A native file and a module's can have two names where the version has one place.
    let mut as_read = font;
    let (font, names) = glyphcraft_io_glyphs::names_in(&as_read, &as_read);
    // Its names are compared below. With its glyphs each one would be copied as the document numbers what it holds.
    as_read.glyphs = Default::default();
    warnings.extend(names.iter().map(|line| line.text.clone()));
    // A source keeps its names, so that saving it changes only what was edited.
    let keep_names = keep_names.unwrap_or(by_setting || glyphcraft_model::is_ufo_family(font.source.format));
    let glyph_data = crate::glyph_data::source_files(&path, &mut warnings);
    // Every reader checks the font it returns.
    s.push_document(font, Some(path.clone()));
    // Another program changed the file while it was read: the document has the stamp from before, so that it is told.
    let doc = s.doc_mut()?;
    if found.is_some() && doc.stamp != found && crate::io::stamp_unread(&path) != found {
        doc.stamp = found;
    }
    if native {
        s.doc_mut()?.set_file_format(crate::io::native_format(&path));
    }
    if let Some(through) = through {
        s.doc_mut()?.set_ext(through);
    }
    if let Some(version) = newer {
        mark_newer(s.doc_mut()?, version);
    }
    if !glyph_data.is_empty() {
        let files: Vec<(&str, &[u8])> = glyph_data.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        warnings.extend(s.set_source_glyph_data(&files)?);
    }
    s.load_source_filters(&path, &mut warnings)?;
    // After the glyph data beside the source is in place, so its names count.
    let renamed = if keep_names || as_written { 0 } else { super::import_naming::name_imported(s, &mut warnings) };
    let member = face.filter(|_| super::collection::is_collection_file(&path));
    if let Some(face) = member {
        let doc = s.doc_mut()?;
        doc.title = member_title(&doc.font).unwrap_or_else(|| format!("{} {}", doc.title, u64::from(face) + 1));
        doc.set_ext(crate::CollectionFace(face));
    }
    // The file has the names as they were, so the document counts as changed. One that Save cannot write stays as it was opened.
    let doc = s.doc_mut()?;
    if !names.is_empty() && crate::io::SaveFormat::of_source(doc.file_format()).is_some() {
        let mut saved = Font::clone(&doc.font);
        saved.family_name.clone_from(&as_read.family_name);
        saved.info = Arc::clone(&as_read.info);
        for (style, was) in Arc::make_mut(&mut saved.instances).iter_mut().zip(as_read.instances.iter()) {
            style.name.clone_from(&was.name);
            style.properties = was.properties.clone();
        }
        doc.set_saved(Arc::new(saved));
    }
    super::file_questions::keep_warnings(doc, &warnings);
    let doc = s.doc()?;
    let save_format = crate::io::SaveFormat::of_source(doc.file_format());
    let format = match doc.file_format() {
        glyphcraft_model::SourceFormat::Binary => Some("binary"),
        glyphcraft_model::SourceFormat::Ufoz => Some("ufoz"),
        _ => save_format.map(|f| f.name()),
    };
    let version = doc.font.source.glyphs_version.or(doc.font.source.ufo_version);
    let mut reply = json!({
        "title": doc.title, "path": doc.path.as_ref().map(|p| p.to_string_lossy()), "format": format,
        "version": version, "glyphs": doc.font.glyphs.len(), "masters": doc.font.masters.len(), "viewOnly": save_format.is_none(), "warnings": warnings,
        "unaligned": unaligned, "renamed": renamed,
    });
    if let (Some(version), Some(map)) = (newer, reply.as_object_mut()) {
        map.insert("format".into(), json!(crate::format_name(crate::io::native_format(&path))));
        map.insert("newerVersion".into(), json!(version));
    }
    if let (Some(id), Some(map)) = (&module, reply.as_object_mut()) {
        map.insert("module".into(), json!(id));
    }
    if let (Some(face), Some(map)) = (member, reply.as_object_mut()) {
        map.insert("face".into(), json!(face));
    }
    if let (Some(file), Some(map)) = (metrics_from, reply.as_object_mut()) {
        map.insert("metricsFrom".into(), json!(file));
    }
    if let (Some(list), Some(map)) = (&faces, reply.as_object_mut()) {
        map.insert("faces".into(), json!(list));
    }
    remember(s, &path);
    Ok(reply)
}

/// Longest title taken from a collection member's names, in characters.
const MAX_MEMBER_TITLE: usize = 100;

/// The title of a document opened from a collection member: its family and style, which Save As
/// offers as the file name, so characters a file name cannot have become hyphens. `None` when it
/// has no family name.
fn member_title(font: &Font) -> Option<String> {
    let family = font.family_name.trim();
    let style = font.masters.first().map(|m| m.name.trim()).unwrap_or_default();
    let name = if style.is_empty() { family.to_string() } else { format!("{family} {style}") };
    let safe = |c: char| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c };
    (!family.is_empty()).then(|| name.chars().take(MAX_MEMBER_TITLE).map(safe).collect())
}

/// Puts a document just opened or saved first in the recent documents. The list is a
/// convenience: a path it cannot keep leaves it as it was and does not fail the command.
pub fn remember(s: &mut Session, path: &std::path::Path) {
    if let Err(e) = s.settings_mut().remember_document(path) {
        log::warn!("recent documents: {e}");
    }
}

/// Makes `doc`, read from a native file of the newer format `version`, view-only as a compiled
/// font's is: Save has no format until Save As gives the document a file.
pub fn mark_newer(doc: &mut crate::DocState, version: u32) {
    doc.set_ext(crate::NewerFile { version, drop_accepted: false });
    doc.set_file_format(glyphcraft_model::SourceFormat::Binary);
}
