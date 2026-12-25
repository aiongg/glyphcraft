//! The compiled font files Text Preview draws in place of the document (rows `textPreview.fontFiles`,
//! `textPreview.exportedFonts`): the query `textPreview.fontFiles`, which lists the last export's or a folder's, and
//! [`open`], which reads one for `textPreview.layout` and `textPreview.render`.
//!
//! - The last export is what the last export command of the session wrote ([`note_export`]). The session forgets it when
//!   it ends.
//! - A file is read under the engine's size limit, unwrapped (WOFF, WOFF2, one member of a collection), decompiled for
//!   its cmap, metrics and glyph names, and shaped with its own layout tables; nothing of the open document takes part.
//! - What was read is kept by path while the file's size and modification time stay the same, so an export over it shows
//!   at the next call.
//! - Each file passes the automation read root before it is opened, also one a folder links to or an export wrote.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use glyphcraft_model::Font;
use glyphcraft_tables::sfnt;
use glyphcraft_textlayout::PreviewShaper;
use glyphcraft_textlayout::shaping::Tag;
use serde_json::{Value, json};
use skrifa::MetadataProvider;
use skrifa::raw::{FontRef, TableProvider};
use skrifa::string::StringId;

use super::*;
use crate::params::Params;
use crate::preview_font::DrawnFont;
use crate::{EngineError, file_access};

/// Most font files one answer lists, and the last export keeps.
pub const MAX_FONT_FILES: usize = 64;
/// Most folder entries looked at for font files.
const MAX_ENTRIES: usize = 10_000;
/// Fonts kept open.
const MAX_KEPT_FONTS: usize = 4;
/// Files whose names are kept.
const MAX_KEPT_NAMES: usize = 1_024;
/// Longest family or style name listed, in characters.
const MAX_NAME: usize = 500;
/// Most entries of a reply looked at for the fonts an export wrote.
const MAX_REPLIES: usize = 10_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "textPreview.fontFiles",
            "List Preview Font Files",
            [],
            None,
            "{source?: \"lastExport\" | \"folder\" (default: \"folder\" with `folder`, else \"lastExport\"), folder?: path (with \"folder\")} the compiled font files Text Preview can draw: those the last export of this session wrote, in the order it wrote them, or the ones in a folder (.ttf, .otf, .woff, .woff2, .ttc and .otc, by name; not in its subfolders), at most 64. Each is read for its names; a file that cannot be read is listed with why. Give a `path` to `textPreview.layout` or `textPreview.render` as `font`. Ask again to follow the files: an unchanged file is not read twice → {source, folder: path | null, files: [{path, file: its name, family, style (of the first font), faces: number of fonts in it, modified: seconds since 1970 | null, error?}], truncated: bool (there are more)}",
            always,
            font_files
        )
        .files(const { &[FileParam::read("folder")] }),
    ]
}

/// Whether `path` names a compiled font file, by its extension.
pub fn is_font_file(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    matches!(ext.as_deref(), Some("ttf" | "otf" | "woff" | "woff2" | "ttc" | "otc"))
}

// ---------- the last export ----------

/// The font files the last export wrote, and whether it wrote more than are kept.
#[derive(Default)]
struct LastExport {
    files: Vec<PathBuf>,
    more: bool,
}

/// Whether `reply` is an export's: it lists the fonts, collections or profiles built, itself or in a step of a batch.
fn is_export(reply: &Value) -> bool {
    let lists = |v: &Value| ["fonts", "collections", "profiles"].iter().any(|key| v.get(key).is_some_and(Value::is_array));
    lists(reply) || reply.get("results").and_then(Value::as_array).is_some_and(|steps| steps.iter().take(MAX_REPLIES).any(lists))
}

