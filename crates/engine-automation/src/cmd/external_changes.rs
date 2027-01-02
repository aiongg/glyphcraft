//! Changes another program made to an open document's files (`file.reviewExternalChanges`,
//! `io.watchSourceOnDisk`).
//!
//! The file is read again as `file.open` reads it and compared three ways by model equality: the
//! document, the file as it was last read or written here (the base) and the file as it is. After a
//! save the base is what reading the written files gives ([`FileBase`]), not the document's own
//! font: the two spell some things differently, and a format leaves things out. An item is listed
//! when the file changed it since the base and the document does not already have it as the file
//! does, glyph by glyph and layer by layer, plus the font-level parts in [`PARTS`]. What only the
//! document changed is never listed, so taking every change keeps the document's own edits.
//! Accepted items are taken from the file as one undo step; the rest stay as the document has them.
//!
//! The document's stamp (what its files looked like when last read or written here) decides
//! whether `file.save` asks before overwriting. A review that leaves nothing listed out (nothing
//! listed, or every item accepted) refreshes the stamp, makes the file the new base and takes its
//! changes into the document's `saved` font, so the next save writes without asking. After a
//! refusal the stamp stays as it was, so `file.save` refuses until `force: true`: saving would
//! overwrite what the other program wrote.
//!
//! Watching compares stamps only (file count, sizes, newest modification time) and reads no file. [`changed_on_disk`]
//! looks at every open document at once; `file.changedOnDisk` answers with it. A window looks again and again, so it
//! takes [`looks`], which run on another thread ([`DiskLook::look`]) and hold back what may be no change of another
//! program's.
#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use glyphcraft_hinting::Source;
use glyphcraft_model::{AxisId, Font, Glyph, GlyphTable, Layer};
use serde_json::{Value, json};

use super::metric_defs::{JoinedReferences, ReferenceLists, first_and_more, same_but_references};
use super::{CommandSpec, cmd};
use crate::io::{LeftFiles, SaveFormat};
use crate::locks::{self, Lock};
use crate::params::Params;
use crate::{DocState, EngineError, Result, Session};

/// Most items one `accept` list may name.
pub const MAX_ACCEPT_ITEMS: usize = 500_000;
/// Most lines on each side of the part of a glyph's text that differs, for the line difference;
/// longer texts list the whole differing part as removed, then added.
pub const MAX_DIFF_LINES: usize = 1_500;
/// Most lines a glyph's text difference returns.
pub const MAX_TEXT_LINES: usize = 20_000;

/// The font-level parts compared besides the glyphs, in the order they are listed.
pub const PARTS: [&str; 10] = ["info", "axes", "masters", "instances", "kerning", "features", "groups", "glyphOrder", "bitmapStrikes", "other"];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "file.reviewExternalChanges",
        "Review External Changes",
        [],
        None,
        "{font?: number | string, accept?: [{glyph: name, layer?: id, attributes?: bool} | {part: name}] | \"all\" | \"none\", glyph?: name} read the file of an open document again (font: its position among the open documents, its title, the path it was opened from or its reference; default the active one) and list what the file changed since the document last read or wrote it, where the document does not already match: glyphs added, removed or changed (by layer, and attributes for the glyph's own data apart from its layers) and the font-level parts info, axes, masters, instances, kerning, features, groups, glyphOrder, bitmapStrikes and other. What only the document changed is not listed; conflict marks what both changed. Without accept it only reports. accept takes the named items from the file as one undo step and keeps the document's version of the rest: {glyph} every listed item of the glyph, {glyph, layer} one layer, {glyph, attributes: true} the glyph's own data, {part} a font-level part; \"all\" takes everything, \"none\" nothing. A locked glyph whose layers or metrics keys an accepted item would change stays as it is, is listed under skipped and counts as rejected; when the masters or the axes are accepted too, it refuses the review. The document's locks stay on: a glyph the file has unlocked is named in warnings. When nothing listed is left out, a later save writes without asking; after a refusal, file.save refuses until force: true. glyph: also return that glyph's stored text as a line difference, the file's lines as additions and the document's as removals → {index, title, path, modified, changed, glyphs: [{glyph, change: \"added\"|\"removed\"|\"changed\", locked, conflict, attributes, layers: [{layer, name, change}]}], parts: [{part, conflict}], accepted?, rejected?, skipped?: [{glyph, reason}] (with accept), saveNeedsForce, text?: [{op: \" \"|\"-\"|\"+\", text}] (at most 20000 lines), textTruncated?: bool (lines past 20000 left out), warnings: [what reading the file reported, such as parts it could not read, the glyphs with an intermediate layer left out of interpolation since another source stands at its place now, the masters that came to one place, the instances that could not stay in their style-linked family, and whether the text was cut]}",
        has_file,
        review
    )]
}

/// The document's file as it was last read or written here, where that is another font than the document's `saved` one.
pub(super) enum FileBase {
    /// A save here wrote it. It is worked out when a review needs it ([`written_base`]), so a save costs nothing more.
    Written {
        /// The font the files were made from.
        font: Arc<Font>,
        format: SaveFormat,
        /// The files beside them that were there already.
        left: LeftFiles,
    },
    /// A review read it.
    Read(Arc<Font>),
}

/// Notes that a save of `doc` wrote `font` to its file in `format`; called before the document's `saved` font is
/// replaced. With `changed`, another program had changed that file, and the save was forced: of the files `left` beside
/// the written ones, only those the document knew are taken for its own, so a review still lists the others.
pub fn note_written(doc: &mut DocState, font: Arc<Font>, format: SaveFormat, mut left: LeftFiles, changed: bool) {
    if changed {
        let in_font = |font: &Font, ufo: &str, path: &str, bytes: &[u8]| {
            let held = if ufo.is_empty() { font.files.0.get(path) } else { font.files.0.get(&format!("{ufo}/{path}")) };
            held.is_some_and(|held| **held == *bytes)
        };
        let before = doc.ext::<FileBase>();
        left.retain(|ufo, path, bytes| {
            in_font(&doc.saved, ufo, path, bytes)
                || match before {
                    Some(FileBase::Written { left, .. }) => left.holds(ufo, path, bytes),
                    Some(FileBase::Read(read)) => in_font(read, ufo, path, bytes),
                    None => false,
                }
        });
    }
    doc.set_ext(FileBase::Written { font, format, left });
}

/// What the file of `doc` at `path` gave when it was last read here, or would have given right after the last save;
/// `None` when that is the document's `saved` font.
#[cfg(not(target_arch = "wasm32"))]
fn file_base(s: &Session, doc: &DocState, path: &std::path::Path) -> Option<Arc<Font>> {
    match doc.ext::<FileBase>()? {
        FileBase::Read(font) => Some(Arc::clone(font)),
        // Files that do not read back leave the document's own font to compare with.
        FileBase::Written { font, format, left } => written_base(s, path, font, *format, left)
            .ok()
            .flatten()
            .map(|base| Arc::new(doc.ids.of_document(&base, &[&doc.saved, &doc.font]).into_owned())),
    }
}

