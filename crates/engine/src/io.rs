//! Documents on disk: recognising a source, reading it, writing it back. A file or folder held by
//! [`glyphcraft_format::output`] is read from and written to memory instead; in the browser the
//! session holds `/`, so every absolute path is in that memory store (`files.put`, `files.get`).
//!
//! A source is recognised by its content, never by its file name: a folder with `metainfo.plist`
//! is a UFO and one with `fontinfo.plist` a `.glyphspackage`, a file that starts with an sfnt,
//! collection, WOFF or WOFF2 signature is a compiled font, a JSON file whose `format` is
//! `glyphcraft` is a native file, XML whose root is `<designspace>` a designspace (opened with the
//! UFOs it names, relative to its folder), a ZIP archive a UFOZ, a bitmap font file (BDF, PCF,
//! Windows FNT or FON, TeX PK or GF, a Mac bitmap font, or a `.pcf.gz` or `.bdf.gz`) a
//! bitmap-only font (module `bitmap_font`), and other text that starts with `{` is a `.glyphs`
//! file. Every read is bounded ([`MAX_PACKAGE_FILES`],
//! [`glyphcraft_format::MAX_BYTES`] in all) and follows no symlinked folders, so a hostile folder
//! can neither exhaust memory nor loop.

use glyphcraft_io_ufo::ufo::FilesFrom;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use glyphcraft_color::AssetStore;
use glyphcraft_geom::parallel::{Failure, map};
use glyphcraft_model::fc_keys::CONTOUR_NAME;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Family, FileStore, Font, Shape, SourceFormat};
use serde_json::{Value, json};

use crate::cmd::file_io::resolved;
use crate::cmd::stroke::{CAP_AXIS_KEY, MASK_MODE_KEY};
use crate::{EngineError, Result};

mod bitmap_font;
pub(crate) mod new_ufos;
pub(crate) mod ufo_strikes;
pub use bitmap_font::UNITS_PER_EM as BITMAP_FONT_UNITS_PER_EM;

/// Most files read from one package.
pub const MAX_PACKAGE_FILES: usize = 200_000;

/// The formats a document can be saved in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveFormat {
    Native,
    Glyphs,
    GlyphsPackage,
    Ufo,
    /// A UFO in a ZIP archive, under one folder named after the file.
    Ufoz,
    Designspace,
}

impl SaveFormat {
    pub fn name(self) -> &'static str {
        match self {
            SaveFormat::Native => "glyphcraft",
            SaveFormat::Glyphs => "glyphs",
            SaveFormat::GlyphsPackage => "glyphspackage",
            SaveFormat::Ufo => "ufo",
            SaveFormat::Ufoz => "ufoz",
            SaveFormat::Designspace => "designspace",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "glyphcraft" => Some(SaveFormat::Native),
            "glyphs" => Some(SaveFormat::Glyphs),
            "glyphspackage" => Some(SaveFormat::GlyphsPackage),
            "ufo" => Some(SaveFormat::Ufo),
            "ufoz" => Some(SaveFormat::Ufoz),
            "designspace" => Some(SaveFormat::Designspace),
            _ => None,
        }
    }

    /// The format a path's extension names, in any case: a name typed as `Font.UFO` is a UFO.
    pub fn of_path(path: &Path) -> Option<Self> {
        Self::parse(&path.extension()?.to_str()?.to_ascii_lowercase())
    }

    /// The format a document read from `source` is saved in by default.
    pub fn of_source(source: SourceFormat) -> Option<Self> {
        match source {
            SourceFormat::Native => Some(SaveFormat::Native),
            SourceFormat::Glyphs => Some(SaveFormat::Glyphs),
            SourceFormat::GlyphsPackage => Some(SaveFormat::GlyphsPackage),
            SourceFormat::Ufo => Some(SaveFormat::Ufo),
            SourceFormat::Designspace => Some(SaveFormat::Designspace),
            SourceFormat::Ufoz => Some(SaveFormat::Ufoz),
            SourceFormat::Binary => None,
        }
    }

    /// The formats a person chooses from in Save As, `first` before the others: a save panel starts with the first type and
    /// gives the file its ending.
    pub fn offered(first: SaveFormat) -> Vec<SaveFormat> {
        let all = [SaveFormat::Native, SaveFormat::Glyphs, SaveFormat::GlyphsPackage, SaveFormat::Ufo, SaveFormat::Ufoz, SaveFormat::Designspace];
        std::iter::once(first).chain(all.into_iter().filter(|format| *format != first)).collect()
    }

    /// What Save As calls the format.
    pub fn label(self) -> &'static str {
        match self {
            SaveFormat::Native => "GlyphCraft",
            SaveFormat::Glyphs => "Glyphs",
            SaveFormat::GlyphsPackage => "Glyphs Package",
            SaveFormat::Ufo => "UFO",
            SaveFormat::Ufoz => "UFO, Zipped",
            SaveFormat::Designspace => "Designspace with UFOs",
        }
    }

    /// Refuses a font this format cannot hold whatever one leaves out: a UFO holds one master.
    pub fn check_font(self, font: &Font) -> Result<()> {
        let masters = font.masters.len();
        if masters < 2 || !matches!(self, SaveFormat::Ufo | SaveFormat::Ufoz) {
            return Ok(());
        }
        Err(EngineError::Io(format!(
            "A UFO holds one master, and this font has {masters}. Save it as a designspace (.designspace), which writes a UFO for each master."
        )))
    }

    /// Whether the format writes UFO files: a UFO folder, a UFOZ, or a designspace's UFOs.
    pub fn is_ufo(self) -> bool {
        matches!(self, SaveFormat::Ufo | SaveFormat::Ufoz | SaveFormat::Designspace)
    }

    /// The model's source format for a document saved in this format.
    pub fn source(self) -> SourceFormat {
        match self {
            SaveFormat::Native => SourceFormat::Native,
            SaveFormat::Glyphs => SourceFormat::Glyphs,
            SaveFormat::GlyphsPackage => SourceFormat::GlyphsPackage,
            SaveFormat::Ufo => SourceFormat::Ufo,
            SaveFormat::Ufoz => SourceFormat::Ufoz,
            SaveFormat::Designspace => SourceFormat::Designspace,
        }
    }

    /// The format families whose kept data this format writes back.
    fn families(self) -> &'static [Family] {
        match self {
            SaveFormat::Native => &[Family::Native],
            SaveFormat::Glyphs | SaveFormat::GlyphsPackage => &[Family::Glyphs],
            SaveFormat::Ufo | SaveFormat::Ufoz => &[Family::Ufo],
            SaveFormat::Designspace => &[Family::Ufo, Family::Designspace],
        }
    }
}

/// What a file or folder looked like when it was read or written, to notice that something else
/// changed it since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    files: usize,
    bytes: u64,
    modified: Option<SystemTime>,
}

fn io_err(what: &str, path: &Path, e: std::io::Error) -> EngineError {
    EngineError::Io(format!("cannot {what} {}: {e}", path.display()))
}

/// [`io_err`] for a file being read.
fn read_err(what: &str, path: &Path, e: std::io::Error) -> EngineError {
    io_err(what, path, e).reading()
}

impl Stamp {
    fn add(&mut self, other: Stamp) {
        self.files += other.files;
        self.bytes += other.bytes;
        self.modified = self.modified.max(other.modified);
    }

    /// Whether the two differ only in a date, by at most `slack`: a save here whose date the drive wrote down
    /// afterwards, or rounds.
    pub(crate) fn same_but_date(&self, other: &Stamp, slack: std::time::Duration) -> bool {
        let near = match (self.modified, other.modified) {
            (Some(a), Some(b)) => a.duration_since(b).or_else(|_| b.duration_since(a)).is_ok_and(|apart| apart <= slack),
            (a, b) => a == b,
        };
        near && self.files == other.files && self.bytes == other.bytes
    }

    /// Whether something in it was written after everything in `other`.
    pub(crate) fn newer_than(&self, other: &Stamp) -> bool {
        self.modified > other.modified
    }
}

/// The stamp of a document's files: the file or folder at `path`, of the format `format`, and for
/// a designspace also every UFO of `font`, the font as the files hold it.
pub fn document_stamp(path: &Path, font: &Font, format: SourceFormat) -> Option<Stamp> {
    stamp_with(path, font, format, &[])
}

/// [`document_stamp`], for a designspace also of the UFOs `written` names, which a save here wrote
/// ([`PreparedSave::ufos`]).
pub(crate) fn stamp_with(path: &Path, font: &Font, format: SourceFormat, written: &[String]) -> Option<Stamp> {
    stamp_files(&stamped_files(path, font, format, written))
}

/// The stamp of the font or source at `path` as it is now, for one that is read only afterwards: for a designspace also
/// of the UFOs it names.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn stamp_unread(path: &Path) -> Option<Stamp> {
    /// How far into a file without the extension of a designspace its root element is looked for.
    const HEAD: u64 = 64 << 10;
    let mut s = stamp(path)?;
    let mut head = Vec::new();
    let read = crate::file_access::unguarded(|| std::fs::File::open(path)).and_then(|f| f.take(HEAD).read_to_end(&mut head));
    let named = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("designspace"));
    if read.is_ok() && (named || is_designspace(String::from_utf8_lossy(&head).trim_start_matches('\u{feff}'))) {
        named_ufos(path).iter().filter_map(|ufo| stamp(ufo)).for_each(|ufo| s.add(ufo));
    }
    Some(s)
}

/// What the font or source at `path` looks like now, for one kept after it is read: taken before the read, it differs
/// from a later one once the files changed. `None` when there is nothing there, and on the web, which reads no files.
pub fn source_stamp(path: &Path) -> Option<Stamp> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        stamp_unread(path)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = path;
        None
    }
}

/// The files and folders [`stamp_with`] looks at: the document's own file first.
pub(crate) fn stamped_files(path: &Path, font: &Font, format: SourceFormat, written: &[String]) -> Vec<PathBuf> {
    let ufos = if format == SourceFormat::Designspace { designspace_ufos(path, font, written) } else { Vec::new() };
    std::iter::once(path.to_path_buf()).chain(ufos).collect()
}

/// The stamp of `files` together; `None` when the first is not there. The others may be missing.
fn stamp_files(files: &[PathBuf]) -> Option<Stamp> {
    let (first, others) = files.split_first()?;
    let mut s = stamp(first)?;
    for other in others.iter().filter_map(|file| stamp(file)) {
        s.add(other);
    }
    Some(s)
}

/// [`stamp_files`] that fails on whatever it cannot look at, where that one goes on without it: a folder that is gone,
/// or a network drive that fails halfway, says nothing about a change.
pub(crate) fn stamp_whole(files: &[PathBuf]) -> std::io::Result<Stamp> {
    let (first, others) = files.split_first().ok_or(std::io::ErrorKind::NotFound)?;
    let mut s = walk(first, Err)?;
    for other in others {
        match walk(other, Err) {
            Ok(found) => s.add(found),
            // One that is not there is not in the stamp of the files as read either.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !other.exists() => {}
            Err(e) => return Err(e),
        }
    }
    Ok(s)
}

/// The UFO folders of the designspace at `path` that holds `font`, and those `written` names, each
/// once. A font saved as a designspace from another format states no file names: they are the ones
/// the save gave. Of masters that share a UFO and came to differ, only `written` has the names of
/// their own.
fn designspace_ufos(path: &Path, font: &Font, written: &[String]) -> Vec<PathBuf> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let names: BTreeSet<String> = glyphcraft_io_ufo::designspace::master_files(font).into_iter().chain(written.iter().cloned()).collect();
    names.iter().map(|name| dir.join(name)).collect()
}

/// The stamp of a file, or of every file in a folder; `None` when there is nothing there.
pub fn stamp(path: &Path) -> Option<Stamp> {
    walk(path, |_| Ok(())).ok()
}

/// The stamp of a file, or of every file in a folder. `unreadable` decides about a file in it that cannot be looked at:
/// whether to go on without it.
fn walk(path: &Path, unreadable: fn(std::io::Error) -> std::io::Result<()>) -> std::io::Result<Stamp> {
    let meta = std::fs::metadata(path)?;
    if meta.is_file() {
        return Ok(Stamp { files: 1, bytes: meta.len(), modified: meta.modified().ok() });
    }
    let mut s = Stamp { files: 0, bytes: 0, modified: None };
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let (path, m) = match entry.and_then(|entry| Ok((entry.path(), std::fs::symlink_metadata(entry.path())?))) {
                Ok(found) => found,
                Err(e) => {
                    unreadable(e)?;
                    continue;
                }
            };
            if m.is_dir() {
                stack.push(path);
            } else if m.is_file() {
                s.files += 1;
                s.bytes += m.len();
                s.modified = s.modified.max(m.modified().ok());
            }
            if s.files > MAX_PACKAGE_FILES {
                return Ok(s);
            }
        }
    }
    Ok(s)
}