/// Keeps the font files among `written` as the last export, when a command that succeeded with `reply` exported fonts.
/// A command that wrote none leaves the export before it.
pub(crate) fn note_export(s: &mut Session, reply: &Value, written: &[PathBuf]) {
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

// ---------- listing ----------

/// What a file looked like when it was read: its size and modification time.
type Stamp = (u64, SystemTime);

/// `None` for a file that is not on disk (the browser's file store) or tells no time: it is read each time.
fn stamp(path: &Path) -> Option<Stamp> {
    if glyphcraft_format::output::held(path).is_some() {
        return None;
    }
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// What the list says of a file.
#[derive(Clone)]
struct Names {
    family: String,
    style: String,
    faces: u32,
}

/// The names read, by path.
#[derive(Default)]
struct KeptNames(HashMap<PathBuf, (Stamp, std::result::Result<Names, String>)>);

fn font_files(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("textPreview.fontFiles", v)?;
    let folder = p.opt_str("folder")?;
    let (source, paths, truncated) = match (p.opt_str("source")?, folder) {
        (None | Some("folder"), Some(folder)) => {
            let (paths, more) = in_folder(Path::new(folder)).map_err(|e| p.bad(e))?;
            ("folder", paths, more)
        }
        (Some("folder"), None) => return Err(p.bad("`source` \"folder\" needs `folder`")),
        (None | Some("lastExport"), None) => {
            let last = s.slot::<LastExport>();
            let mut files = last.map(|l| l.files.clone()).unwrap_or_default();
            // Neither where the person exported to nor whether the file is still there.
            files.retain(|path| file_access::may_tell(path));
            ("lastExport", files, last.is_some_and(|l| l.more && file_access::current().is_none()))
        }
        (Some("lastExport"), Some(_)) => return Err(p.bad("`folder` goes with `source` \"folder\"")),
        (Some(other), _) => {
            return Err(p.bad(format!("`source` must be 'lastExport' or 'folder', got '{}'", other.chars().take(16).collect::<String>())));
        }
    };
    let mut files = Vec::with_capacity(paths.len());
    for path in &paths {
        crate::work::check()?;
        files.push(entry(s, path));
    }
    Ok(json!({ "source": source, "folder": folder, "files": files, "truncated": truncated }))
}

/// The font files of `folder` by name, at most [`MAX_FONT_FILES`], and whether there are more or the folder holds more
/// entries than are looked at.
fn in_folder(folder: &Path) -> std::result::Result<(Vec<PathBuf>, bool), String> {
    let mut out: Vec<PathBuf> =
        glyphcraft_format::output::held_files(Some(folder)).into_iter().map(|(p, _)| p).filter(|p| p.parent() == Some(folder)).collect();
    let mut unread = false;
    if !glyphcraft_format::output::held_dir(folder) {
        let entries = crate::file_access::read_dir(folder).map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
        let mut entries = entries.map(|e| e.map(|e| e.path()));
        out.extend(entries.by_ref().take(MAX_ENTRIES).flatten());
        unread = entries.next().is_some();
    }
    out.retain(|p| is_font_file(p) && crate::io::is_file(p));
    out.sort();
    out.dedup();
    let more = unread || out.len() > MAX_FONT_FILES;
    out.truncate(MAX_FONT_FILES);
    Ok((out, more))
}

fn entry(s: &mut Session, path: &Path) -> Value {
    let at = stamp(path);
    let modified = at.and_then(|(_, time)| time.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs_f64());
    let file = path.file_name().map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy());
    let mut out = json!({ "path": path.to_string_lossy(), "file": file, "family": "", "style": "", "faces": 0, "modified": modified });
    let read = file_access::check_read(path).and_then(|()| names_of(s, path, at));
    if let Some(map) = out.as_object_mut() {
        match read {
            Ok(names) => {
                map.insert("family".into(), json!(names.family));
                map.insert("style".into(), json!(names.style));
                map.insert("faces".into(), json!(names.faces));
            }
            Err(why) => {
                map.insert("error".into(), json!(why));
            }
        }
    }
    out
}

fn names_of(s: &mut Session, path: &Path, at: Option<Stamp>) -> std::result::Result<Names, String> {
    let kept = &mut s.slot_mut::<KeptNames>().0;
    if let (Some(at), Some((then, names))) = (at, kept.get(path))
        && at == *then
    {
        return names.clone();
    }
    let read = read_names(path);
    if let Some(at) = at {
        if kept.len() >= MAX_KEPT_NAMES {
            kept.clear();
        }
        kept.insert(path.to_path_buf(), (at, read.clone()));
    }
    read
}

fn read_names(path: &Path) -> std::result::Result<Names, String> {
    let bytes = compiled(path).map_err(|e| e.to_string())?;
    let faces = face_count(&bytes).map_err(|e| e.to_string())?;
    let first = single(&bytes, 0).map_err(|e| e.to_string())?;
    let font = readable(&first)?;
    let (family, style) = family_and_style(&font);
    Ok(Names { family, style, faces })
}

/// The font in `sfnt`, when it holds the tables text is laid out from.
fn readable(sfnt: &[u8]) -> std::result::Result<FontRef<'_>, String> {
    let why = |e: skrifa::raw::ReadError| format!("the font cannot be read: {e}");
    let font = FontRef::new(sfnt).map_err(why)?;
    font.head().map_err(why)?;
    font.maxp().map_err(why)?;
    font.hhea().map_err(why)?;
    font.hmtx().map_err(why)?;
    font.cmap().map_err(why)?;
    Ok(font)
}