/// The files a save of `font` to `path` wrote, made again and read as [`read_disk`] reads them, with the files `left`
/// beside them. `None` where a format module reads `path`, which takes a file on disk.
#[cfg(not(target_arch = "wasm32"))]
fn written_base(s: &Session, path: &std::path::Path, font: &Font, format: SaveFormat, left: &LeftFiles) -> Result<Option<Font>> {
    if super::format_module::claimed(s, path)?.is_some() {
        return Ok(None);
    }
    let data = crate::project::glyph_data_for(&s.user_glyph_data, font, path, &mut Vec::new())?;
    let (font, native) = crate::io::prepare_save(font, &data, path, format)?.read_back(left)?;
    let font = crate::linked::resolve(&font, Some(path), &data, &mut Vec::new())?.unwrap_or(font);
    Ok(Some(if native { font } else { super::shared::keep_placement(s, &data, font).0 }))
}

fn has_file(s: &Session) -> std::result::Result<(), String> {
    if s.documents().iter().any(|d| d.path.is_some()) { Ok(()) } else { Err("no open document has a file".into()) }
}

/// An open document whose files changed on disk since they were last read or written here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskChange {
    /// The document's id ([`crate::DocState::id`]).
    pub doc: u64,
    /// Its position among the open documents when the check ran.
    pub index: usize,
    pub title: String,
    /// The document has unsaved edits.
    pub modified: bool,
    /// What the files look like now; the same change compares equal on a later check.
    #[cfg(not(target_arch = "wasm32"))]
    stamp: Option<crate::io::Stamp>,
}

impl DiskChange {
    /// Whether `other` is the same document with its files in the same state, whatever its position, title and unsaved
    /// edits are by then.
    pub fn same_state(&self, other: &DiskChange) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        let same = self.stamp == other.stamp;
        #[cfg(target_arch = "wasm32")]
        let same = true;
        same && self.doc == other.doc
    }
}

/// The open documents whose files changed on disk since they were last read or written here, by
/// their stamps alone (no file is read). A document whose file is gone is not listed, nor is one whose file was never
/// read or written here (recovered work whose file could not be read): there is nothing to compare with. The web app
/// has no files: nothing is listed there.
#[cfg(not(target_arch = "wasm32"))]
pub fn changed_on_disk(s: &Session) -> Vec<DiskChange> {
    s.documents()
        .iter()
        .enumerate()
        .filter_map(|(index, d)| {
            let read = d.stamp.as_ref()?;
            let now = d.stamp_now();
            (now.is_some() && now.as_ref() != Some(read)).then(|| DiskChange {
                doc: d.id,
                index,
                title: d.title.clone(),
                modified: d.modified(),
                stamp: now,
            })
        })
        .collect()
}

#[cfg(target_arch = "wasm32")]
pub fn changed_on_disk(s: &Session) -> Vec<DiskChange> {
    let _ = s;
    Vec::new()
}

/// How far the date of the files may be from the one they were read or saved with while nothing else differs.
const DATE_SLACK: Duration = Duration::from_secs(2);

/// A look at the files of one open document, to run on a thread of its own: a font can be thousands of files, on a drive
/// that is slow or gone.
#[derive(Clone, Debug)]
pub struct DiskLook {
    /// The document's id ([`crate::DocState::id`]).
    pub doc: u64,
    /// What its files looked like when they were last read or written here.
    read: crate::io::Stamp,
    files: Vec<PathBuf>,
}

/// What a [`DiskLook`] saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    /// The files are as they were read or written here.
    Same,
    /// Nothing can be said: they are gone, cannot all be looked at, or are being written right now.
    Unknown,
    Changed(DiskState),
}

/// The files of a document in a state another program gave them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskState {
    pub doc: u64,
    /// The document's own file or folder.
    pub file: PathBuf,
    read: crate::io::Stamp,
    now: crate::io::Stamp,
}

/// A look at each open document that was read from files or saved to them.
pub fn looks(s: &Session) -> Vec<DiskLook> {
    let look = |d: &DocState| Some(DiskLook { doc: d.id, read: d.stamp.clone()?, files: d.stamped_files() });
    s.documents().iter().filter_map(look).filter(|look| !look.files.is_empty()).collect()
}

impl DiskLook {
    /// Looks at the files; no file is read. Files that changed are looked at again after `settle`: while another
    /// program writes them they say nothing.
    pub fn look(&self, settle: Duration) -> Seen {
        let Ok(now) = crate::io::stamp_whole(&self.files) else { return Seen::Unknown };
        if now == self.read || now.same_but_date(&self.read, DATE_SLACK) {
            return Seen::Same;
        }
        std::thread::sleep(settle);
        match (crate::io::stamp_whole(&self.files), self.files.first()) {
            (Ok(again), Some(file)) if again == now => Seen::Changed(DiskState { doc: self.doc, file: file.clone(), read: self.read.clone(), now }),
            _ => Seen::Unknown,
        }
    }
}

impl DiskState {
    /// Whether it still says something about the document: it is open, and was neither read again nor saved since.
    pub fn applies(&self, s: &Session) -> bool {
        s.documents().iter().any(|d| d.id == self.doc && d.stamp.as_ref() == Some(&self.read) && d.path.as_ref() == Some(&self.file))
    }

    /// Whether `other` is the same document with its files in the same state.
    pub fn same_state(&self, other: &DiskState) -> bool {
        self.doc == other.doc && self.now == other.now
    }
}

#[cfg(target_arch = "wasm32")]
fn review(_: &mut Session, _: &Value) -> Result<Value> {
    Err(EngineError::Unsupported("reviewing changes on disk in the browser, which has no files".into()))
}

#[cfg(not(target_arch = "wasm32"))]
fn doc_is_native(s: &Session, i: usize) -> bool {
    s.documents().get(i).is_some_and(|doc| doc.file_format().is_native())
}