/// A regular file's bytes, at most [`glyphcraft_format::MAX_BYTES`].
pub fn read_file(path: &Path) -> Result<Vec<u8>> {
    if let Some(bytes) = glyphcraft_format::output::held(path) {
        return Ok(bytes);
    }
    let meta = std::fs::metadata(path).map_err(|e| read_err("open", path, e))?;
    if !meta.is_file() {
        return Err(EngineError::Input(format!("cannot open {}: it is not a regular file", path.display())));
    }
    let limit = glyphcraft_format::MAX_BYTES as u64;
    let mut bytes = Vec::new();
    // At most one byte past the limit, whatever the file's size claims to be.
    crate::file_access::open(path)
        .map_err(|e| read_err("open", path, e))?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| read_err("read", path, e))?;
    if bytes.len() as u64 > limit {
        return Err(glyphcraft_format::FormatError::TooLarge(bytes.len()).into());
    }
    Ok(bytes)
}

/// Whether `path` is a regular file, on disk or in the memory store.
pub(crate) fn is_file(path: &Path) -> bool {
    glyphcraft_format::output::held_file(path) || path.is_file()
}

/// Whether `path` is a folder, on disk or in the memory store.
pub(crate) fn is_folder(path: &Path) -> bool {
    glyphcraft_format::output::held_dir(path) || path.is_dir()
}

/// Every regular file in a folder, by path relative to it with `/`. Symlinks are not followed. A
/// folder in the memory store is read from there.
pub fn read_folder(root: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    if glyphcraft_format::output::held_dir(root) {
        let files = glyphcraft_format::output::held_under(root);
        if files.len() > MAX_PACKAGE_FILES {
            return Err(EngineError::Input(format!("{} holds more than {MAX_PACKAGE_FILES} files", root.display())));
        }
        let total = files.values().map(Vec::len).fold(0usize, usize::saturating_add);
        if total > glyphcraft_format::MAX_BYTES {
            return Err(glyphcraft_format::FormatError::TooLarge(total).into());
        }
        return Ok(files);
    }
    // Listed first, then read on several threads.
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    let mut listed = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in crate::file_access::read_dir(&dir).map_err(|e| read_err("read the folder", &dir, e))? {
            let entry = entry.map_err(|e| read_err("read the folder", &dir, e))?;
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).map_err(|e| read_err("read", &path, e))?;
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            if found.len() >= MAX_PACKAGE_FILES {
                return Err(EngineError::Input(format!("{} holds more than {MAX_PACKAGE_FILES} files", root.display())));
            }
            listed = listed.saturating_add(meta.len());
            if listed > glyphcraft_format::MAX_BYTES as u64 {
                return Err(glyphcraft_format::FormatError::TooLarge(usize::try_from(listed).unwrap_or(usize::MAX)).into());
            }
            let rel = path.strip_prefix(root).map_err(|e| EngineError::Internal(e.to_string()))?;
            let rel = rel.to_str().ok_or_else(|| EngineError::Input(format!("{}: a file name is not UTF-8", path.display())))?.replace('\\', "/");
            found.push((rel, path));
        }
    }
    // The files may have grown since they were listed.
    let total = AtomicUsize::new(0);
    // Whom the work is for holds for one thread: the readers take it along.
    let scope = crate::file_access::scope();
    let read = map(
        &found,
        || (),
        |(), _, (_, path)| {
            let bytes = scope.run(|| read_file(path))?;
            let total = total.fetch_add(bytes.len(), Ordering::Relaxed).saturating_add(bytes.len());
            if total > glyphcraft_format::MAX_BYTES { Err(glyphcraft_format::FormatError::TooLarge(total).into()) } else { Ok(bytes) }
        },
    );
    let read = read.map_err(|failure| match failure {
        Failure::Failed(e) => e,
        Failure::Cancelled => EngineError::Io(format!("reading {} was stopped", root.display())),
        Failure::Panicked { message, .. } => EngineError::Internal(message),
    })?;
    Ok(found.into_iter().map(|(rel, _)| rel).zip(read).collect())
}

/// The folder the feature code of the source at `path` reads its `include` files from, as the
/// reference compilers resolve them: the folder that holds the UFO (for a designspace, its first
/// UFO), else the folder the source file is in. `None` when that cannot be told.
pub fn feature_dir(path: &Path) -> Option<std::path::PathBuf> {
    if is_file(&path.join("metainfo.plist")) {
        return path.parent().map(Path::to_path_buf);
    }
    let is_designspace = path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("designspace"));
    if is_designspace {
        let bytes = read_file(path).ok()?;
        let text = std::str::from_utf8(&bytes).ok()?;
        let first = glyphcraft_io_ufo::designspace::ufo_paths(text).ok()?.into_iter().next()?;
        return path.parent()?.join(first).parent().map(Path::to_path_buf);
    }
    path.parent().map(Path::to_path_buf)
}

/// Reads the source at `path`, recognising its format by content, with what reading it left out
/// or read in a plainer form. `face` chooses a member of a font collection.
pub fn open(path: &Path, face: Option<u32>) -> Result<(Font, Vec<String>)> {
    open_source(path, face, &mut false)
}

/// [`open`] for a command that writes the source back: the font and the format of its file, which is
/// native for every native file, also one that holds a font first read from a compiled one.
pub(crate) fn open_with_format(path: &Path, face: Option<u32>) -> Result<(Font, SourceFormat)> {
    let mut native = false;
    let (font, _) = open_source(path, face, &mut native)?;
    let format = if native { SourceFormat::Native } else { font.source.format };
    Ok((font, format))
}

/// The format of the file a font was read from: the native one when `native` (a native file can
/// hold a font read from another format or a compiled one), else the font's own source format.
/// Refuses a file whose extension names another format than its content.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn file_format_of(path: &Path, font: &Font, native: bool) -> Result<SourceFormat> {
    let format = if native { SourceFormat::Native } else { font.source.format };
    if let (Some(named), Some(read)) = (SaveFormat::of_path(path), SaveFormat::of_source(format))
        && named != read
    {
        return Err(EngineError::Input(format!("{} is named as a {} file but holds {}", path.display(), named.name(), read.name())));
    }
    Ok(format)
}

/// [`open`], which sets `native` when the file is a native one, whatever its name and whatever
/// format its font was first read from ([`Font::source`]).
pub(crate) fn open_source(path: &Path, face: Option<u32>, native: &mut bool) -> Result<(Font, Vec<String>)> {
    open_source_reporting(path, face, native, &mut None, None)
}

/// [`open_source`], which also sets `metrics_from` to the name of the AFM or PFM file beside a
/// Type 1 font whose kerning was read into it.
pub(crate) fn open_source_reporting(
    path: &Path,
    face: Option<u32>,
    native: &mut bool,
    metrics_from: &mut Option<String>,
    newer: Option<&mut Option<u32>>,
) -> Result<(Font, Vec<String>)> {
    // Whatever stops a source from being read is an input error, whichever reader says it.
    read_source(path, face, native, metrics_from, newer).map_err(EngineError::reading)
}

fn read_source(
    path: &Path,
    face: Option<u32>,
    native: &mut bool,
    metrics_from: &mut Option<String>,
    mut newer: Option<&mut Option<u32>>,
) -> Result<(Font, Vec<String>)> {
    let held = glyphcraft_format::output::held(path).is_some();
    let held_folder = !held && glyphcraft_format::output::held_dir(path);
    if held_folder || (!held && std::fs::metadata(path).map_err(|e| read_err("open", path, e))?.is_dir()) {
        if is_file(&path.join("metainfo.plist")) {
            return ufo_font(&read_folder(path)?);
        }
        if is_file(&path.join("fontinfo.plist")) {
            let files = read_folder(path)?;
            return Ok(glyphcraft_io_glyphs::read_package_reporting(&files)?);
        }
        if is_file(&path.join("font.props")) {
            let files = read_folder(path)?;
            return sfd_source(path, glyphcraft_io_sfd::read_sfdir(&files));
        }
        return Err(EngineError::Io(format!("{} is a folder but not a font source", path.display())));
    }
    let bytes = read_file(path)?;
    if glyphcraft_io_ufo::zip::is_zip(&bytes) {
        return ufoz_font(&bytes);
    }
    if bitmap_font::is_gzipped_bitmap_font(path, &bytes) {
        return bitmap_font::open(path, &bytes);
    }
    if glyphcraft_format::is_compressed(&bytes) {
        *native = true;
        return open_native(&bytes, newer.take());
    }
    if let Some(kind) = glyphcraft_decompile::sniff(&bytes) {
        // A WOFF or WOFF2 is unwrapped once, for the decompiler and for the stored tables. One
        // that cannot be unwrapped goes to the decompiler as it is, which says why.
        let web = match glyphcraft_container::sniff(&bytes) {
            Some(glyphcraft_container::Kind::Woff) => glyphcraft_container::woff::decode(&bytes).ok(),
            Some(glyphcraft_container::Kind::Woff2) => glyphcraft_container::woff2::decode(&bytes).ok(),
            _ => None,
        };
        let sfnt = match &web {
            Some(web) => Some(std::borrow::Cow::Borrowed(web.sfnt.as_slice())),
            None => glyphcraft_decompile::to_sfnt(&bytes).ok(),
        };
        let mut d = glyphcraft_decompile::decompile(sfnt.as_deref().unwrap_or(&bytes), face)?;
        turn_truetype_contours(&mut d.font);
        if let Some(sfnt) = &sfnt {
            keep_stored_tables(&mut d.font, sfnt, face);
        }
        if let Some(web) = &web {
            let limit = glyphcraft_container::MAX_METADATA;
            glyphcraft_compile::woff_metadata::keep(&mut d.font, web.metadata.as_deref(), web.private.as_deref(), limit, &mut d.warnings);
        }
        // A Type 1 font carries no kerning of its own: the AFM or PFM beside it does.
        if kind == "Type 1" {
            *metrics_from = crate::cmd::metrics_files::import_beside(path, &mut d.font, &mut d.warnings);
        }
        return Ok((d.font, d.warnings));
    }
    if bitmap_font::is_bitmap_font(&bytes) {
        return bitmap_font::open(path, &bytes);
    }
    if glyphcraft_io_sfd::is_sfd(&bytes) {
        return sfd_source(path, glyphcraft_io_sfd::read_sfd(&bytes));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| EngineError::Io(format!("{} is not a font source: it is not UTF-8 text", path.display())))?;
    let body = text.trim_start_matches('\u{feff}').trim_start();
    if body.starts_with('<') {
        if glyphcraft_io_svg::svg_font::is_svg_font(body) {
            let svg = glyphcraft_io_svg::svg_font::read_svg_font(&bytes)
                .map_err(|e| EngineError::Io(format!("cannot read the SVG font {}: {e}", path.display())))?;
            return Ok((svg.font, svg.warnings));
        }
        if !is_designspace(body) {
            return Err(EngineError::Io(format!("{} is XML but neither a designspace nor an SVG font", path.display())));
        }
        return open_designspace(path, text);
    }
    if !body.starts_with('{') {
        return Err(EngineError::Io(format!("{} is not a font source this build can read", path.display())));
    }
    if is_native(body) {
        *native = true;
        return open_native(&bytes, newer.take());
    }
    Ok(glyphcraft_io_glyphs::read_reporting(text)?)
}

/// The font of a UFO's files, with the reading's warnings.
fn ufo_font(files: &UfoFiles) -> Result<(Font, Vec<String>)> {
    let (mut font, mut warnings) = glyphcraft_io_ufo::ufo::read_reporting(files)?;
    ufo_strikes::take(&mut font, &mut warnings);
    Ok((font, warnings))
}

/// The font of a UFOZ's bytes, with the reading's warnings.
fn ufoz_font(bytes: &[u8]) -> Result<(Font, Vec<String>)> {
    let (mut font, warnings) = ufo_font(&glyphcraft_io_ufo::zip::read_ufoz(bytes)?)?;
    font.source.format = SourceFormat::Ufoz;
    Ok((font, warnings))
}

/// The font of a designspace document and its UFOs' files, by the UFO's path as the document spells it, with the
/// reading's warnings.
fn designspace_font(text: &str, ufos: &BTreeMap<String, UfoFiles>) -> Result<(Font, Vec<String>)> {
    let (mut font, mut warnings) = glyphcraft_io_ufo::designspace::read_reporting(text, ufos)?;
    ufo_strikes::take(&mut font, &mut warnings);
    Ok((font, warnings))
}