/// The typographic names, else the names of the four-style family.
fn family_and_style(font: &FontRef<'_>) -> (String, String) {
    let name = |ids: [StringId; 2]| {
        let found = ids.into_iter().find_map(|id| font.localized_strings(id).english_or_first());
        found.map(|text| text.chars().take(MAX_NAME).collect::<String>()).unwrap_or_default()
    };
    (name([StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME]), name([StringId::TYPOGRAPHIC_SUBFAMILY_NAME, StringId::SUBFAMILY_NAME]))
}

// ---------- reading one ----------

/// The bytes of a compiled font file: an sfnt, a collection, or either in WOFF or WOFF2.
fn compiled(path: &Path) -> Result<Vec<u8>> {
    let bytes = crate::io::read_file(path)?;
    match glyphcraft_container::sniff(&bytes) {
        Some(_) => Ok(bytes),
        None => Err(EngineError::Input(format!("{} is not a compiled font (TrueType, OpenType, WOFF, WOFF2 or a collection)", path.display()))),
    }
}

fn unwrapped(bytes: &[u8]) -> Result<std::borrow::Cow<'_, [u8]>> {
    glyphcraft_container::to_sfnt(bytes).map_err(|e| EngineError::Input(e.to_string()))
}

fn face_count(bytes: &[u8]) -> Result<u32> {
    Ok(sfnt::face_count(&unwrapped(bytes)?)?)
}

/// Member `face` of `bytes` as an sfnt of its own.
fn single(bytes: &[u8], face: u32) -> Result<Vec<u8>> {
    let bytes = unwrapped(bytes)?;
    let count = sfnt::face_count(&bytes)?;
    if face >= count {
        return Err(EngineError::Io(format!(
            "the file holds {count} {fonts}; `face` {face} does not exist",
            fonts = glyphcraft_model::noun(count, "font", "fonts")
        )));
    }
    if glyphcraft_container::sniff(&bytes) == Some(glyphcraft_container::Kind::Collection) {
        return Ok(sfnt::write(&sfnt::read(&bytes, face)?, &sfnt::WriteOptions::default())?);
    }
    Ok(bytes.into_owned())
}

/// A compiled font file, read.
pub(super) struct FileFont {
    pub path: PathBuf,
    pub face: u32,
    pub family: String,
    pub style: String,
    /// The file as a document: its glyphs with the file's names, code points and metrics.
    pub font: Arc<Font>,
    /// The master of `font` at the file's default location; a static font has one.
    pub master: String,
    /// Shapes with the file's own layout tables, or why it cannot.
    pub shaper: std::result::Result<Arc<PreviewShaper>, String>,
    /// The file's bytes, to draw from.
    pub drawn: Arc<DrawnFont>,
}

impl FileFont {
    /// How a reply names the file.
    pub fn json(&self) -> Value {
        json!({ "path": self.path.to_string_lossy(), "face": self.face, "family": self.family, "style": self.style })
    }
}

/// The fonts read last, newest last.
#[derive(Default)]
struct KeptFonts(VecDeque<(PathBuf, u32, Stamp, Arc<FileFont>)>);