#[cfg(not(target_arch = "wasm32"))]
fn review(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.reviewExternalChanges", v)?;
    let i = target(s, &p)?;
    let doc = s.documents().get(i).ok_or(EngineError::NoDocument)?;
    let path = doc.path.clone().ok_or_else(|| p.bad(format!("{} has no file on disk: save it first", doc.title)))?;
    // Without a font the file was read into, every item of the file would count as changed by it.
    if doc.stamp.is_none() && doc.stamp_now().is_some() {
        return Err(p.bad(format!("{} was not read here: save elsewhere, or pass force: true to file.save", path.display())));
    }
    // What changed the file may have changed those beside it.
    s.look_again();
    // Taken before the read: a change made while reading shows on the next check.
    let stamp = doc.stamp_now();
    let (read, mut warnings) = read_disk(s, &path, doc.collection_face(), doc.ext::<crate::OpenedThrough>())?;
    let doc = s.documents().get(i).ok_or(EngineError::NoDocument)?;
    let (title, was_modified) = (doc.title.clone(), doc.modified());
    let (saved, cur) = (doc.saved.clone(), doc.font.clone());
    use super::kerning_group_edits::{Along, Version, keep_all_own_values};
    use crate::font_record::{same_font_but_dates, same_font_but_notes};
    let data = s.glyph_data_of(doc)?;
    let alike = |font: &Font| crate::stated_placement::comparable(font, &data);
    let base = file_base(s, doc, &path);
    // The file names its axes by its own numbers. In those of the document its places can be compared and taken.
    let states: Vec<&Font> = base.as_deref().into_iter().chain([&*saved, &*cur]).collect();
    let disk = doc.ids.of_document(&read, &states).into_owned();
    let disk = disk.scans_apart(&cur, Some(base.as_deref().unwrap_or(&saved))).unwrap_or(disk);
    let (saved_read, cur_read, disk_read) = (alike(&saved), alike(&cur), alike(&disk));
    let base_read = base.as_deref().map(alike);
    let base_read = base_read.as_ref().unwrap_or(&saved_read);
    // Two fonts can mean different zones and stems by one number, and the same by two: they are compared by those of the document.
    let lists = ReferenceLists::of(&cur_read);
    let mut references = JoinedReferences::default();
    let mut by_lists = |font: &Font| -> Result<Font> {
        let (own, mut font) = (ReferenceLists::of(&font.for_state(&cur_read)), font.clone());
        references.point(&mut font, &own, &lists)?;
        Ok(font)
    };
    let (base_named, saved_named, disk_named) = (by_lists(base_read)?, by_lists(&saved_read)?, by_lists(&disk_read)?);
    let mut diff = compare(&base_named, &saved_named, &cur_read, &disk_named);
    diff.leave_out_gone(base_read, &disk_read);
    let text = match p.opt_str("glyph")? {
        Some(name) => Some(glyph_text(&p, &cur_read, &disk_named, name)?),
        None => None,
    };
    let mut accept = parse_accept(&p, &diff)?;
    // `disk` counts as the saved state does. What goes into the document goes onto the axes it has now.
    let mut theirs = disk.for_state(&cur);
    let skipped = accept.as_mut().map(|picks| leave_locked(&cur_read, &disk_named, &diff, picks)).unwrap_or_default();
    let (accepted, rejected) = match &accept {
        Some(picks) => {
            let mut next = merge(&cur, &theirs, &diff, picks);
            // Each side's TrueType instructions count by its own zones and stems. Where the result has others, both are pointed at
            // those and merged again.
            let mut references = JoinedReferences::default();
            let lists = ReferenceLists::of(&next);
            let (mut mine, mut file) = ((*cur).clone(), (*theirs).clone());
            let moved = references.point(&mut mine, &ReferenceLists::of(&cur), &lists)?;
            let moved = references.point(&mut file, &ReferenceLists::of(&theirs), &lists)? || moved;
            let as_before = only_references(&diff, picks, [base_read, &disk_read], &cur_read);
            if moved || !as_before.is_empty() {
                // The numbers of what else comes from the file are read in its own drawings, so `file` keeps those.
                let mut taken = file.clone();
                keep_layers(&mut taken, &mine, &as_before);
                let left: BTreeSet<&str> = as_before.iter().filter(|one| !one.takes).map(|one| one.glyph).collect();
                if !left.is_empty() {
                    let of = first_and_more(left.into_iter());
                    warnings.push(format!(
                        "the TrueType instructions of {of} were changed here, and the file means other zones or stems by its own: those of the document stay"
                    ));
                }
                next = merge(&mine, &taken, &diff, picks);
                warnings.extend(references.finish(&mut next, &mut file)?);
                theirs = Cow::Owned(file);
            }
            let is_native = doc_is_native(s, i);
            if !is_native {
                // The file has neither masks nor adjustments, and finished pictures in their place.
                next.scans = Arc::clone(&cur.scans);
            }
            warnings.extend(crate::links::join_held(&mut next, [&cur, &theirs], &[]));
            warnings.extend(super::merged_layers::settle_places(&cur, &mut next));
            // The file does not say what another program renamed.
            warnings.extend(locks::keep(&mut next, &cur, &[]));
            // A list of styles taken from the file keeps its links as they are. Its names are the file's own only when everything is
            // taken; else they follow the family and style names with the rest of the document.
            let everything = picks.count(&diff) == diff.items();
            if picks.parts.contains("info") && !picks.parts.contains("instances") {
                let links = super::style_links::StyleLinks::of(&cur);
                warnings.extend(links.follow_merge(&mut next, &theirs, everything));
            } else if !everything {
                let mut before = (*cur).clone();
                if picks.parts.contains("instances") {
                    // The entries of the file can stand in another order, and their style names and stated names go together.
                    before.instances = next.instances.clone();
                }
                glyphcraft_io_glyphs::leave_other_fields(&mut before, &next, &theirs);
                warnings.extend(super::made_names::follow(&before, &mut next));
            }
            keep_all_own_values(p.command(), &mut next, &cur, &Along::Version(&Version::of_same(&theirs)))?;
            // What the file said when it was last read or written goes by the document's metrics as well.
            let held = base.as_deref().unwrap_or(&saved).for_state(&cur);
            let source = Source {
                file: &theirs,
                base: Some(&held),
                masters: HashMap::new(),
                glyphs: picks.glyphs.iter().filter(|(_, pick)| pick.whole || pick.attributes).map(|(name, _)| name.clone()).collect(),
                lines: if picks.parts.contains("masters") { theirs.masters.iter().map(|master| master.id.clone()).collect() } else { HashSet::new() },
            };
            if let Some(doc) = s.documents().get(i).filter(|_| !is_native) {
                doc.without_finished(&mut next);
            }
            // What was done on the pages in Trace Pages is in every file.
            if picks.parts.contains("other") {
                let pages: Vec<_> = theirs.scans.iter().chain(cur.scans.iter()).cloned().collect();
                next.take_scans(&pages);
                warnings.extend(crate::kept_pages::merge_work(&mut next, &cur, &theirs, base.as_deref().unwrap_or(&saved)));
            }
            replace_font(s, i, "Accept External Changes", next, &source)?;
            let accepted = picks.count(&diff);
            (accepted, diff.items().saturating_sub(accepted))
        }
        None => (0, diff.items()),
    };
    // Nothing on disk is left out of the document: saving writes the file's changes back with
    // the document's own, so it need not ask, and the file becomes the base of the next review.
    let merged = diff.is_empty() || (accept.is_some() && rejected == 0);
    if merged && let Some(doc) = s.docs_mut().get_mut(i) {
        doc.stamp = stamp;
        let same = same_font_but_notes(&alike(&doc.font), &disk_read);
        // The saved font takes what the file changed and keeps the rest, so the document's unsaved edits stay the only
        // difference between the two.
        let since = compare(base_read, &saved_read, &saved_read, &disk_read);
        let followed = if since.is_empty() {
            saved
        } else {
            let mut merged = merge(&saved, &disk, &since, &Picks::all(&since));
            // What finds no room was said of the document.
            let _ = crate::links::join_held(&mut merged, [&saved, &disk], &[]);
            doc.ids.number_state(&mut merged, &doc.font);
            Arc::new(merged)
        };
        if same || same_font_but_dates(&followed, &doc.font) {
            doc.set_saved(doc.font.clone());
        } else {
            // Its glyphs keep the names they had, but for what the file changed.
            doc.saved = followed;
            doc.follow_saved();
        }
        doc.recovered &= !same;
        let saved_is_file = if Arc::ptr_eq(&doc.saved, &doc.font) { same } else { same_font_but_notes(&alike(&doc.saved), &disk_read) };
        if saved_is_file {
            doc.remove_ext::<FileBase>();
        } else if !disk_read.same_as(base_read) {
            doc.set_ext(FileBase::Read(Arc::new(disk.clone())));
        }
    }
    let asks = !merged || s.documents().get(i).is_some_and(|d| d.recovered);
    let mut out = json!({
        "index": i, "title": title, "path": path.to_string_lossy(), "modified": was_modified, "changed": !diff.is_empty(),
        "glyphs": diff.glyphs.iter().map(|g| g.to_json(&cur, &disk)).collect::<Vec<_>>(),
        "parts": diff.parts.iter().map(|part| json!({ "part": part, "conflict": diff.part_conflicts.contains(part) })).collect::<Vec<_>>(),
        "saveNeedsForce": asks,
    });
    if let Some(o) = out.as_object_mut() {
        if accept.is_some() {
            o.insert("accepted".into(), json!(accepted));
            o.insert("rejected".into(), json!(rejected));
            o.insert("skipped".into(), Value::Array(skipped));
        }
        if let Some((text, cut)) = text {
            o.insert("text".into(), Value::Array(text.into_iter().map(|(op, line)| json!({ "op": op.to_string(), "text": line })).collect()));
            o.insert("textTruncated".into(), json!(cut));
            if cut {
                warnings.push(format!("the text difference is longer than {MAX_TEXT_LINES} lines; only the first {MAX_TEXT_LINES} are listed"));
            }
        }
        o.insert("warnings".into(), json!(warnings));
    }
    Ok(out)
}