/// Turns the contours of a decompiled font with TrueType outlines into the direction every source
/// draws them in, outer ones counter-clockwise; a TrueType export turns them back. Other fonts
/// stay as they are. Called again, it gives back the order the compiled font has its points in.
pub(crate) fn turn_truetype_contours(font: &mut Font) {
    if !font.source.truetype_outlines {
        return;
    }
    for i in 0..font.glyphs.len() {
        if let Some(mut glyph) = font.glyphs.get_mut_at(i) {
            glyph.layers.iter_mut().for_each(glyphcraft_hinting::imported::turn_layer);
        }
    }
}

/// A native file. With `newer`, one of a newer format version is read as far as this build
/// understands it and `newer` gets that version; without, it is refused.
fn open_native(bytes: &[u8], newer: Option<&mut Option<u32>>) -> Result<(Font, Vec<String>)> {
    let Some(newer) = newer else { return Ok(glyphcraft_format::load_reporting(bytes)?) };
    let (font, mut warnings, version) = glyphcraft_format::load_any_version(bytes)?;
    if let Some(version) = version {
        warnings.insert(0, format!("{}; it is view-only: Save As writes another file", newer_than_this(version)));
    }
    *newer = version;
    Ok((font, warnings))
}

/// What a newer native file is told as, naming both versions.
pub(crate) fn newer_than_this(version: u32) -> String {
    format!("the file was written by a newer GlyphCraft (format version {version}; this build reads up to {})", glyphcraft_format::VERSION)
}

/// Keeps in `font` the tables of the sfnt `sfnt` (a font or a collection) that a compile can copy
/// back (`glyphcraft_compile::extras::STORED_TABLES`, for `font.compile`'s `passThroughTables`),
/// with the glyph order they index: the opened font's, one glyph per glyph id. A file whose
/// table directory cannot be read keeps nothing; the decompiler has read it already.
fn keep_stored_tables(font: &mut Font, sfnt: &[u8], face: Option<u32>) {
    let Ok(file) = skrifa::raw::FileRef::new(sfnt) else { return };
    let face = match file {
        skrifa::raw::FileRef::Font(f) => f,
        skrifa::raw::FileRef::Collection(c) => match face.or((c.len() == 1).then_some(0)).and_then(|i| c.get(i).ok()) {
            Some(f) => f,
            None => return,
        },
    };
    let tables: Vec<_> =
        face.table_directory().table_records().iter().filter_map(|r| face.table_data(r.tag()).map(|d| (r.tag(), d.as_bytes()))).collect();
    let order: Vec<String> = font.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect();
    glyphcraft_compile::extras::store_tables(font, &tables, &order);
}

/// An SFD file or folder as read, with what the reader skipped as warnings. There is no SFD
/// writer, so the document opens view-only as a compiled font does: Save cannot replace the
/// source with another format, and Save As chooses one.
fn sfd_source(path: &Path, read: std::result::Result<glyphcraft_io_sfd::Import, glyphcraft_io_sfd::SfdError>) -> Result<(Font, Vec<String>)> {
    let import = read.map_err(|e| EngineError::Io(format!("cannot read the SFD source {}: {e}", path.display())))?;
    let mut font = import.font;
    font.source.format = SourceFormat::Binary;
    let warnings = import.skipped.iter().map(|s| format!("skipped {} ({}×)", s.what, s.count)).collect();
    Ok((font, warnings))
}

/// Whether XML text has `<designspace` as its root element: the first element after the
/// declaration, comments and document type.
fn is_designspace(body: &str) -> bool {
    let mut rest = body;
    loop {
        rest = rest.trim_start();
        let skip = if rest.starts_with("<?") {
            rest.find("?>").map(|i| i + 2)
        } else if rest.starts_with("<!--") {
            rest.find("-->").map(|i| i + 3)
        } else if rest.starts_with("<!") {
            rest.find('>').map(|i| i + 1)
        } else {
            return rest.strip_prefix("<designspace").is_some_and(|r| r.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/'));
        };
        match skip.and_then(|i| rest.get(i..)) {
            Some(r) => rest = r,
            None => return false,
        }
    }
}

/// A designspace and the UFOs it names, read relative to its folder, within the same bounds as
/// one package, with the reading's warnings. While automation roots are in force, a UFO outside
/// the read root is refused.
fn open_designspace(path: &Path, text: &str) -> Result<(Font, Vec<String>)> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut ufos = BTreeMap::new();
    let mut total = text.len();
    for rel in glyphcraft_io_ufo::designspace::ufo_paths(text)? {
        let ufo_dir = dir.join(&rel);
        crate::file_access::check_read(&ufo_dir).map_err(|e| EngineError::Io(format!("{}: the source `{rel}`: {e}", path.display())))?;
        if !is_file(&ufo_dir.join("metainfo.plist")) {
            return Err(EngineError::Io(format!("{}: the source `{rel}` is not a UFO folder", path.display())));
        }
        let files = read_folder(&ufo_dir)?;
        total += files.values().map(Vec::len).sum::<usize>();
        if total > glyphcraft_format::MAX_BYTES {
            return Err(glyphcraft_format::FormatError::TooLarge(total).into());
        }
        ufos.insert(rel, files);
    }
    designspace_font(text, &ufos)
}

/// Most files [`check_references`] passes to its callback for one source.
pub const MAX_REFERENCES: usize = 1_024;

/// Passes every file that opening the source at `path` reads besides `path` itself to `admit`,
/// each before any of them is read: the UFOs a designspace names, then the files of the font's
/// Import Font and Import Master parameters, and the UFOs of a linked designspace. Stops at the
/// first refusal. A file that does not open as a source refers to nothing. The automation roots
/// ([`crate::file_access`]) call it on every path a command reads.
pub fn check_references(path: &Path, admit: &mut dyn FnMut(&Path) -> std::result::Result<(), String>) -> std::result::Result<(), String> {
    let mut left = MAX_REFERENCES;
    follow_references(path, true, admit, &mut left)
}

fn follow_references(
    path: &Path,
    links: bool,
    admit: &mut dyn FnMut(&Path) -> std::result::Result<(), String>,
    left: &mut usize,
) -> std::result::Result<(), String> {
    let pass = |p: &Path, admit: &mut dyn FnMut(&Path) -> std::result::Result<(), String>, left: &mut usize| {
        *left = left.checked_sub(1).ok_or_else(|| format!("{} refers to more than {MAX_REFERENCES} files", path.display()))?;
        admit(p)
    };
    let Ok(meta) = std::fs::metadata(path) else { return Ok(()) };
    if !meta.is_dir() {
        // A named pipe or a device refers to nothing, and opening one can wait for a writer
        // forever.
        if !meta.is_file() {
            return Ok(());
        }
        // A compiled font refers to nothing; a few bytes tell, where opening it would decompile it.
        let mut head = Vec::new();
        let Ok(file) = crate::file_access::open(path) else { return Ok(()) };
        if file.take(64).read_to_end(&mut head).is_err() || glyphcraft_decompile::sniff(&head).is_some() || is_image(&head) {
            return Ok(());
        }
        let bytes = read_file(path).unwrap_or_default();
        let text = std::str::from_utf8(&bytes).unwrap_or_default();
        let body = text.trim_start_matches('\u{feff}').trim_start();
        if body.starts_with('<') && is_designspace(body) {
            let dir = path.parent().unwrap_or(Path::new("."));
            for rel in glyphcraft_io_ufo::designspace::ufo_paths(text).unwrap_or_default() {
                pass(&dir.join(rel), &mut *admit, left)?;
            }
        }
    }
    if !links {
        return Ok(());
    }
    let Ok((font, _)) = open(path, None) else { return Ok(()) };
    for linked in crate::linked::linked_paths(&font, Some(path)) {
        pass(&linked, &mut *admit, left)?;
        // A linked file's own links are not followed (`linked`), but a linked designspace reads
        // its UFOs.
        follow_references(&linked, false, &mut *admit, left)?;
    }
    Ok(())
}

/// Whether `head`, a file's first bytes, starts like a bitmap or PDF file, which refers to no
/// other file.
fn is_image(head: &[u8]) -> bool {
    const MAGIC: [&[u8]; 8] = [b"\x89PNG\r\n\x1a\n", b"\xFF\xD8\xFF", b"II*\0", b"MM\0*", b"%PDF-", b"8BPS", b"GIF87a", b"GIF89a"];
    MAGIC.iter().any(|m| head.starts_with(m))
}

/// Whether text that starts with `{` is a native file: JSON whose first key is a quoted string
/// followed by `:` and which names the `glyphcraft` format near the start.
fn is_native(body: &str) -> bool {
    let after = body.trim_start_matches('{').trim_start();
    let json_key = after.starts_with('"')
        && after.split_once('"').and_then(|(_, rest)| rest.split_once('"')).is_some_and(|(_, rest)| rest.trim_start().starts_with(':'));
    json_key && body.get(..body.len().min(4096)).unwrap_or(body).contains("\"glyphcraft\"")
}

/// Most glyphs one entry of a loss report names.
pub const MAX_LOSS_GLYPHS: usize = 256;

/// One kind of loss while it is counted: how many, and the glyphs they are in.
#[derive(Default)]
pub(crate) struct Lost {
    entries: usize,
    /// At most [`MAX_LOSS_GLYPHS`] of them.
    glyphs: Vec<String>,
    /// How many glyphs there are, and the last one counted.
    in_glyphs: usize,
    last: Option<String>,
}