/// The compiled font at `path`, member `face` of a collection; read again when the file changed.
pub(super) fn open(s: &mut Session, p: &Params, path: &Path, face: u32) -> Result<Arc<FileFont>> {
    file_access::check_read(path).map_err(|e| p.bad(e))?;
    // Taken before the file is read: a write in between makes the next call read it again.
    let at = stamp(path);
    let kept = &mut s.slot_mut::<KeptFonts>().0;
    if let Some(i) = kept.iter().position(|(k, f, ..)| k == path && *f == face) {
        let found = kept.remove(i);
        if let Some(found) = found.filter(|(_, _, then, _)| at == Some(*then)) {
            let font = Arc::clone(&found.3);
            kept.push_back(found);
            return Ok(font);
        }
    }
    let read = Arc::new(read(path, face)?);
    if let Some(at) = at {
        while kept.len() >= MAX_KEPT_FONTS {
            kept.pop_front();
        }
        kept.push_back((path.to_path_buf(), face, at, Arc::clone(&read)));
    }
    Ok(read)
}

fn read(path: &Path, face: u32) -> Result<FileFont> {
    let sfnt = single(&compiled(path)?, face)?;
    let (family, style, features) = {
        let font = readable(&sfnt).map_err(|e| EngineError::Io(format!("{}: {e}", path.display())))?;
        let (family, style) = family_and_style(&font);
        (family, style, feature_tags(&font))
    };
    // The decompiler gives one glyph per glyph id, in order.
    let font = glyphcraft_decompile::decompile(&sfnt, None)?.font;
    font.check()?;
    let master = glyphcraft_model::axes::origin(&font)
        .or_else(|| font.masters.first())
        .map(|m| m.id.clone())
        .ok_or_else(|| EngineError::Io(format!("{}: the font has no master", path.display())))?;
    let glyph_order: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    let bytes: Arc<[u8]> = Arc::from(sfnt);
    let shaper = PreviewShaper::new(Arc::clone(&bytes), &glyph_order, &[], &features).map(Arc::new).map_err(|e| e.to_string());
    Ok(FileFont {
        path: path.to_path_buf(),
        face,
        family,
        style,
        font: Arc::new(font),
        master,
        shaper,
        drawn: Arc::new(DrawnFont { bytes, glyph_order }),
    })
}

/// The features of the font's `GSUB` and `GPOS`.
fn feature_tags(font: &FontRef<'_>) -> Vec<Tag> {
    let mut out = Vec::new();
    if let Ok(list) = font.gsub().and_then(|table| table.feature_list()) {
        out.extend(list.feature_records().iter().map(|r| Tag::new(&r.feature_tag().to_be_bytes())));
    }
    if let Ok(list) = font.gpos().and_then(|table| table.feature_list()) {
        out.extend(list.feature_records().iter().map(|r| Tag::new(&r.feature_tag().to_be_bytes())));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reply without built fonts, or a command that wrote no font, leaves the export before it.
    #[test]
    fn only_an_export_that_wrote_fonts_is_kept() {
        let mut s = Session::new();
        let kept = |s: &Session| s.slot::<LastExport>().map(|l| l.files.len()).unwrap_or(0);
        let ttf = [PathBuf::from("/out/A.ttf"), PathBuf::from("/out/A.woff2"), PathBuf::from("/out/report.txt")];
        note_export(&mut s, &json!({"files": ["/out/A.ttf"]}), &ttf);
        assert_eq!(kept(&s), 0, "a table edit writes a font but exports none");
        note_export(&mut s, &json!({"fonts": []}), &ttf);
        assert_eq!(kept(&s), 2);
        note_export(&mut s, &json!({"fonts": []}), &[]);
        note_export(&mut s, &json!({"fonts": []}), &[PathBuf::from("/out/a.pdf")]);
        assert_eq!(kept(&s), 2, "a planned export writes nothing");
        note_export(&mut s, &json!({"results": [{}, {"profiles": []}]}), &ttf[..1]);
        assert_eq!(kept(&s), 1, "a step of a batch exports too");
        let many: Vec<PathBuf> = (0..=MAX_FONT_FILES).map(|i| PathBuf::from(format!("/out/{i}.otf"))).collect();
        note_export(&mut s, &json!({"collections": []}), &many);
        assert_eq!(kept(&s), MAX_FONT_FILES);
        assert!(s.slot::<LastExport>().is_some_and(|l| l.more));
    }
}