/// The position of the document `font` names, else of the active one.
fn target(s: &Session, p: &Params) -> Result<usize> {
    match p.get("font") {
        None => s.position_of(s.doc()?.id).ok_or(EngineError::NoDocument),
        Some(v) => super::shared::document_index(s, p, "font", v),
    }
}

/// The file as `file.open` would give it now, and what reading it reported. `through`: the format module and
/// parameters its document was opened with.
#[cfg(not(target_arch = "wasm32"))]
fn read_disk(s: &Session, path: &std::path::Path, face: Option<u32>, through: Option<&crate::OpenedThrough>) -> Result<(Font, Vec<String>)> {
    read_source(s, path, face, through).map(|(font, _, warnings)| (font, warnings))
}

/// The file's font as [`read_disk`] reads it, and whether the file is a native one, which Save can write: a format
/// module's is not.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_original(s: &Session, path: &std::path::Path, through: Option<&crate::OpenedThrough>) -> Result<(Font, bool)> {
    read_source(s, path, None, through).map(|(font, native, _)| (font, native))
}

#[cfg(not(target_arch = "wasm32"))]
fn read_source(s: &Session, path: &std::path::Path, face: Option<u32>, through: Option<&crate::OpenedThrough>) -> Result<(Font, bool, Vec<String>)> {
    crate::file_access::check_read(path).map_err(EngineError::Io)?;
    // A file a format module opened is read by it again, and is taken as written.
    let through = match through {
        Some(through) => Some((through.module.clone(), through.params.clone())),
        None => super::format_module::claimed(s, path)?.map(|module| (module, Default::default())),
    };
    if let Some((module, params)) = through {
        let (font, warnings) = super::format_module::read(s, &module, path, &params)?;
        return Ok((font, false, warnings));
    }
    let mut native = false;
    let (font, mut warnings) = crate::io::open_source(path, face, &mut native)?;
    let data = crate::project::glyph_data_for(&s.user_glyph_data, &font, path, &mut Vec::new())?;
    let font = crate::linked::resolve(&font, Some(path), &data, &mut warnings)?.unwrap_or(font);
    if native {
        return Ok((font, true, warnings));
    }
    let (font, _) = super::shared::keep_placement(s, &data, font);
    Ok((font, false, warnings))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// Only the file has it.
    Added,
    /// Only the document has it.
    Removed,
    Changed,
}

impl Change {
    fn name(self) -> &'static str {
        match self {
            Change::Added => "added",
            Change::Removed => "removed",
            Change::Changed => "changed",
        }
    }
}

/// How one glyph differs.
#[derive(Debug)]
struct GlyphDiff {
    name: String,
    change: Change,
    /// The glyph's own data apart from its layers differs (layer order included).
    attributes: bool,
    /// By layer id; empty for an added or removed glyph.
    layers: Vec<(String, Change)>,
    /// The document's glyph is locked.
    locked: bool,
    /// The document changed this glyph too since it was last read or written.
    conflict: bool,
}

impl GlyphDiff {
    /// The reviewable items: the whole glyph when it was added or removed, else its attributes
    /// and each layer.
    fn items(&self) -> usize {
        match self.change {
            Change::Added | Change::Removed => 1,
            Change::Changed => usize::from(self.attributes) + self.layers.len(),
        }
    }

    fn to_json(&self, cur: &Font, disk: &Font) -> Value {
        let layers: Vec<Value> = self
            .layers
            .iter()
            .map(|(id, change)| json!({ "layer": id, "name": layer_name(cur, disk, &self.name, id), "change": change.name() }))
            .collect();
        json!({
            "glyph": self.name, "change": self.change.name(), "locked": self.locked, "conflict": self.conflict, "attributes": self.attributes, "layers": layers,
        })
    }
}

/// What differs between the document and the file.
#[derive(Debug, Default)]
struct Diff {
    /// The document's glyphs in its order, then those only the file has, in the file's order.
    glyphs: Vec<GlyphDiff>,
    parts: Vec<&'static str>,
    /// The listed parts the document changed too.
    part_conflicts: Vec<&'static str>,
}

impl Diff {
    fn is_empty(&self) -> bool {
        self.glyphs.is_empty() && self.parts.is_empty()
    }

    fn items(&self) -> usize {
        self.glyphs.iter().map(GlyphDiff::items).sum::<usize>() + self.parts.len()
    }

    /// Leaves out the glyphs and layers that the document no longer has and the file stores as before, though their instructions name other
    /// zones or stems now: there is nothing left that could take those.
    fn leave_out_gone(&mut self, base: &Font, disk: &Font) {
        self.glyphs.retain_mut(|g| {
            let name = g.name.as_str();
            match g.change {
                Change::Added => base.glyphs.get(name) != disk.glyphs.get(name),
                Change::Removed => true,
                Change::Changed => {
                    g.layers.retain(|(id, change)| *change != Change::Added || layer_in(base, name, id) != layer_in(disk, name, id));
                    g.attributes || !g.layers.is_empty()
                }
            }
        });
    }