impl Lost {
    /// Counts `n` more in `glyph` (glyphs come in font order, so a repeat is the last one named).
    pub(crate) fn add(&mut self, n: usize, glyph: Option<&str>) {
        self.entries = self.entries.saturating_add(n);
        if let Some(glyph) = glyph
            && self.last.as_deref() != Some(glyph)
        {
            self.last = Some(glyph.to_string());
            self.in_glyphs = self.in_glyphs.saturating_add(1);
            if self.glyphs.len() < MAX_LOSS_GLYPHS {
                self.glyphs.push(glyph.to_string());
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries == 0
    }

    /// The loss report's entry: `glyphs` is there only when glyphs lose something, and `glyphCount` only when it does
    /// not name them all.
    pub(crate) fn entry(self, family: &str, what: &str) -> Value {
        let mut entry = json!({ "family": family, "entries": self.entries, "what": what });
        if !self.glyphs.is_empty()
            && let Some(map) = entry.as_object_mut()
        {
            if self.in_glyphs > self.glyphs.len() {
                map.insert("glyphCount".into(), json!(self.in_glyphs));
            }
            map.insert("glyphs".into(), json!(self.glyphs));
        }
        entry
    }
}

/// What saving could not keep: extra entries and kept shapes of other format families. The UFO
/// and designspace readers' entries are records of the files as read; only the data some of them
/// hold is reported ([`glyphcraft_io_ufo::ufo::kept_data_losses`]), not the file layout, and
/// neither are the .glyphs reader's notes on spelling ([`glyphcraft_io_glyphs::is_spelling`]).
fn losses(font: &Font, targets: &[Family]) -> Vec<Value> {
    let mut counts: BTreeMap<&'static str, Lost> = BTreeMap::new();
    // The glyph whose entries are being counted; `None` for the font's own.
    let current: std::cell::Cell<Option<&str>> = std::cell::Cell::new(None);
    let record = |f: Family| matches!(f, Family::Ufo | Family::Designspace);
    // Counts the entries of `x` but for those `kept` says the format has a place for.
    let mut count = |x: &glyphcraft_model::Extra, kept: &dyn Fn(&glyphcraft_model::ExtraEntry) -> bool| {
        for e in x.iter().filter(|e| !targets.contains(&e.family) && !record(e.family) && !glyphcraft_io_glyphs::is_spelling(e) && !kept(e)) {
            counts.entry(family_name(e.family)).or_default().add(1, current.get());
        }
    };
    // A UFO keeps the keys a `.glyphs` file or a newer GlyphCraft had, except on shapes, in
    // GlyphCraft's own lib keys.
    let ufo = targets.contains(&Family::Ufo);
    let own = |e: &glyphcraft_model::ExtraEntry| ufo && matches!(e.family, Family::Glyphs | Family::Native);
    let none = |_: &glyphcraft_model::ExtraEntry| false;
    // Path data that the format's own writer either keeps or names in its loss report.
    let native = |e: &glyphcraft_model::ExtraEntry, keys: &[&str]| e.family == Family::Native && keys.contains(&e.key.as_str());
    let drawn = |e: &glyphcraft_model::ExtraEntry| native(e, &[CAP_AXIS_KEY, MASK_MODE_KEY]);
    count(&font.extra, &own);
    font.metrics.iter().for_each(|m| count(&m.extra, &own));
    font.masters.iter().for_each(|m| count(&m.extra, &own));
    for g in font.glyphs.iter() {
        current.set(Some(&g.name));
        count(&g.extra, &own);
        for l in &g.layers {
            count(&l.extra, &own);
            count(&l.info.attrs.extra, &own);
            l.info.guides.iter().for_each(|g| count(&g.extra, &own));
            l.info.annotations.iter().for_each(|a| count(&a.extra, &own));
            l.info.image.iter().for_each(|i| count(&i.extra, &own));
            let background = l.info.background.as_ref();
            if let Some(b) = background {
                count(&b.extra, &own);
                b.guides.iter().for_each(|g| count(&g.extra, &own));
                b.annotations.iter().for_each(|a| count(&a.extra, &own));
                b.image.iter().for_each(|i| count(&i.extra, &own));
            }
            let anchors = l.anchors.iter().chain(background.into_iter().flat_map(|b| b.anchors.iter()));
            anchors.for_each(|a| count(&a.extra, &none));
            for s in l.shapes.iter().chain(background.into_iter().flat_map(|b| b.shapes.iter())) {
                match s {
                    Shape::Path(p) => {
                        count(&p.extra, &|e| native(e, &[CONTOUR_NAME]));
                        count(&p.info.attrs.extra, &drawn);
                        // A node's other attribute keys travel in a UFO's node user data.
                        for n in &p.nodes {
                            count(&n.info.extra, &|e| ufo && e.family == Family::Glyphs && e.key.as_str() == "attr");
                        }
                    }
                    Shape::Component(c) => {
                        count(&c.extra, &none);
                        count(&c.info.attrs.extra, &drawn);
                    }
                    Shape::Image(i) => count(&i.extra, &none),
                    Shape::Raw(_) => {}
                }
            }
        }
    }
    let mut out: Vec<Value> =
        counts.into_iter().map(|(family, lost)| lost.entry(family, "keys read from that format, which this one has no place for")).collect();
    let mut shapes: BTreeMap<&'static str, Lost> = BTreeMap::new();
    for g in font.glyphs.iter() {
        for l in &g.layers {
            for s in l.shapes.iter().chain(l.info.background.iter().flat_map(|b| b.shapes.iter())) {
                if let Shape::Raw(r) = s
                    && !targets.contains(&r.family)
                {
                    shapes.entry(family_name(r.family)).or_default().add(1, Some(&g.name));
                }
            }
        }
    }
    for (family, lost) in shapes {
        out.push(lost.entry(family, "shapes read from that format that the model keeps as written, left out"));
    }
    // A `.glyphs` file carries the records themselves in its user data, and its writer reports
    // those too long for it.
    if !targets.contains(&Family::Designspace) && !targets.contains(&Family::Glyphs) {
        let items = glyphcraft_io_ufo::ufo::kept_data_losses(font, targets.contains(&Family::Ufo));
        if !items.is_empty() {
            let family = if font.source.format == SourceFormat::Designspace { "designspace" } else { "ufo" };
            out.push(json!({ "family": family, "entries": items.len(), "what": "data only the UFO or designspace files held", "items": items }));
        }
    }
    // A UFO 3 keeps bitmap strikes in its data folder ([`ufo_strikes`]); no other source format
    // but the native one has a place for them.
    if !font.bitmap_strikes.is_empty() && !(targets.contains(&Family::Ufo) && font.source.ufo_version != Some(2)) {
        let items: Vec<String> = font.bitmap_strikes.iter().map(|s| s.label()).collect();
        out.push(
            json!({ "family": "glyphcraft", "entries": items.len(), "what": "bitmap strikes, which this format has no place for", "items": items }),
        );
    }
    out
}

/// The files `files` beside a source of `format` (a package's UI state and feature files, a UFO's
/// `data/` and `images/`), as a loss.
fn side_files(files: &FileStore, format: SourceFormat) -> Value {
    let (family, what) = if glyphcraft_model::is_ufo_family(format) {
        ("ufo", "files beside the glyphs in the UFO")
    } else {
        ("glyphspackage", "files beside the glyphs in the package")
    };
    let names: Vec<&str> = files.0.keys().map(String::as_str).collect();
    json!({ "family": family, "entries": names.len(), "what": what, "files": names })
}

/// The files a document held beside a source of another format family, kept with it
/// ([`crate::DocState::ext`]) while its own format has no place for them, for a save back.
#[derive(Clone)]
pub(crate) struct ParkedFiles {
    /// The format whose writer knows the files' paths.
    format: SourceFormat,
    files: Arc<FileStore>,
}

impl ParkedFiles {
    pub(crate) fn loss(&self) -> Value {
        side_files(&self.files, self.format)
    }

    /// Whether a document whose font is of `format` has no place for the files.
    pub(crate) fn left_out_of(&self, format: SourceFormat) -> bool {
        glyphcraft_model::is_ufo_family(self.format) != glyphcraft_model::is_ufo_family(format)
    }
}

/// Puts the files `font` holds beside its source where a save in `format` looks for them. Those of
/// the other format family (a package's in a UFO, a UFO's in a `.glyphs` file or a package) are
/// taken out, and `parked` ones `format` takes are put back when the font has none; a UFO's move
/// to where a designspace keeps them, and back. Returns what is left out, as losses, and the files
/// taken out, to park. The caller then makes `font` one of `format`.
pub(crate) fn place_files(font: &mut Font, format: SaveFormat, parked: Option<&ParkedFiles>) -> (Vec<Value>, Option<ParkedFiles>) {
    let from = font.source.format;
    let to = if format == SaveFormat::Native { from } else { format.source() };
    let (mut losses, mut out, mut keyed) = (Vec::new(), None, from);
    if !font.files.is_empty() && glyphcraft_model::is_ufo_family(from) != glyphcraft_model::is_ufo_family(to) {
        let taken = ParkedFiles { format: from, files: std::mem::take(&mut font.files) };
        losses.push(taken.loss());
        out = Some(taken);
    }
    if font.files.is_empty()
        && let Some(p) = parked.filter(|p| !p.left_out_of(to))
    {
        font.files = p.files.clone();
        keyed = p.format;
    }
    if glyphcraft_model::is_ufo_family(to) {
        let lost = glyphcraft_io_ufo::designspace::move_files(font, keyed, to);
        if !lost.is_empty() {
            losses.push(json!({ "family": "designspace", "entries": lost.len(), "what": "files of the designspace's other UFOs", "files": lost }));
        }
    }
    (losses, out)
}

/// Spells `isFixedPitch` as `postscriptIsFixedPitch` in the font's, the masters' and the instances'
/// parameters when a UFO or a designspace becomes a `.glyphs` file or package: the short name would
/// there give every glyph the advance of the space. The caller then makes `font` one of `format`.
/// Whether anything was renamed.
pub(crate) fn keep_advances(font: &mut Font, format: SaveFormat) -> bool {
    use glyphcraft_model::param_names::fixed_pitch_as_flag;
    if !matches!(format, SaveFormat::Glyphs | SaveFormat::GlyphsPackage) || !glyphcraft_model::is_ufo_family(font.source.format) {
        return false;
    }
    let mut renamed = false;
    if let Some(params) = fixed_pitch_as_flag(&font.info.params) {
        Arc::make_mut(&mut font.info).params = params;
        renamed = true;
    }
    if font.masters.iter().any(|m| fixed_pitch_as_flag(&m.params).is_some()) {
        for m in Arc::make_mut(&mut font.masters) {
            if let Some(params) = fixed_pitch_as_flag(&m.params) {
                m.params = params;
            }
        }
        renamed = true;
    }
    if font.instances.iter().any(|i| fixed_pitch_as_flag(&i.params).is_some()) {
        for i in Arc::make_mut(&mut font.instances) {
            if let Some(params) = fixed_pitch_as_flag(&i.params) {
                i.params = params;
            }
        }
        renamed = true;
    }
    renamed
}

/// Puts the variation sequences that glyph names stand for into the font's list when a document of
/// another format becomes a UFO or a designspace, where a name gives none. The caller then makes
/// `font` one of `format`.
pub(crate) fn keep_sequences(font: &mut Font, format: SaveFormat) {
    if !format.is_ufo() || glyphcraft_model::is_ufo_family(font.source.format) {
        return;
    }
    let all = glyphcraft_model::effective_variation_sequences(font);
    if all.iter().any(|(_, named)| *named) {
        Arc::make_mut(&mut font.info).variation_sequences = all.into_iter().map(|(s, _)| s).collect();
    }
}

/// Keeps the anchors composites get from their components when a document of another format becomes a UFO or a
/// designspace, which pass them on only where their filter list says so ([`glyphcraft_compile::keep_passed_anchors`]).
/// The caller then makes `font` one of `format`. Whether anything changed.
pub(crate) fn keep_anchors(font: &mut Font, format: SaveFormat) -> bool {
    format != SaveFormat::Native && glyphcraft_compile::keep_passed_anchors(font, format.is_ufo())
}

/// Keeps what each master's lists of several parts say (the code pages, the selection bits, the name records) when a
/// document of another format becomes a UFO or a designspace, where a master's list takes the place of the font's, or the
/// other way round, where they add up ([`glyphcraft_model::master_lists`]). The caller then makes `font` one of `format`.
/// Whether anything changed.
pub(crate) fn keep_lists(font: &mut Font, format: SaveFormat) -> bool {
    use glyphcraft_model::master_lists::{into_glyphs, into_ufo, mark_stated_whole};
    match (glyphcraft_model::is_ufo_family(font.source.format), format) {
        (false, SaveFormat::Ufo | SaveFormat::Ufoz | SaveFormat::Designspace) => {
            let changed = into_ufo(font);
            mark_stated_whole(Arc::make_mut(&mut font.extra));
            changed
        }
        (true, SaveFormat::Glyphs | SaveFormat::GlyphsPackage) => into_glyphs(font),
        _ => false,
    }
}

/// `font` with its files where a save in `format` looks for them ([`place_files`]) and its
/// advances, the anchors of its composites and its masters' lists kept ([`keep_advances`],
/// [`keep_anchors`], [`keep_lists`]), and the losses of that; `None` when nothing changes.
fn placed(font: &Font, format: SaveFormat) -> Option<(Font, Vec<Value>)> {
    if format == SaveFormat::Native || font.source.format == format.source() {
        return None;
    }
    let mut font = font.clone();
    let anchors = keep_anchors(&mut font, format);
    let lists = keep_lists(&mut font, format);
    if !keep_advances(&mut font, format) && !anchors && !lists && font.files.is_empty() {
        return None;
    }
    let (losses, _) = place_files(&mut font, format, None);
    Some((font, losses))
}

/// Layers a UFO has no place for: the other layers of masters stored as a layer of another UFO, and
/// in a UFO 2 every layer but the masters' own.
fn ufo_layer_losses(font: &Font, designspace: bool) -> Option<Value> {
    let mut lost = Lost::default();
    for (glyph, n) in glyphcraft_io_ufo::ufo::layers_left_out_by_glyph(font, designspace) {
        lost.add(n, Some(&glyph));
    }
    let what = if font.source.ufo_version == Some(2) {
        "layers other than the masters' own, and backgrounds, which a UFO 2 has no place for"
    } else {
        "other layers of masters stored as a layer of another UFO, which have no UFO layer of their own"
    };
    (!lost.is_empty()).then(|| lost.entry("glyphs", what))
}

/// Font information (properties, parameters, settings, user data, instance fields) a UFO, or a
/// designspace and its UFOs, has no place for yet.
fn ufo_info_losses(font: &Font, files: FilesFrom) -> Option<Value> {
    let designspace = files == FilesFrom::Designspace;
    let items = if designspace { glyphcraft_io_ufo::designspace::info_losses(font) } else { glyphcraft_io_ufo::ufo::info_losses_for(font, files) };
    let family = if font.source.format == SourceFormat::Glyphs { "glyphs" } else { "glyphcraft" };
    let what =
        if designspace { "font information a designspace and its UFOs have no place for yet" } else { "font information a UFO has no place for yet" };
    (!items.is_empty()).then(|| json!({ "family": family, "entries": items.len(), "what": what, "items": items }))
}

/// Font information the `.glyphs` version being written has no place for.
fn glyphs_info_losses(font: &Font) -> Option<Value> {
    let items = glyphcraft_io_glyphs::info_losses(font);
    (!items.is_empty()).then(
        || json!({ "family": "glyphcraft", "entries": items.len(), "what": "font information this .glyphs version has no place for", "items": items }),
    )
}

/// The loss report's entry for what [`glyphcraft_io_glyphs::convert`] named; `None` for no line.
pub(crate) fn version_loss(from: u32, to: u32, items: Vec<String>) -> Option<Value> {
    let what = if from == to {
        format!("names of which a version {to} file has one where the document had two")
    } else {
        format!("values the version {from} file had that version {to} has no form for or may not read")
    };
    (!items.is_empty()).then(|| json!({ "family": "glyphs", "entries": items.len(), "what": what, "items": items }))
}

/// What a `.glyphs` file of `font` in another format version changes, by writing and reading it back
/// ([`glyphcraft_io_glyphs::read_back_losses`]). A cancel stops it, and a file that could not be opened again is refused,
/// before anything is written to disk.
pub(crate) fn read_back_losses(font: &Font) -> Result<Vec<String>> {
    use glyphcraft_io_glyphs::NoComparison;
    glyphcraft_io_glyphs::read_back_losses(font, &crate::work::cancelled).map_err(|e| match e {
        NoComparison::Stopped => crate::EngineError::Cancelled,
        NoComparison::Unreadable(why) => crate::EngineError::Io(why),
    })
}

fn family_name(f: Family) -> &'static str {
    match f {
        Family::Glyphs => "glyphs",
        Family::Ufo => "ufo",
        Family::Designspace => "designspace",
        Family::Binary => "binary",
        Family::Native => "glyphcraft",
    }
}

/// `font` with the JPEG and TIFF images its UFOs hold as PNG files, decoded under the image
/// limits ([`glyphcraft_io_ufo::images`]); `None` when it has none. A file that does not decode
/// stays as it is, and the loss report names it.
fn ufo_images_as_png(font: &Font, files: FilesFrom) -> Option<Font> {
    let convert = |bytes: &[u8]| -> Option<Vec<u8>> {
        let image = glyphcraft_imagery::decode_rgba(bytes, glyphcraft_imagery::MAX_PIXELS).ok()?;
        glyphcraft_imagery::to_png(&image).ok()
    };
    glyphcraft_io_ufo::images::to_png(font, files, &convert)
}

/// The result of a save.
pub struct Saved {
    pub bytes: usize,
    pub files_written: usize,
    pub files_removed: usize,
    pub losses: Vec<Value>,
    /// What stays in the folders it wrote to.
    pub(crate) left: LeftFiles,
}

/// The files a save found in the folders it wrote to and neither wrote nor removed: by UFO (`""` for a single UFO or a
/// package), then by path in it.
#[derive(Clone, Debug, Default)]
pub(crate) struct LeftFiles(BTreeMap<String, UfoFiles>);

impl LeftFiles {
    fn of(files: UfoFiles) -> Self {
        LeftFiles([(String::new(), files)].into())
    }

    /// Whether `bytes` are the file `path` of `ufo`.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn holds(&self, ufo: &str, path: &str, bytes: &[u8]) -> bool {
        self.0.get(ufo).and_then(|files| files.get(path)).is_some_and(|held| held == bytes)
    }

    /// Keeps the files `keep` answers yes to: it gets the UFO, the path in it and the contents.
    pub(crate) fn retain(&mut self, keep: impl Fn(&str, &str, &[u8]) -> bool) {
        for (ufo, files) in &mut self.0 {
            files.retain(|path, bytes| keep(ufo, path, bytes));
        }
    }

    /// Puts those of `ufo` beside the files a save writes there.
    fn put_beside(&self, ufo: &str, written: &mut UfoFiles) {
        for (path, bytes) in self.0.get(ufo).into_iter().flatten() {
            written.entry(path.clone()).or_insert_with(|| bytes.clone());
        }
    }
}

/// `font` as [`ufo_images_as_png`] would give it, without decoding: each image file whose
/// header names a format the decoder reads, within its size limits, counts as converted (an empty
/// PNG file under the new name). For the loss report, which looks only at file names.
fn ufo_images_as_png_by_header(font: &Font, files: FilesFrom) -> Option<Font> {
    use glyphcraft_imagery::{MAX_PIXELS, MAX_SIDE};
    let convert = |bytes: &[u8]| -> Option<Vec<u8>> {
        let info = glyphcraft_imagery::sniff(bytes).ok()?;
        let fits = info.width <= MAX_SIDE && info.height <= MAX_SIDE && u64::from(info.width) * u64::from(info.height) <= MAX_PIXELS;
        (info.format.decodable() && fits).then(Vec::new)
    };
    glyphcraft_io_ufo::images::to_png(font, files, &convert)
}

/// What saving `font` in `format` would leave out, as [`save`] reports it in `Saved::losses`,
/// worked out without writing. A JPEG or TIFF image a UFO holds as PNG after the save is not
/// named; one whose header the decoder refuses is. A file with a good header and a damaged body
/// is named by the save but not here.
pub fn save_losses(font: &Font, format: SaveFormat) -> Vec<Value> {
    #[cfg(test)]
    WHOLE_REPORTS.with(|n| n.set(n.get().saturating_add(1)));
    let (font, dropped) = as_saved(font, format);
    let mut losses = loss_report(&font, format);
    losses.extend(dropped);
    losses
}

#[cfg(test)]
thread_local! {
    /// How many times [`save_losses`] has run on this thread.
    pub(crate) static WHOLE_REPORTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether [`save_losses`] of `a` and `b` in `format` may differ, where the two fonts differ in nothing
/// but their glyphs and their kerning, but for [`order_losses_may_differ`]. `false` is certain. It costs what the glyphs and the kerning of
/// the two fonts cost, not a trial save of the font's information
/// ([`glyphcraft_io_ufo::ufo::info_losses_may_differ`]), but where a UFO holds a file that could not be read.
pub(crate) fn save_losses_may_differ(a: &Font, b: &Font, format: SaveFormat) -> bool {
    if !format.is_ufo() {
        return save_losses(a, format) != save_losses(b, format);
    }
    let ((a, a_dropped), (b, b_dropped)) = (as_saved(a, format), as_saved(b, format));
    a_dropped != b_dropped
        || contents_losses(&a, format) != contents_losses(&b, format)
        || ufo_strike_losses(&a) != ufo_strike_losses(&b)
        || glyphcraft_io_ufo::ufo::info_losses_may_differ(&a, &b, files_from(format))
}

/// [`save_losses_may_differ`] for the loss of the UFOs' own glyph orders, which it leaves out: `a` and `b`
/// are the fonts with all their glyphs.
pub(crate) fn order_losses_may_differ(a: &Font, b: &Font, format: SaveFormat) -> bool {
    let (a, b) = (crate::linked::unlinked(a), crate::linked::unlinked(b));
    format == SaveFormat::Designspace && glyphcraft_io_ufo::ufo::order_losses_may_differ(&a, &b)
}

/// `font` as a save in `format` prepares it, for its loss report, and the losses of that.
fn as_saved(font: &Font, format: SaveFormat) -> (Font, Vec<Value>) {
    let own = crate::linked::unlinked(font).into_owned();
    let (font, dropped) = placed(&own, format).unwrap_or((own, Vec::new()));
    let converted = if format.is_ufo() { ufo_images_as_png_by_header(&font, files_from(format)) } else { None };
    (converted.unwrap_or(font), dropped)
}

/// Where the UFO writer for `format` finds the files of a master.
fn files_from(format: SaveFormat) -> FilesFrom {
    if format == SaveFormat::Designspace { FilesFrom::Designspace } else { FilesFrom::Single }
}

/// The losses of saving `font`, as [`save`] has prepared it, in `format`.
fn loss_report(font: &Font, format: SaveFormat) -> Vec<Value> {
    let mut losses = contents_losses(font, format);
    if format.is_ufo() {
        losses.extend(ufo_info_losses(font, files_from(format)));
        losses.extend(ufo_strike_losses(font));
    }
    if matches!(format, SaveFormat::Glyphs | SaveFormat::GlyphsPackage) {
        losses.extend(glyphs_info_losses(font));
    }
    // A single file has no place for a package's side files (UI state, version 4 feature files).
    if format == SaveFormat::Glyphs && !font.files.is_empty() {
        losses.push(side_files(&font.files, SourceFormat::GlyphsPackage));
    }
    losses
}

/// The part of [`loss_report`] that comes before the font information: keys, shapes and layers.
fn contents_losses(font: &Font, format: SaveFormat) -> Vec<Value> {
    let mut losses = if format == SaveFormat::Native { Vec::new() } else { losses(font, format.families()) };
    if format.is_ufo() {
        losses.extend(ufo_layer_losses(font, format == SaveFormat::Designspace));
    }
    losses
}

/// The files already in the folder `path`; none when a dry run has not created it.
fn folder_files(path: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    // Both callers write there next, and were allowed to.
    if is_folder(path) { crate::file_access::unguarded(|| read_folder(path)) } else { Ok(BTreeMap::new()) }
}

/// Which files and UFOs that are already there a designspace save may replace. The other formats
/// write one file or folder, which the caller names.
pub(crate) enum Replace<'a> {
    /// Every one: the caller forces the save.
    All,
    /// The .designspace at the save's path and the UFOs it names, which the caller chose to replace
    /// with it, and those in the list.
    Named(&'a [PathBuf]),
    /// Those in the list alone.
    Own(&'a [PathBuf]),
}

/// What two spellings of one place on disk have in common.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    /// Where the path leads ([`resolved`]).
    At(PathBuf),
    /// The device and number of the folder there, for one reached through two mounts.
    #[cfg_attr(not(unix), allow(dead_code))]
    Node(u64, u64),
    /// A name nothing has yet, in lower case, where the file system usually takes upper and lower case for the same.
    Folded(String),
}

/// Every [`Place`] of `path`: two paths that share one lead to the same file or folder.
fn places(path: &Path) -> Vec<Place> {
    let at = resolved(path);
    let mut out = Vec::new();
    let there = std::fs::metadata(path).ok();
    #[cfg(unix)]
    if let Some(meta) = &there {
        use std::os::unix::fs::MetadataExt as _;
        out.push(Place::Node(meta.dev(), meta.ino()));
    }
    if there.is_none() && cfg!(any(target_os = "macos", windows)) {
        out.push(Place::Folded(at.to_string_lossy().to_lowercase()));
    }
    out.push(Place::At(at));
    out
}

/// Whether `a` and `b` are one file, also where the disk takes upper and lower case for the same. Two hard links to one
/// file are two: a save to one leaves the other as it is.
pub(crate) fn one_file(a: &Path, b: &Path) -> bool {
    let name = |path: &Path| path.file_name().map(|n| n.to_string_lossy().to_lowercase());
    let folder = |path: &Path| path.parent().map(resolved);
    resolved(a) == resolved(b) || (name(a) == name(b) && folder(a) == folder(b) && places(a).iter().any(|place| places(b).contains(place)))
}

/// The files of one UFO, by path relative to it.
type UfoFiles = BTreeMap<String, Vec<u8>>;

/// The places a save of several UFOs writes, with the files each gets (`None` for the .designspace).
#[derive(Default)]
struct Places<'a>(BTreeMap<Place, (PathBuf, Option<&'a UfoFiles>)>);

impl<'a> Places<'a> {
    /// Refuses `files` at `path` when something else goes to the same place under another spelling of it. UFOs with
    /// the same files may share one.
    fn check(&self, path: &Path, files: &UfoFiles) -> Result<()> {
        for place in places(path) {
            if let Some((other, held)) = self.0.get(&place)
                && *held != Some(files)
            {
                return Err(EngineError::Io(format!(
                    "{} and {} are the same place on disk, and the save has different data for each: give every source a file of its own in the .designspace, or save as a .glyphcraft file",
                    other.display(),
                    path.display()
                )));
            }
        }
        Ok(())
    }

    fn note(&mut self, path: &Path, files: Option<&'a UfoFiles>) {
        for place in places(path) {
            self.0.entry(place).or_insert_with(|| (path.to_path_buf(), files));
        }
    }

    /// [`Places::check`], then [`Places::note`].
    fn add(&mut self, path: &Path, files: &'a UfoFiles) -> Result<()> {
        self.check(path, files)?;
        self.note(path, Some(files));
        Ok(())
    }
}

/// What a save writes, made by [`prepare_save`] before anything is written.
pub(crate) struct PreparedSave {
    body: Body,
    losses: Vec<Value>,
}