    fn glyph(&self, name: &str) -> Option<&GlyphDiff> {
        self.glyphs.iter().find(|g| g.name == name)
    }
}

/// The items the file changed since it was last read or written here (`base`) and that the document
/// (`cur`) does not already have as the file does. An item the document alone changed since `saved`,
/// its font at that time, is not listed; one that both changed is a conflict.
fn compare(base: &Font, saved: &Font, cur: &Font, disk: &Font) -> Diff {
    let mut diff = Diff::default();
    let mut seen = HashSet::new();
    let names = cur.glyphs.iter().chain(disk.glyphs.iter()).map(|g| g.name.as_str());
    for name in names {
        if !seen.insert(name) {
            continue;
        }
        let (b, c, d) = (base.glyphs.get(name).map(|g| &**g), cur.glyphs.get(name).map(|g| &**g), disk.glyphs.get(name).map(|g| &**g));
        if d == b || c == d {
            continue;
        }
        let entry = |change, attributes, layers| GlyphDiff {
            name: name.to_string(),
            change,
            attributes,
            layers,
            locked: c.is_some_and(|g| g.info.locked),
            conflict: c != saved.glyphs.get(name).map(|g| &**g),
        };
        match (c, d) {
            (None, Some(_)) => diff.glyphs.push(entry(Change::Added, false, Vec::new())),
            (Some(_), None) => diff.glyphs.push(entry(Change::Removed, false, Vec::new())),
            (Some(cg), Some(dg)) => {
                let attributes = !same_attributes(d, b) && !same_attributes(c, d);
                let layers = layer_changes(b, cg, dg);
                if attributes || !layers.is_empty() {
                    diff.glyphs.push(entry(Change::Changed, attributes, layers));
                }
            }
            (None, None) => {}
        }
    }
    diff.parts = PARTS.iter().copied().filter(|part| part_differs(disk, base, part) && part_differs(cur, disk, part)).collect();
    diff.part_conflicts = diff.parts.iter().copied().filter(|part| part_differs(cur, saved, part)).collect();
    diff
}

/// The glyphs' own data, and the order of the layers both have; a glyph only one side has differs.
fn same_attributes(a: Option<&Glyph>, b: Option<&Glyph>) -> bool {
    let (a, b) = match (a, b) {
        (None, None) => return true,
        (Some(a), Some(b)) => (a, b),
        _ => return false,
    };
    let common =
        |x: &Glyph, y: &Glyph| -> Vec<String> { x.layers.iter().filter(|l| y.layers.iter().any(|m| m.id == l.id)).map(|l| l.id.clone()).collect() };
    a.unicodes == b.unicodes
        && a.export == b.export
        && a.kern_groups == b.kern_groups
        && a.info == b.info
        && a.file_name == b.file_name
        && a.extra == b.extra
        && common(a, b) == common(b, a)
}

/// The layers the file changed since `base` that the document does not have as the file does, by
/// id, with how the document's layer differs from the file's.
fn layer_changes(base: Option<&Glyph>, cur: &Glyph, disk: &Glyph) -> Vec<(String, Change)> {
    fn find<'a>(g: Option<&'a Glyph>, id: &str) -> Option<&'a Layer> {
        g.and_then(|g| g.layers.iter().find(|l| l.id == id))
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for id in cur.layers.iter().chain(disk.layers.iter()).map(|l| l.id.as_str()) {
        if !seen.insert(id) {
            continue;
        }
        let (b, c, d) = (find(base, id), find(Some(cur), id), find(Some(disk), id));
        if d == b || c == d {
            continue;
        }
        let change = match (c, d) {
            (None, _) => Change::Added,
            (_, None) => Change::Removed,
            _ => Change::Changed,
        };
        out.push((id.to_string(), change));
    }
    out
}

/// A layer's name as the editor shows it: its master's name for a master layer, else the name it
/// stores, else its id.
fn layer_name(cur: &Font, disk: &Font, glyph: &str, id: &str) -> String {
    let layer = |f: &Font| -> Option<Layer> { f.glyphs.get(glyph).and_then(|g| g.layers.iter().find(|l| l.id == id).cloned()) };
    let Some(layer) = layer(cur).or_else(|| layer(disk)) else { return id.to_string() };
    if layer.is_master_layer()
        && let Some(m) = cur.masters.iter().chain(disk.masters.iter()).find(|m| m.id == layer.id)
    {
        return m.name.clone();
    }
    layer.info.name.clone().unwrap_or_else(|| id.to_string())
}

fn part_differs(a: &Font, b: &Font, part: &str) -> bool {
    fn ne<T: PartialEq>(x: &Arc<T>, y: &Arc<T>) -> bool {
        !Arc::ptr_eq(x, y) && x != y
    }
    match part {
        "info" => {
            a.family_name != b.family_name
                || a.units_per_em != b.units_per_em
                || a.version_major != b.version_major
                || a.version_minor != b.version_minor
                || ne(&a.info, &b.info) && !crate::font_record::same_but_notes(&a.info, &b.info)
        }
        "axes" => a.axes != b.axes,
        "masters" => ne(&a.masters, &b.masters) || a.metrics != b.metrics || a.stems != b.stems || a.numbers != b.numbers,
        "instances" => ne(&a.instances, &b.instances),
        "kerning" => ne(&a.kerning, &b.kerning),
        "features" => ne(&a.features, &b.features),
        "groups" => ne(&a.groups, &b.groups),
        "glyphOrder" => common_order(a, b) != common_order(b, a),
        "bitmapStrikes" => ne(&a.bitmap_strikes, &b.bitmap_strikes),
        "other" => {
            ne(&a.display_strings, &b.display_strings)
                || a.note != b.note
                || ne(&a.files, &b.files)
                || ne(&a.scans, &b.scans)
                || ne(&a.extra, &b.extra)
        }
        _ => false,
    }
}

/// `a`'s glyph names that `b` also has, in `a`'s order.
fn common_order<'a>(a: &'a Font, b: &Font) -> Vec<&'a str> {
    a.glyphs.iter().map(|g| g.name.as_str()).filter(|n| b.glyphs.get(n).is_some()).collect()
}