enum Body {
    /// A `.glyphcraft` file, made as it is written.
    Native(Box<Font>),
    /// One file, written atomically.
    File(Vec<u8>),
    Ufoz(Vec<u8>),
    Package(BTreeMap<String, Vec<u8>>),
    Ufo(BTreeMap<String, Vec<u8>>),
    /// The document and the files of each UFO, by the UFO's path relative to the document's folder.
    Designspace(String, BTreeMap<String, BTreeMap<String, Vec<u8>>>),
}

/// Writes `font` to `path` in `format`. A single file is written atomically. A package writes
/// only the files whose bytes differ from what is on disk, and removes glyph files the document
/// no longer has. Linked glyphs and masters (Import Font, Import Master) are left out.
///
/// What is at `path` is replaced, for a designspace with the UFOs it names. Any other file or UFO
/// where a designspace's UFO goes is refused before anything is written. When the save fails, every file is put back as it
/// was; the error names one that could not be.
pub fn save(font: &Font, path: &Path, format: SaveFormat) -> Result<Saved> {
    let prepared = prepare_save(font, &*crate::glyph_data::builtin()?, path, format)?;
    prepared.check(path, &Replace::Named(&[]))?;
    crate::cmd::file_io::save_together(prepared.is_one_file(), || prepared.write(path)).map_err(|failed| failed.error)
}

/// Makes everything a save of `font` to `path` in `format` writes ([`save`]), and writes nothing. `data` is the glyph data
/// the font was opened with: a UFO leaves out the alignment that opening worked out with it.
pub(crate) fn prepare_save(font: &Font, data: &GlyphData, path: &Path, format: SaveFormat) -> Result<PreparedSave> {
    let own = crate::linked::unlinked(font);
    let (moved, dropped) = placed(&own, format).unzip();
    let font: &Font = moved.as_ref().unwrap_or(&own);
    let files_from = if format == SaveFormat::Designspace { FilesFrom::Designspace } else { FilesFrom::Single };
    let converted = if format.is_ufo() { ufo_images_as_png(font, files_from) } else { None };
    let font: &Font = converted.as_ref().unwrap_or(font);
    let stated = if format.is_ufo() { crate::stated_placement::as_stated(font, data) } else { None };
    let font: &Font = stated.as_ref().unwrap_or(font);
    // A command that saves a document prepared it, and named this; one that converts files did not.
    let mut named = Vec::new();
    let joined = matches!(format, SaveFormat::Glyphs | SaveFormat::GlyphsPackage).then(|| {
        let mut font = font.clone();
        named = glyphcraft_io_glyphs::join_names(&mut font);
        font
    });
    let font: &Font = joined.as_ref().unwrap_or(font);
    let (in_version, lines) = match &joined {
        Some(font) => glyphcraft_io_glyphs::in_written_version(font),
        None => (std::borrow::Cow::Borrowed(font), Vec::new()),
    };
    named.extend(lines);
    if matches!(in_version, std::borrow::Cow::Owned(_)) {
        named.extend(read_back_losses(&in_version)?);
    }
    let changed = version_loss(font.source.kept_version(), font.source.glyphs_version.unwrap_or(3), named);
    let font: &Font = &in_version;
    let mut losses = loss_report(font, format);
    losses.extend(changed);
    losses.extend(dropped.unwrap_or_default());
    let ufo = || -> Result<BTreeMap<String, Vec<u8>>> {
        let mut files = glyphcraft_io_ufo::ufo::write(font)?;
        files.extend(ufo_strikes::files(font).0);
        Ok(files)
    };
    let body = match format {
        SaveFormat::Native => {
            // Before an earlier version of the file is kept and anything is written.
            let least = glyphcraft_format::least_size(font);
            if least > glyphcraft_format::MAX_BYTES {
                return Err(glyphcraft_format::FormatError::TooLarge(least).into());
            }
            // Layouts the .glyphs reader kept for values an edit has since changed.
            let pruned = glyphcraft_io_glyphs::without_stale_layouts(font);
            Body::Native(Box::new(pruned.unwrap_or_else(|| font.clone())))
        }
        SaveFormat::Glyphs => Body::File(glyphcraft_io_glyphs::write(&crate::stated_placement::without_notes(font.clone()))?.into_bytes()),
        SaveFormat::GlyphsPackage => Body::Package(glyphcraft_io_glyphs::write_package(&crate::stated_placement::without_notes(font.clone()))?),
        SaveFormat::Ufo => Body::Ufo(ufo()?),
        SaveFormat::Ufoz => Body::Ufoz(glyphcraft_io_ufo::zip::write_ufoz(&ufo()?, &ufoz_root(path))?),
        SaveFormat::Designspace => {
            let mut out = glyphcraft_io_ufo::designspace::write(font)?;
            // The strikes go into the default master's UFO.
            let strikes = ufo_strikes::files(font).0;
            if !strikes.is_empty() {
                let mut named = font.clone();
                let id = named.default_master()?.id.clone();
                let ufo = glyphcraft_io_ufo::designspace::keep_ufo_name(&mut named, &id);
                let ufo = ufo.map(|p| p.trim_end_matches('/').to_string()).filter(|n| out.ufos.contains_key(n));
                if let Some(files) = ufo.or_else(|| out.ufos.keys().next().cloned()).and_then(|n| out.ufos.get_mut(&n)) {
                    files.extend(strikes);
                }
            }
            Body::Designspace(out.document, out.ufos)
        }
    };
    Ok(PreparedSave { body, losses })
}

impl PreparedSave {
    /// The names of the UFOs a designspace save writes, relative to the document's folder.
    pub(crate) fn ufos(&self) -> Vec<String> {
        match &self.body {
            Body::Designspace(_, ufos) => ufos.keys().cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// Whether the save is a single file, which is written whole or not at all.
    pub(crate) fn is_one_file(&self) -> bool {
        matches!(self.body, Body::Native(_) | Body::File(_) | Body::Ufoz(_))
    }

    /// The files, packages and UFOs a save to `path` writes.
    pub(crate) fn targets(&self, path: &Path) -> Vec<PathBuf> {
        let dir = path.parent().unwrap_or(Path::new("."));
        std::iter::once(path.to_path_buf()).chain(self.ufos().iter().map(|name| dir.join(name))).collect()
    }

    /// Refuses a designspace save to `path` that cannot write one of its files, that has different
    /// data for two spellings of one place, or that would replace a file or UFO `replace` does not cover. [`PreparedSave::write`] checks what the other
    /// formats write.
    pub(crate) fn check(&self, path: &Path, replace: &Replace<'_>) -> Result<()> {
        let Body::Designspace(_, ufos) = &self.body else { return Ok(()) };
        glyphcraft_format::output::check_clobber(path)?;
        if is_folder(path) {
            return Err(EngineError::Io(format!("cannot write a designspace to {}: it is a folder", path.display())));
        }
        let dir = path.parent().unwrap_or(Path::new("."));
        let mut targets = vec![path.to_path_buf()];
        let mut places = Places::default();
        places.note(path, None);
        for (rel, files) in ufos {
            let ufo = safe_join_relative(dir, rel)?;
            write_allowed(&ufo)?;
            check_ufo_target(&ufo)?;
            places.add(&ufo, files)?;
            targets.push(ufo);
        }
        match replace {
            Replace::All => Ok(()),
            Replace::Own(own) => refuse_unread(&targets, own, OR_FORCE),
            Replace::Named(own) => {
                let mut covered = own.to_vec();
                covered.extend(named_ufos(path));
                covered.push(path.to_path_buf());
                refuse_unread(&targets, &covered, "choose another folder, or move it away")
            }
        }
    }

    /// Writes the save to `path`, a package, a UFO and a designspace file by file: the caller runs it in
    /// [`crate::cmd::file_io::save_together`], which takes back what was written when it fails.
    pub(crate) fn write(self, path: &Path) -> Result<Saved> {
        let losses = self.losses;
        match self.body {
            Body::Native(font) => {
                let bytes = glyphcraft_format::write_atomic_with(path, |out| glyphcraft_format::write_to(&font, out))?;
                let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
                Ok(Saved { bytes, files_written: 1, files_removed: 0, losses, left: LeftFiles::default() })
            }
            Body::File(bytes) => {
                glyphcraft_format::write_atomic(path, &bytes)?;
                Ok(Saved { bytes: bytes.len(), files_written: 1, files_removed: 0, losses, left: LeftFiles::default() })
            }
            Body::Ufoz(bytes) => {
                if path.is_dir() {
                    return Err(EngineError::Io(format!("cannot write a UFOZ to {}: it is a folder", path.display())));
                }
                glyphcraft_format::write_atomic(path, &bytes)?;
                Ok(Saved { bytes: bytes.len(), files_written: 1, files_removed: 0, losses, left: LeftFiles::default() })
            }
            Body::Package(files) => {
                let (written, removed, left) = write_package(path, &files)?;
                let bytes = files.values().map(Vec::len).sum();
                Ok(Saved { bytes, files_written: written, files_removed: removed, losses, left: LeftFiles::of(left) })
            }
            Body::Ufo(files) => {
                let (written, removed, left) = write_ufo(path, &files)?;
                let bytes = files.values().map(Vec::len).sum();
                Ok(Saved { bytes, files_written: written, files_removed: removed, losses, left: LeftFiles::of(left) })
            }
            Body::Designspace(document, ufos) => {
                let dir = path.parent().unwrap_or(Path::new("."));
                let (mut written, mut removed, mut bytes) = (0, 0, document.len());
                let mut left = LeftFiles::default();
                let mut places = Places::default();
                for (rel, files) in &ufos {
                    let ufo = safe_join_relative(dir, rel)?;
                    // Only once the first of two is there does every file system show that they are one.
                    places.check(&ufo, files)?;
                    let (w, r, stays) = write_ufo(&ufo, files)?;
                    left.0.insert(rel.clone(), stays);
                    places.note(&ufo, Some(files));
                    written += w;
                    removed += r;
                    bytes += files.values().map(Vec::len).sum::<usize>();
                }
                // The document last, so a crash before it leaves the old document pointing at UFOs
                // that are each complete.
                if std::fs::read(path).ok().as_deref() != Some(document.as_bytes()) {
                    glyphcraft_format::write_atomic(path, document.as_bytes())?;
                    written += 1;
                }
                Ok(Saved { bytes, files_written: written, files_removed: removed, losses, left })
            }
        }
    }

    /// The font these files give when they are read, with the files `left` beside them, as [`open_source`] reads them
    /// once they are written; and whether they are a native file.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn read_back(self, left: &LeftFiles) -> Result<(Font, bool)> {
        let ((font, _), native) = match self.body {
            Body::Native(font) => (open_native(&glyphcraft_format::save(&font)?, None)?, true),
            Body::File(bytes) => {
                let text = std::str::from_utf8(&bytes).ok().filter(|_| !glyphcraft_format::is_compressed(&bytes));
                match text.filter(|text| !is_native(text)) {
                    Some(text) => (glyphcraft_io_glyphs::read_reporting(text)?, false),
                    None => (open_native(&bytes, None)?, true),
                }
            }
            Body::Ufoz(bytes) => (ufoz_font(&bytes)?, false),
            Body::Package(mut files) => {
                left.put_beside("", &mut files);
                (glyphcraft_io_glyphs::read_package_reporting(&files)?, false)
            }
            Body::Ufo(mut files) => {
                left.put_beside("", &mut files);
                (ufo_font(&files)?, false)
            }
            Body::Designspace(document, mut ufos) => {
                for (ufo, files) in &mut ufos {
                    left.put_beside(ufo, files);
                }
                (designspace_font(&document, &ufos)?, false)
            }
        };
        Ok((font, native))
    }
}

/// What to do about [`refuse_unread`], for a command with a `force` parameter.
pub(crate) const OR_FORCE: &str = "choose another folder, or pass force: true to replace it";

/// Refuses the first of `targets` where something is that is none of `own`; `instead` says what
/// the caller can do.
pub(crate) fn refuse_unread(targets: &[PathBuf], own: &[PathBuf], instead: &str) -> Result<()> {
    match unread(targets, own).first() {
        None => Ok(()),
        Some(taken) => Err(EngineError::Io(format!(
            "{} is already there, and what it holds now was neither read nor written here, so nothing was written: {instead}",
            taken.display()
        ))),
    }
}

/// Those of `targets` where something is that is none of `own`.
pub(crate) fn unread<'a>(targets: &'a [PathBuf], own: &[PathBuf]) -> Vec<&'a PathBuf> {
    let own: BTreeSet<PathBuf> = own.iter().map(|p| resolved(p)).collect();
    targets.iter().filter(|t| occupied(t) && !own.contains(&resolved(t))).collect()
}

/// Whether something is at `path` that a write there would replace: anything but an empty folder.
pub(crate) fn occupied(path: &Path) -> bool {
    use glyphcraft_format::output;
    if output::held_file(path) || output::held_dir(path) {
        return true;
    }
    match std::fs::symlink_metadata(path) {
        Err(_) => false,
        Ok(meta) if meta.is_dir() => std::fs::read_dir(path).map_or(true, |mut entries| entries.next().is_some()),
        Ok(_) => true,
    }
}

/// The UFOs the designspace at `path` names, as it spells them; none when there is no designspace
/// that can be read.
pub(crate) fn named_ufo_files(path: &Path) -> Vec<String> {
    // What a save would replace, wherever it is.
    let text = crate::file_access::unguarded(|| read_file(path)).ok().and_then(|bytes| String::from_utf8(bytes).ok());
    text.and_then(|t| glyphcraft_io_ufo::designspace::ufo_paths(&t).ok()).unwrap_or_default()
}

/// [`named_ufo_files`], where they are.
fn named_ufos(path: &Path) -> Vec<PathBuf> {
    let dir = path.parent().unwrap_or(Path::new("."));
    named_ufo_files(path).iter().map(|name| dir.join(name)).collect()
}

/// Writes a `.glyphspackage`'s files into `path`: only files whose bytes differ; then removes the
/// glyph files the document no longer has. Returns how many it wrote and removed, and the other files that are there.
fn write_package(path: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<(usize, usize, UfoFiles)> {
    if glyphcraft_format::output::held_file(path) || (path.exists() && !path.is_dir()) {
        return Err(EngineError::Io(format!("cannot write a package to {}: it is a file", path.display())));
    }
    write_allowed(path)?;
    glyphcraft_format::output::check_clobber(path)?;
    glyphcraft_format::output::create_dir_all(path).map_err(|e| io_err("create", path, e))?;
    let mut on_disk = folder_files(path)?;
    let mut written = 0;
    for (rel, bytes) in files {
        if on_disk.get(rel) == Some(bytes) {
            continue;
        }
        let target = safe_join(path, rel)?;
        if let Some(parent) = target.parent() {
            glyphcraft_format::output::create_dir_all(parent).map_err(|e| io_err("create", parent, e))?;
        }
        glyphcraft_format::write_atomic(&target, bytes)?;
        written += 1;
    }
    let mut removed = 0;
    let stale = |rel: &str| rel.starts_with("glyphs/") && rel.ends_with(".glyph");
    for rel in on_disk.keys().filter(|r| stale(r) && !files.contains_key(*r)) {
        let target = safe_join(path, rel)?;
        glyphcraft_format::output::remove_file(&target).map_err(|e| io_err("remove", &target, e))?;
        if !glyphcraft_format::output::dry_run() {
            glyphcraft_format::written::record(path);
        }
        removed += 1;
    }
    on_disk.retain(|rel, _| !stale(rel) && !files.contains_key(rel));
    Ok((written, removed, on_disk))
}

/// The folder a UFOZ written to `path` holds its UFO in: the file's name with `.ufo`, as UFO
/// writers name it.
fn ufoz_root(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.is_empty() && !s.contains(['/', '\\']));
    format!("{}.ufo", stem.as_deref().unwrap_or("font"))
}

/// What [`export_ufos`] wrote: each UFO's path, master and number of files written.
pub struct Exported {
    pub files: Vec<(PathBuf, String, usize)>,
    pub losses: Vec<Value>,
}

/// What [`export_ufos`] would leave out of `font`, worked out without writing, as [`save_losses`]
/// works it out for a save.
pub fn export_losses(font: &Font) -> Vec<Value> {
    export_losses_with(font, None)
}

/// The image files an export to UFO reads.
#[derive(Clone, Copy)]
pub struct ImageFiles<'a> {
    /// Where they are read.
    pub assets: &'a dyn AssetStore,
    /// The font is in the document of a UFO, whose bare image names are files of its own
    /// `images/` folder: only paths that name a folder are read.
    pub in_ufo: bool,
}

/// [`export_losses`] for an export that reads the image files `images` gives.
pub(crate) fn export_losses_with(font: &Font, images: Option<ImageFiles<'_>>) -> Vec<Value> {
    let mut font = font.clone();
    font.source.ufo_version = Some(3);
    let converted = ufo_images_as_png_by_header(&font, FilesFrom::PerMaster);
    let font = converted.as_ref().unwrap_or(&font);
    match images {
        Some(images) => export_report_with_images(font, images),
        None => export_loss_report(font),
    }
}

/// [`export_loss_report`] with the image files the layers name counted as files of a UFO, so that
/// only those that cannot be read or decoded are losses. The files beside a source of another
/// kind are a loss all the same.
fn export_report_with_images(font: &Font, images: ImageFiles<'_>) -> Vec<Value> {
    let mut out = font.clone();
    let beside = (!out.files.is_empty() && !glyphcraft_model::is_ufo_family(out.source.format)).then(|| side_files(&out.files, out.source.format));
    if beside.is_some() {
        out.files = Default::default();
    }
    let folder = |_: &str| None;
    let to = crate::image_carry::IntoUfo { files: FilesFrom::PerMaster, only: None, folder: &folder, decode: true, in_ufo: images.in_ufo };
    let made = crate::image_carry::into_ufo(&mut out, &to, images.assets);
    if !made.is_empty() {
        if !glyphcraft_model::is_ufo_family(out.source.format) {
            out.source.format = SourceFormat::Ufo;
        }
        Arc::make_mut(&mut out.files).0.extend(made);
    }
    let mut losses = export_loss_report(&out);
    losses.extend(beside);
    losses
}

/// The losses of exporting `font`, as [`export_ufos`] has prepared it.
fn export_loss_report(font: &Font) -> Vec<Value> {
    let mut losses = losses(font, &[Family::Ufo]);
    losses.extend(ufo_layer_losses(font, false));
    if !font.files.is_empty() && !glyphcraft_model::is_ufo_family(font.source.format) {
        losses.push(side_files(&font.files, font.source.format));
    }
    losses.extend(ufo_info_losses(font, FilesFrom::PerMaster));
    losses.extend(ufo_strike_losses(font));
    losses
}

/// Strikes a UFO holds less of than the font does.
fn ufo_strike_losses(font: &Font) -> Option<Value> {
    let items = ufo_strikes::files(font).1;
    (!items.is_empty())
        .then(|| json!({ "family": "glyphcraft", "entries": items.len(), "what": "bitmap strikes a UFO holds only in part", "items": items }))
}

/// Writes each of `masters` as its own UFO 3 into the folder `destination`. With `images`, the
/// image files the master's layers name outside a UFO go into its `images/` folder
/// ([`crate::image_carry::into_ufo`]).
pub fn export_ufos(font: &Font, data: &GlyphData, masters: &[String], destination: &Path, images: Option<ImageFiles<'_>>) -> Result<Exported> {
    let mut font = crate::stated_placement::as_stated(font, data).unwrap_or_else(|| font.clone());
    font.source.ufo_version = Some(3);
    keep_anchors(&mut font, SaveFormat::Ufo);
    keep_lists(&mut font, SaveFormat::Ufo);
    if let Some(converted) = ufo_images_as_png(&font, FilesFrom::PerMaster) {
        font = converted;
    }
    let losses = match images {
        Some(images) => export_report_with_images(&font, images),
        None => export_loss_report(&font),
    };
    let paths = export_ufo_paths(&font, masters, destination)?;
    // Everything that can refuse one of them comes before the first is written.
    for path in &paths {
        check_ufo_target(path)?;
    }
    let strikes = ufo_strikes::files(&font).0;
    let mut ufos = Vec::with_capacity(paths.len());
    for (id, path) in masters.iter().zip(paths) {
        let mut one = font.clone();
        let carried = match images {
            Some(images) => {
                let folder = |_: &str| Some(path.clone());
                let to =
                    crate::image_carry::IntoUfo { files: FilesFrom::PerMaster, only: Some(id), folder: &folder, decode: true, in_ufo: images.in_ufo };
                crate::image_carry::into_ufo(&mut one, &to, images.assets)
            }
            None => Default::default(),
        };
        let mut ufo = glyphcraft_io_ufo::ufo::write_one(&one, id)?;
        ufo.extend(strikes.clone());
        for (key, bytes) in carried {
            if let Some(file) = key.rsplit('/').next() {
                ufo.insert(format!("images/{file}"), bytes.to_vec());
            }
        }
        ufos.push((path, id.clone(), ufo));
    }
    let mut places = Places::default();
    for (path, _, ufo) in &ufos {
        places.add(path, ufo)?;
    }
    let mut files = Vec::with_capacity(ufos.len());
    for (path, id, ufo) in ufos {
        let (written, ..) = write_ufo(&path, &ufo)?;
        files.push((path, id, written));
    }
    Ok(Exported { files, losses })
}

/// Where [`export_ufos`] writes each of `masters`.
pub fn export_ufo_paths(font: &Font, masters: &[String], destination: &Path) -> Result<Vec<PathBuf>> {
    let mut taken = Vec::new();
    for id in masters {
        taken.push(glyphcraft_io_ufo::designspace::ufo_file_name(font, font.master(id)?, &taken));
    }
    Ok(taken.iter().map(|name| destination.join(name)).collect())
}

/// The UFO folders the file of `doc` consists of: the UFO it is, or those of its designspace, which
/// are also the ones the file on disk names. Of recovered work whose file could not be read, only those it states: a name
/// the writer would make may be that of another font's UFO.
pub(crate) fn own_ufos(doc: &crate::DocState) -> Vec<PathBuf> {
    let Some(path) = &doc.path else { return Vec::new() };
    match doc.file_format() {
        SourceFormat::Ufo => vec![path.clone()],
        SourceFormat::Designspace => {
            let mut ufos: Vec<PathBuf> = if doc.recovered && doc.stamp.is_none() {
                let dir = path.parent().unwrap_or(Path::new("."));
                let stated = doc.saved.masters.iter().filter_map(|m| glyphcraft_io_ufo::designspace::ufo_of(&doc.saved, m));
                stated.map(|name| dir.join(name)).collect()
            } else {
                designspace_ufos(path, &doc.saved, doc.written_ufos())
            };
            ufos.extend(named_ufos(path));
            ufos
        }
        _ => Vec::new(),
    }
}

/// Refuses to write a UFO to `path` where that is a file or a link to nothing, or a folder that is
/// neither empty nor a UFO, or where writing is not allowed.
fn check_ufo_target(path: &Path) -> Result<()> {
    if glyphcraft_format::output::held_file(path) || (std::fs::symlink_metadata(path).is_ok() && !path.is_dir()) {
        return Err(EngineError::Io(format!("cannot write a UFO to {}: it is a file", path.display())));
    }
    if glyphcraft_format::output::held_dir(path) && !is_file(&path.join("metainfo.plist")) {
        return Err(EngineError::Io(format!("cannot write a UFO to {}: the folder is not empty and not a UFO", path.display())));
    }
    if path.is_dir() && !path.join("metainfo.plist").is_file() && std::fs::read_dir(path).map_err(|e| io_err("read", path, e))?.next().is_some() {
        return Err(EngineError::Io(format!("cannot write a UFO to {}: the folder is not empty and not a UFO", path.display())));
    }
    write_allowed(path)?;
    Ok(glyphcraft_format::output::check_clobber(path)?)
}

/// The files and folders a write made where nothing was, to take back those that stay off the disk
/// ([`glyphcraft_format::output::diverted`]) when it fails. Those on the disk are the
/// [`glyphcraft_format::rollback::atomic`] run's around it.
#[derive(Default)]
pub(crate) struct Created {
    files: Vec<PathBuf>,
    /// Each after the one it is in.
    folders: Vec<PathBuf>,
}

impl Created {
    /// Makes the folder `path` and those above it that are missing.
    pub(crate) fn folder(&mut self, path: &Path) -> Result<()> {
        use glyphcraft_format::output;
        let missing: Vec<&Path> = path.ancestors().take_while(|a| !a.as_os_str().is_empty() && !output::is_dir(a)).collect();
        for folder in missing.into_iter().rev() {
            match output::create_dir(folder) {
                Ok(()) => self.folders.push(folder.to_path_buf()),
                // Another program made it, or it is `new/..`, which is there once `new` is.
                Err(_) if output::is_dir(folder) => {}
                Err(e) => return Err(io_err("create", folder, e)),
            }
        }
        Ok(())
    }