fn take_part(next: &mut Font, disk: &Font, part: &str) {
    match part {
        "info" => {
            next.family_name = disk.family_name.clone();
            next.units_per_em = disk.units_per_em;
            next.version_major = disk.version_major;
            next.version_minor = disk.version_minor;
            next.info = disk.info.clone();
        }
        "axes" => next.axes = disk.axes.clone(),
        "masters" => {
            next.masters = disk.masters.clone();
            next.metrics = disk.metrics.clone();
            next.stems = disk.stems.clone();
            next.numbers = disk.numbers.clone();
        }
        "instances" => next.instances = disk.instances.clone(),
        "kerning" => next.kerning = disk.kerning.clone(),
        "features" => next.features = disk.features.clone(),
        "groups" => next.groups = disk.groups.clone(),
        "glyphOrder" => {
            // The file's order for the glyphs it has; the document's own glyphs follow in theirs.
            let mut placed = HashSet::new();
            let mut order: Vec<Arc<Glyph>> = Vec::with_capacity(next.glyphs.len());
            for d in disk.glyphs.iter() {
                if let Some(g) = next.glyphs.get(&d.name)
                    && placed.insert(d.name.clone())
                {
                    order.push(g.clone());
                }
            }
            order.extend(next.glyphs.as_arcs().iter().filter(|g| !placed.contains(&g.name)).cloned());
            next.glyphs = GlyphTable::from_glyphs(order);
        }
        "bitmapStrikes" => next.bitmap_strikes = disk.bitmap_strikes.clone(),
        "other" => {
            next.scans = disk.scans.clone();
            next.display_strings = disk.display_strings.clone();
            next.note = disk.note.clone();
            next.files = disk.files.clone();
            next.extra = disk.extra.clone();
        }
        _ => {}
    }
}

/// What to take from the file for one glyph.
#[derive(Debug, Default)]
struct Pick {
    whole: bool,
    attributes: bool,
    layers: BTreeSet<String>,
}

impl Pick {
    /// Every listed item of the glyph. A changed glyph keeps the layers the file did not change.
    fn all_of(g: &GlyphDiff) -> Self {
        match g.change {
            Change::Added | Change::Removed => Pick { whole: true, ..Pick::default() },
            Change::Changed => Pick { whole: false, attributes: g.attributes, layers: g.layers.iter().map(|(id, _)| id.clone()).collect() },
        }
    }
}

/// The accepted items.
#[derive(Debug, Default)]
struct Picks {
    glyphs: BTreeMap<String, Pick>,
    parts: BTreeSet<&'static str>,
}

impl Picks {
    fn all(diff: &Diff) -> Self {
        Picks { glyphs: diff.glyphs.iter().map(|g| (g.name.clone(), Pick::all_of(g))).collect(), parts: diff.parts.iter().copied().collect() }
    }

    /// How many of the diff's items they cover.
    fn count(&self, diff: &Diff) -> usize {
        let glyphs: usize = diff
            .glyphs
            .iter()
            .map(|g| match self.glyphs.get(&g.name) {
                None => 0,
                Some(p) if p.whole => g.items(),
                Some(p) => usize::from(p.attributes && g.attributes) + g.layers.iter().filter(|(id, _)| p.layers.contains(id)).count(),
            })
            .sum();
        glyphs + self.parts.len()
    }
}

/// `accept`, checked against what differs; `None` when it is not given.
fn parse_accept(p: &Params, diff: &Diff) -> Result<Option<Picks>> {
    let items = match p.get("accept") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(s)) if s == "all" => return Ok(Some(Picks::all(diff))),
        Some(Value::String(s)) if s == "none" => return Ok(Some(Picks::default())),
        Some(Value::Array(items)) => items,
        Some(_) => return Err(p.bad("`accept` must be \"all\", \"none\" or a list of items")),
    };
    if items.len() > MAX_ACCEPT_ITEMS {
        return Err(p.bad(format!("`accept` has {} items; at most {MAX_ACCEPT_ITEMS}", items.len())));
    }
    let mut picks = Picks::default();
    for (n, item) in items.iter().enumerate() {
        let bad = |why: String| p.bad(format!("`accept` item {n}: {why}"));
        let obj = item.as_object().ok_or_else(|| bad("must be an object".into()))?;
        if let Some(part) = obj.get("part") {
            let part = part.as_str().ok_or_else(|| bad("`part` must be a string".into()))?;
            let known = diff.parts.iter().copied().find(|k| *k == part).ok_or_else(|| bad(format!("the part `{part}` did not change on disk")))?;
            picks.parts.insert(known);
            continue;
        }
        let name = obj.get("glyph").and_then(Value::as_str).ok_or_else(|| bad("needs `glyph` or `part`".into()))?;
        let g = diff.glyph(name).ok_or_else(|| bad(format!("the glyph `{name}` did not change on disk")))?;
        let layer = match obj.get("layer") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_str().ok_or_else(|| bad("`layer` must be a layer id".into()))?),
        };
        let attributes = match obj.get("attributes") {
            None | Some(Value::Null) => false,
            Some(v) => v.as_bool().ok_or_else(|| bad("`attributes` must be true or false".into()))?,
        };
        let pick = picks.glyphs.entry(name.to_string()).or_default();
        // A glyph only one side has is taken whole, whatever part of it the item names.
        if g.change != Change::Changed {
            pick.whole = true;
            continue;
        }
        match (layer, attributes) {
            (Some(_), true) => return Err(bad("give `layer` or `attributes`, not both".into())),
            (Some(id), false) => {
                if !g.layers.iter().any(|(l, _)| l == id) {
                    return Err(bad(format!("the layer `{id}` of `{name}` did not change on disk")));
                }
                pick.layers.insert(id.to_string());
            }
            (None, true) => {
                if !g.attributes {
                    return Err(bad(format!("the attributes of `{name}` did not change on disk")));
                }
                pick.attributes = true;
            }
            (None, false) => {
                let all = Pick::all_of(g);
                pick.attributes |= all.attributes;
                pick.layers.extend(all.layers);
            }
        }
    }
    Ok(Some(picks))
}

/// Takes the locked glyphs whose drawing the picked items would change out of `picks`, and returns their `skipped`
/// entries: they stay as the document has them. A new set of masters or axes needs every glyph, so with either picked
/// none is taken out, and a locked glyph the file changes refuses the whole review.
fn leave_locked(cur: &Font, disk: &Font, diff: &Diff, picks: &mut Picks) -> Vec<Value> {
    if picks.parts.contains("masters") || picks.parts.contains("axes") {
        return Vec::new();
    }
    let mut skipped = Vec::new();
    for g in diff.glyphs.iter().filter(|g| g.locked && g.change == Change::Changed) {
        let Some(pick) = picks.glyphs.get(&g.name) else { continue };
        let (Some(mine), Some(theirs)) = (cur.glyphs.get(&g.name), disk.glyphs.get(&g.name)) else { continue };
        let merged = merge_glyph(mine, theirs, pick.attributes, &pick.layers);
        if merged.layers != mine.layers || merged.info.metrics_keys != mine.info.metrics_keys {
            picks.glyphs.remove(&g.name);
            skipped.push(super::common::locked_entry(&g.name));
        }
    }
    skipped
}

/// A picked layer that the file stores as before, though its instructions name other zones or stems now.
struct StoredAsBefore<'d> {
    glyph: &'d str,
    layer: &'d str,
    /// Whether the document's instructions differ from the file's in the zones and stems alone, so that those of the file fit its drawing.
    takes: bool,
}

fn layer_in<'f>(font: &'f Font, glyph: &str, id: &str) -> Option<&'f Layer> {
    font.glyphs.get(glyph)?.layers.iter().find(|l| l.id == id)
}

/// The picked layers of which only the zones and stems may come from the file, or the document's own edits would be lost. `stored` are the
/// base and the file as they are stored.
fn only_references<'d>(diff: &'d Diff, picks: &Picks, stored: [&Font; 2], cur: &Font) -> Vec<StoredAsBefore<'d>> {
    let mut out = Vec::new();
    for g in &diff.glyphs {
        let Some(pick) = picks.glyphs.get(&g.name) else { continue };
        for (id, _) in g.layers.iter().filter(|(id, _)| pick.layers.contains(id)) {
            let [base, disk] = stored.map(|font| layer_in(font, &g.name, id));
            let (Some(base), Some(disk), Some(mine)) = (base, disk, layer_in(cur, &g.name, id)) else { continue };
            if base == disk {
                out.push(StoredAsBefore { glyph: &g.name, layer: id, takes: same_but_references(mine, disk) });
            }
        }
    }
    out
}

/// Puts the document's layers in place of those of `taken`, the file, for `as_before`, with the file's instructions where they fit.
fn keep_layers(taken: &mut Font, mine: &Font, as_before: &[StoredAsBefore<'_>]) {
    for one in as_before {
        let Some(mut layer) = layer_in(mine, one.glyph, one.layer).cloned() else { continue };
        let Some(mut glyph) = taken.glyphs.get_mut(one.glyph) else { continue };
        let Some(slot) = glyph.layers.iter_mut().find(|l| l.id == one.layer) else { continue };
        if one.takes {
            layer.info.hints.iter_mut().zip(&slot.info.hints).for_each(|(hint, by)| hint.say(by.clone()));
        }
        *slot = layer;
    }
}

/// The document with the picked items taken from the file.
fn merge(cur: &Font, disk: &Font, diff: &Diff, picks: &Picks) -> Font {
    let mut next = cur.clone();
    // Glyph name → its replacement (`None`: removed).
    let mut replace: HashMap<&str, Option<Arc<Glyph>>> = HashMap::new();
    let mut added: HashSet<&str> = HashSet::new();
    for g in &diff.glyphs {
        let Some(pick) = picks.glyphs.get(&g.name) else { continue };
        let (mine, theirs) = (cur.glyphs.get(&g.name), disk.glyphs.get(&g.name));
        match (g.change, mine, theirs) {
            (Change::Removed, _, _) => {
                replace.insert(g.name.as_str(), None);
            }
            (Change::Added, _, _) => {
                added.insert(g.name.as_str());
            }
            (Change::Changed, Some(mine), Some(theirs)) => {
                replace.insert(g.name.as_str(), Some(Arc::new(merge_glyph(mine, theirs, pick.attributes, &pick.layers))));
            }
            _ => {}
        }
    }
    let mut order: Vec<Arc<Glyph>> = Vec::with_capacity(cur.glyphs.len() + added.len());
    for g in cur.glyphs.as_arcs() {
        match replace.get(g.name.as_str()) {
            None => order.push(g.clone()),
            Some(Some(new)) => order.push(new.clone()),
            Some(None) => {}
        }
    }
    if !added.is_empty() {
        // Each added glyph goes after the glyph that precedes it in the file, among those the
        // document keeps, or first.
        let present: HashSet<&str> = order.iter().map(|g| g.name.as_str()).collect();
        let mut after: HashMap<Option<&str>, Vec<Arc<Glyph>>> = HashMap::new();
        let mut anchor: Option<&str> = None;
        for d in disk.glyphs.iter() {
            if present.contains(d.name.as_str()) {
                anchor = Some(d.name.as_str());
            } else if added.contains(d.name.as_str()) {
                after.entry(anchor).or_default().push(d.clone());
            }
        }
        let mut merged = after.remove(&None).unwrap_or_default();
        merged.reserve(order.len());
        for g in &order {
            merged.push(g.clone());
            if let Some(list) = after.remove(&Some(g.name.as_str())) {
                merged.extend(list);
            }
        }
        order = merged;
    }
    next.glyphs = GlyphTable::from_glyphs(order);
    for part in PARTS {
        if picks.parts.contains(part) {
            take_part(&mut next, disk, part);
        }
    }
    let gone: Vec<AxisId> = cur.axes.iter().map(|axis| axis.id).filter(|id| next.axes.place(*id).is_none()).collect();
    gone.into_iter().for_each(|axis| next.forget_axis(axis));
    // After the parts, which bring the file's sequences and bitmaps.
    let gone: HashSet<&str> = replace.iter().filter(|(name, new)| new.is_none() && next.glyph(name).is_none()).map(|(name, _)| *name).collect();
    next.forget_glyphs(|name| gone.contains(name));
    next
}

/// The document's glyph with the file's attributes (when `attributes`) and the file's version of
/// each layer in `layers`.
fn merge_glyph(mine: &Glyph, theirs: &Glyph, attributes: bool, layers: &BTreeSet<String>) -> Glyph {
    let mut g = if attributes {
        let mut g = theirs.clone();
        g.layers = mine.layers.clone();
        g
    } else {
        mine.clone()
    };
    for id in layers {
        let incoming = theirs.layers.iter().find(|l| &l.id == id);
        match (incoming, g.layers.iter().position(|l| &l.id == id)) {
            (Some(t), Some(i)) => {
                if let Some(slot) = g.layers.get_mut(i) {
                    *slot = t.clone();
                }
            }
            (Some(t), None) => {
                // After the last layer that precedes it in the file and that the glyph has.
                let at = theirs
                    .layers
                    .iter()
                    .take_while(|l| &l.id != id)
                    .filter_map(|l| g.layers.iter().position(|x| x.id == l.id))
                    .max()
                    .map_or(0, |p| p + 1);
                g.layers.insert(at.min(g.layers.len()), t.clone());
            }
            (None, Some(i)) => {
                g.layers.remove(i);
            }
            (None, None) => {}
        }
    }
    if attributes {
        g.layers.sort_by_key(|l| theirs.layers.iter().position(|t| t.id == l.id).unwrap_or(usize::MAX));
    }
    g
}

/// Puts `next` in place of document `i`'s font as one undo step, with the checks
/// [`Session::edit`] makes (locked glyphs, the model's checks). The glyphs keep the file's
/// last-change stamps: nothing here was edited in this app. `source` is the file with what `next` has from it.
fn replace_font(s: &mut Session, i: usize, label: &str, mut next: Font, source: &Source<'_>) -> Result<()> {
    let mut upkeep = glyphcraft_hinting::Upkeep::default();
    let (id, before, revision) = {
        let doc = s.docs_mut().get_mut(i).ok_or(EngineError::NoDocument)?;
        // Letters can come without the other parts of the file, and the other parts without the letters.
        let pages: Vec<_> = source.file.scans.iter().chain(doc.font.scans.iter()).cloned().collect();
        next.take_scans(&pages);
        next.settle_scans(&doc.font).map_err(EngineError::Interaction)?;
        if next.same_as(&doc.font) {
            return Ok(());
        }
        let mut done = glyphcraft_hinting::Renumbered::default();
        super::shared::settle_taken(&doc.font, &mut next, source, &[], &mut done, &mut upkeep);
        // What differed in its numbers alone is the same now.
        if next.same_as(&doc.font) {
            return Ok(());
        }
        doc.ids.number(&mut next, &doc.font, &[]);
        crate::follow_nodes(&doc.font, &mut next, &done, true, &mut upkeep);
        if let Some(name) = locks::broken(&next, &doc.font, &[], Lock::Stays) {
            return Err(EngineError::Locked(name));
        }
        next.check_changed(&doc.font)?;
        let (before, revision) = (std::mem::replace(&mut doc.font, Arc::new(next)), doc.revision);
        doc.bump_revision();
        doc.note_unnoted_change();
        // The file does not say what another program renamed: such a glyph counts as removed.
        crate::text_session::follow_glyphs(doc, &before, &[]);
        (doc.id, before, revision)
    };
    s.upkeep.extend(upkeep);
    match &mut s.batch {
        Some(batch) => {
            batch.changed(id, before, revision, &[]);
            batch.before.iter_mut().filter(|b| b.doc == id).for_each(|b| b.one_edit = false);
        }
        None => {
            let budget = s.undo_budget();
            let dropped = s.docs_mut().get_mut(i).and_then(|doc| crate::push_undo(doc, label.into(), before, revision, Arc::default(), budget));
            if let Some(dropped) = dropped {
                s.note_dropped(dropped);
            }
        }
    }
    Ok(())
}

/// The glyph's stored form (the native file's text) in the document and in the file, as a line
/// difference of at most [`MAX_TEXT_LINES`] lines, and whether lines past that were left out.
fn glyph_text(p: &Params, cur: &Font, disk: &Font, name: &str) -> Result<(Vec<(char, String)>, bool)> {
    let text = |f: &Font| -> Result<String> {
        match f.as_file().glyphs.get(name) {
            Some(g) => serde_json::to_string_pretty(&**g).map_err(|e| EngineError::Internal(e.to_string())),
            None => Ok(String::new()),
        }
    };
    if cur.glyphs.get(name).is_none() && disk.glyphs.get(name).is_none() {
        return Err(p.bad(format!("neither the document nor the file has a glyph `{name}`")));
    }
    let (old, new) = (text(cur)?, text(disk)?);
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let lines = line_diff(&old, &new);
    let cut = lines.len() > MAX_TEXT_LINES;
    Ok((lines.into_iter().take(MAX_TEXT_LINES).map(|(op, l)| (op, l.to_string())).collect(), cut))
}

/// `old` turned into `new`, line by line: `' '` kept, `'-'` removed, `'+'` added. The common
/// start and end are matched first; the rest by longest common subsequence when both sides have at
/// most [`MAX_DIFF_LINES`] lines, else listed whole as removed, then added.
fn line_diff<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(char, &'a str)> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (o, n) = (old.get(start..).unwrap_or_default(), new.get(start..).unwrap_or_default());
    let end = o.iter().rev().zip(n.iter().rev()).take_while(|(a, b)| a == b).count();
    let (o_mid, n_mid) = (o.get(..o.len().saturating_sub(end)).unwrap_or_default(), n.get(..n.len().saturating_sub(end)).unwrap_or_default());
    let mut out: Vec<(char, &str)> = old.iter().take(start).map(|l| (' ', *l)).collect();
    if o_mid.len() <= MAX_DIFF_LINES && n_mid.len() <= MAX_DIFF_LINES {
        // lcs[i * w + j]: the longest common subsequence of o_mid[i..] and n_mid[j..].
        let w = n_mid.len() + 1;
        let mut lcs = vec![0u16; (o_mid.len() + 1) * w];
        let at = |lcs: &[u16], i: usize, j: usize| lcs.get(i * w + j).copied().unwrap_or(0);
        for i in (0..o_mid.len()).rev() {
            for j in (0..n_mid.len()).rev() {
                let v =
                    if o_mid.get(i) == n_mid.get(j) { at(&lcs, i + 1, j + 1).saturating_add(1) } else { at(&lcs, i + 1, j).max(at(&lcs, i, j + 1)) };
                if let Some(slot) = lcs.get_mut(i * w + j) {
                    *slot = v;
                }
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < o_mid.len() || j < n_mid.len() {
            match (o_mid.get(i), n_mid.get(j)) {
                (Some(a), Some(b)) if a == b => {
                    out.push((' ', *a));
                    i += 1;
                    j += 1;
                }
                (Some(a), Some(_)) if at(&lcs, i + 1, j) >= at(&lcs, i, j + 1) => {
                    out.push(('-', *a));
                    i += 1;
                }
                (_, Some(b)) => {
                    out.push(('+', *b));
                    j += 1;
                }
                (Some(a), None) => {
                    out.push(('-', *a));
                    i += 1;
                }
                (None, None) => break,
            }
        }
    } else {
        out.extend(o_mid.iter().map(|l| ('-', *l)));
        out.extend(n_mid.iter().map(|l| ('+', *l)));
    }
    out.extend(o.iter().skip(o.len().saturating_sub(end)).map(|l| (' ', *l)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_engine::Session;

    #[test]
    fn the_line_difference_marks_removed_and_added_lines() {
        let old = ["a", "b", "c", "d"];
        let new = ["a", "x", "c", "d", "e"];
        let ops: String = line_diff(&old, &new).iter().map(|(op, l)| format!("{op}{l}")).collect::<Vec<_>>().join(",");
        assert_eq!(ops, " a,-b,+x, c, d,+e");
    }

    /// A glyph whose text difference passes the line limit is listed cut, and says so.
    #[test]
    fn a_long_glyph_text_difference_is_marked_cut() {
        use glyphcraft_model::{Node, NodeKind, Path, Shape};
        let cur = Session::with_document().font().unwrap().clone();
        let mut disk = cur.clone();
        {
            let mut g = disk.glyph_mut("A").unwrap();
            let nodes = (0..MAX_TEXT_LINES).map(|i| Node::new(i as f64, 0.0, NodeKind::Line)).collect();
            g.layers.first_mut().unwrap().shapes.push(Shape::Path(Path::new(false, nodes)));
        }
        let v = json!({});
        let p = Params::new("file.reviewExternalChanges", &v).unwrap();
        let (lines, cut) = glyph_text(&p, &cur, &disk, "A").unwrap();
        assert!(cut);
        assert_eq!(lines.len(), MAX_TEXT_LINES);
        let (_, cut) = glyph_text(&p, &cur, &cur, "A").unwrap();
        assert!(!cut);
    }
}