    /// Writes the file `path` atomically.
    pub(crate) fn file(&mut self, path: &Path, bytes: &[u8]) -> Result<()> {
        // Noted first: a write can fail after the file is in place.
        if !glyphcraft_format::output::exists(path) && std::fs::symlink_metadata(path).is_err() {
            self.files.push(path.to_path_buf());
        }
        Ok(glyphcraft_format::write_atomic(path, bytes)?)
    }

    /// Removes the files, then the folders that are empty again. What cannot be removed stays.
    pub(crate) fn remove(self) {
        use glyphcraft_format::output;
        // One on the disk that the run did not put back is another program's by now.
        for file in self.files.iter().filter(|file| output::diverted(file)) {
            let _ = output::remove_file(file);
        }
        for folder in self.folders.iter().rev().filter(|folder| output::diverted(folder)) {
            let _ = output::remove_dir(folder);
        }
    }
}

/// Writes a UFO's files into `path`: only files whose bytes differ, the index files
/// (`contents.plist`, `layercontents.plist`, `metainfo.plist`) last; then removes glyph files,
/// layer index files and standard files the document no longer has. Refuses to write into a
/// folder that is neither empty nor a UFO. Returns how many files it wrote and removed, and the other files that are there.
/// What it wrote before it failed is taken back by the run around it ([`PreparedSave::write`]).
fn write_ufo(path: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<(usize, usize, UfoFiles)> {
    check_ufo_target(path)?;
    // In memory, where no run around it takes anything back: without its metainfo.plist the folder would be refused by
    // the next save. A UFO that was there keeps the new files: its index files may name them already.
    let new = !is_file(&path.join("metainfo.plist"));
    let mut created = Created::default();
    let written = write_ufo_files(path, files, &mut created);
    if new && written.is_err() {
        created.remove();
    }
    written
}

fn write_ufo_files(path: &Path, files: &BTreeMap<String, Vec<u8>>, created: &mut Created) -> Result<(usize, usize, UfoFiles)> {
    created.folder(path)?;
    let mut on_disk = folder_files(path)?;
    let is_index = |rel: &str| rel.ends_with("/contents.plist") || rel == "layercontents.plist" || rel == "metainfo.plist";
    let mut written = 0;
    for index_pass in [false, true] {
        for (rel, bytes) in files.iter().filter(|(rel, _)| is_index(rel) == index_pass) {
            if on_disk.get(rel) == Some(bytes) {
                continue;
            }
            let target = safe_join(path, rel)?;
            if let Some(parent) = target.parent() {
                created.folder(parent)?;
            }
            created.file(&target, bytes)?;
            written += 1;
        }
    }
    const STANDARD: [&str; 5] = ["groups.plist", "kerning.plist", "lib.plist", "features.fea", "layercontents.plist"];
    let stale = |rel: &str| {
        let in_layer = rel.starts_with("glyphs") && rel.split('/').count() == 2;
        let layer_file = rel.ends_with(".glif") || rel.ends_with("/contents.plist") || rel.ends_with("/layerinfo.plist");
        // A strike the document no longer has would otherwise open again.
        let strike = rel.starts_with(ufo_strikes::DIR) && (rel.ends_with(".bdf") || rel.ends_with(".json"));
        in_layer && layer_file || strike || STANDARD.contains(&rel)
    };
    let mut removed = 0;
    for rel in on_disk.keys().filter(|r| stale(r) && !files.contains_key(*r)) {
        let target = safe_join(path, rel)?;
        glyphcraft_format::output::remove_file(&target).map_err(|e| io_err("remove", &target, e))?;
        if !glyphcraft_format::output::dry_run() {
            glyphcraft_format::written::record(path);
        }
        removed += 1;
        // A layer folder left empty goes too.
        if let Some(parent) = target.parent()
            && parent != path
            && std::fs::read_dir(parent).is_ok_and(|mut d| d.next().is_none())
        {
            glyphcraft_format::output::remove_dir(parent).map_err(|e| io_err("remove", parent, e))?;
        }
    }
    on_disk.retain(|rel, _| !stale(rel) && !files.contains_key(rel));
    Ok((written, removed, on_disk))
}

/// A designspace's `filename` relative to its folder. `./` is allowed, and `..`, as designspace
/// files use it for UFOs beside their folder, except while automation roots are in force
/// ([`crate::file_access`]); absolute paths, backslashes and a path that ends in `.` are not.
fn safe_join_relative(dir: &Path, rel: &str) -> Result<PathBuf> {
    let ok = !rel.starts_with('/') && !rel.contains(['\\', ':']) && rel.split('/').all(|p| !p.is_empty()) && rel.rsplit('/').next() != Some(".");
    if !ok {
        return Err(EngineError::Io(format!("refusing to write the UFO `{rel}`: not a relative path")));
    }
    if crate::file_access::current().is_some() && rel.split('/').any(|p| p == "..") {
        return Err(EngineError::Io(format!(
            "refusing to write the UFO `{rel}`: a source above the designspace's folder is not written while automation file access is confined"
        )));
    }
    Ok(dir.join(rel))
}

/// `root/rel`, refusing a relative path that would leave `root`, and one outside the automation
/// write root.
fn safe_join(root: &Path, rel: &str) -> Result<PathBuf> {
    let ok = !rel.is_empty()
        && !rel.starts_with('/')
        && rel.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains('\\'));
    if !ok {
        return Err(EngineError::Io(format!("refusing to write `{rel}` outside the package")));
    }
    let target = root.join(rel);
    write_allowed(&target)?;
    Ok(target)
}

/// May `path` be written while automation roots are in force (a link inside a package can lead
/// out of the write root)? Always, without them.
fn write_allowed(path: &Path) -> Result<()> {
    crate::file_access::check_write(path).map_err(|e| EngineError::Io(format!("refusing to write {}: {e}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_formats_are_named_by_extensions_in_any_case() {
        assert_eq!(SaveFormat::of_path(Path::new("dir/Font.UFO")), Some(SaveFormat::Ufo));
        assert_eq!(SaveFormat::of_path(Path::new("Font.Glyphs")), Some(SaveFormat::Glyphs));
        assert_eq!(SaveFormat::of_path(Path::new("Font.designspace")), Some(SaveFormat::Designspace));
        assert_eq!(SaveFormat::of_path(Path::new("Font.otf")), None);
        assert_eq!(SaveFormat::of_path(Path::new("Font")), None);
    }

    #[test]
    fn native_files_are_told_from_glyphs_files() {
        assert!(is_native("{\n  \"format\": \"glyphcraft\",\n  \"version\": 2"));
        assert!(!is_native("{\n.appVersion = \"3343\";\n.formatVersion = 3;"));
        assert!(!is_native("{\n\"Some Key\" = \"glyphcraft\";"));
    }

    #[test]
    fn designspace_documents_are_recognised() {
        assert!(is_designspace("<?xml version='1.0' encoding='UTF-8'?>\n<!-- c -->\n<designspace format=\"5.0\">"));
        assert!(is_designspace("<designspace>"));
        assert!(!is_designspace("<?xml version='1.0'?>\n<plist version=\"1.0\">"));
        assert!(!is_designspace("<designspacex>"));
        assert!(!is_designspace("<?xml never closed"));
    }

    #[test]
    fn svg_fonts_open_as_documents() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-svg-font-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Test.svg");
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg"><defs><font id="Test" horiz-adv-x="500"><font-face font-family="Test" units-per-em="1000"/><glyph glyph-name="A" unicode="A" d="M0 0L500 0L250 700Z"/></font></defs></svg>"#;
        std::fs::write(&path, svg).unwrap();
        let (font, _) = open(&path, None).unwrap();
        assert!(font.glyphs.iter().any(|g| g.name == "A"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The list of glyphs is cut, and the entry then says how many there are.
    #[test]
    fn a_loss_in_very_many_glyphs_says_in_how_many() {
        let lost = |glyphs: usize| {
            let mut lost = Lost::default();
            for i in 0..glyphs {
                let name = format!("g{i}");
                lost.add(1, Some(&name));
                lost.add(1, Some(&name));
            }
            lost.entry("glyphs", "keys")
        };
        let entry = lost(MAX_LOSS_GLYPHS);
        assert_eq!((entry["glyphs"].as_array().unwrap().len(), entry.get("glyphCount")), (MAX_LOSS_GLYPHS, None));
        let entry = lost(3000);
        assert_eq!(
            (entry["glyphs"].as_array().unwrap().len(), &entry["glyphCount"], &entry["entries"]),
            (MAX_LOSS_GLYPHS, &json!(3000), &json!(6000))
        );
    }

    /// A link inside a folder is not followed, whether it leads to a folder or a file, so a
    /// package cannot make a read reach outside it.
    #[cfg(unix)]
    #[test]
    fn folder_links_are_not_followed() {
        let base = std::env::temp_dir().join(format!("glyphcraft-read-folder-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("pkg")).unwrap();
        std::fs::create_dir_all(base.join("outside/glyphs")).unwrap();
        std::fs::write(base.join("pkg/metainfo.plist"), "in").unwrap();
        std::fs::write(base.join("outside/glyphs/a.glif"), "out").unwrap();
        std::fs::write(base.join("outside/secret"), "out").unwrap();
        std::os::unix::fs::symlink(base.join("outside/glyphs"), base.join("pkg/glyphs")).unwrap();
        std::os::unix::fs::symlink(base.join("outside/secret"), base.join("pkg/secret")).unwrap();
        let files = read_folder(&base.join("pkg")).unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["metainfo.plist"]);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Checking the references of a named pipe returns at once: opening it would wait for a
    /// writer.
    #[cfg(unix)]
    #[test]
    fn a_named_pipe_refers_to_nothing() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-references-fifo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("Font.designspace");
        assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
        let mut seen = Vec::new();
        check_references(&fifo, &mut |p| {
            seen.push(p.to_path_buf());
            Ok(())
        })
        .unwrap();
        assert!(seen.is_empty(), "{seen:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A UFO that fails halfway leaves what was there before it, new or not, and nothing else.
    #[test]
    fn a_new_ufo_that_cannot_be_written_whole_is_taken_back() {
        let base = std::env::temp_dir().join(format!("glyphcraft-half-ufo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("empty.ufo")).unwrap();
        std::fs::create_dir_all(base.join("old.ufo")).unwrap();
        std::fs::write(base.join("old.ufo/metainfo.plist"), "old").unwrap();
        std::fs::write(base.join("beside.txt"), "mine").unwrap();
        let whole: BTreeMap<String, Vec<u8>> =
            ["data/note", "glyphs/a.glif", "glyphs/contents.plist", "metainfo.plist"].map(|name| (name.to_string(), b"new".to_vec())).into();
        // No file system here takes a name this long; it comes after the other files and before the index files.
        let mut broken = whole.clone();
        broken.insert(format!("images/{}", "x".repeat(300)), b"new".to_vec());
        let save = |ufo: &Path| crate::cmd::file_io::save_together(false, || write_ufo(ufo, &broken)).map_err(|failed| assert!(failed.undone));

        for (name, stays) in [("new/deeper/one.ufo", "new"), ("empty.ufo", "empty.ufo/glyphs"), ("via/../two.ufo", "via")] {
            assert!(save(&base.join(name)).is_err(), "{name}");
            assert!(!base.join(stays).exists(), "{name}: {stays} is still there");
            assert!(!base.join("two.ufo").exists());
        }
        assert!(base.join("empty.ufo").is_dir(), "a folder the write did not make stays");
        assert_eq!(std::fs::read(base.join("beside.txt")).unwrap(), b"mine");
        for name in ["new/deeper/one.ufo", "empty.ufo"] {
            let (written, removed, left) = write_ufo(&base.join(name), &whole).unwrap();
            assert_eq!((written, removed, left.len()), (4, 0, 0), "{name}: the next try works");
        }

        std::fs::create_dir_all(base.join("old.ufo/glyphs")).unwrap();
        std::fs::write(base.join("old.ufo/glyphs/a.glif"), "old").unwrap();
        assert!(save(&base.join("old.ufo")).is_err());
        assert_eq!(std::fs::read(base.join("old.ufo/metainfo.plist")).unwrap(), b"old");
        assert_eq!(std::fs::read(base.join("old.ufo/glyphs/a.glif")).unwrap(), b"old");
        assert!(!base.join("old.ufo/data").exists() && !base.join("old.ufo/glyphs/contents.plist").exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn package_paths_cannot_escape() {
        let root = Path::new("/tmp/pkg");
        assert!(safe_join(root, "glyphs/A_.glyph").is_ok());
        for bad in ["", "/etc/passwd", "../x", "glyphs/../../x", "a//b", "a\\b", "./x"] {
            assert!(safe_join(root, bad).is_err(), "{bad}");
        }
    }
}
