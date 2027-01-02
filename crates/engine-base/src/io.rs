//! Documents on disk: recognising a source, reading it, writing it back. A file or folder held by
//! [`glyphcraft_format::output`] is read from and written to memory instead; in the browser the
//! session holds `/`, so every absolute path is in that memory store (`files.put`, `files.get`).
//!
//! A source is recognised by its content, never by its file name: a folder with `metainfo.plist`
//! is a UFO and one with `fontinfo.plist` a `.glyphspackage`, a file that starts with an sfnt,
//! collection, WOFF or WOFF2 signature is a compiled font, a JSON file whose `format` is
//! `glyphcraft` is a native file, a folder with a [`FOLDER_MAIN`] a native font as a folder, XML whose root is `<designspace>` a designspace (opened with the
//! UFOs it names, relative to its folder), a ZIP archive a UFOZ, a bitmap font file (BDF, PCF,
//! Windows FNT or FON, TeX PK or GF, a Mac bitmap font, or a `.pcf.gz` or `.bdf.gz`) a
//! bitmap-only font (module `bitmap_font`), and other text that starts with `{` is a `.glyphs`
//! file. Every read is bounded ([`MAX_PACKAGE_FILES`],
//! [`glyphcraft_format::MAX_BYTES`] in all) and follows no symlinked folders, so a hostile folder
//! can neither exhaust memory nor loop.

pub mod bitmap_font;
pub mod ufo_strikes;

pub use bitmap_font::UNITS_PER_EM as BITMAP_FONT_UNITS_PER_EM;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use glyphcraft_format::folder;
use glyphcraft_geom::parallel::{Failure, map};
use glyphcraft_io_ufo::ufo::FilesFrom;
use glyphcraft_model::fc_keys::CONTOUR_NAME;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Family, FileStore, Font, Shape, SourceFormat, nib};
use serde_json::{Value, json};

use crate::cmd::file_io::resolved;
use crate::cmd::stroke::{CAP_AXIS_KEY, MASK_MODE_KEY};
use crate::{EngineError, Result, folder_save};

/// Most files read from one package.
pub const MAX_PACKAGE_FILES: usize = 1 << 20;

/// The file that makes a folder a native font.
pub const FOLDER_MAIN: &str = folder::MAIN;

/// The files that make a folder a font.
const MAINS: [&str; 4] = [FOLDER_MAIN, "metainfo.plist", "fontinfo.plist", "font.props"];

/// The formats a document can be saved in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveFormat {
    /// A native font as a folder ([`glyphcraft_format::folder`]).
    Folder,
    /// A native font as a single file.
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
            SaveFormat::Folder => "glyphcraftfolder",
            SaveFormat::Native => "glyphcraft",
            SaveFormat::Glyphs => "glyphs",
            SaveFormat::GlyphsPackage => "glyphspackage",
            SaveFormat::Ufo => "ufo",
            SaveFormat::Ufoz => "ufoz",
            SaveFormat::Designspace => "designspace",
        }
    }

    /// The ending of its files and folders.
    pub fn extension(self) -> &'static str {
        if self == SaveFormat::Folder { SaveFormat::Native.name() } else { self.name() }
    }

    /// Whether it is GlyphCraft's own, as a single file or as a folder.
    pub fn is_native(self) -> bool {
        matches!(self, SaveFormat::Folder | SaveFormat::Native)
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "glyphcraftfolder" => Some(SaveFormat::Folder),
            "glyphcraft" => Some(SaveFormat::Native),
            "glyphs" => Some(SaveFormat::Glyphs),
            "glyphspackage" => Some(SaveFormat::GlyphsPackage),
            "ufo" => Some(SaveFormat::Ufo),
            "ufoz" => Some(SaveFormat::Ufoz),
            "designspace" => Some(SaveFormat::Designspace),
            _ => None,
        }
    }

    /// The format a path's extension names, in any case: a name typed as `Font.UFO` is a UFO. Of the two native ones, which
    /// share theirs, it is the one of a folder where a folder is.
    pub fn of_path(path: &Path) -> Option<Self> {
        let format = Self::parse(&path.extension()?.to_str()?.to_ascii_lowercase()).filter(|format| *format != SaveFormat::Folder)?;
        Some(if format == SaveFormat::Native && is_folder(path) { SaveFormat::Folder } else { format })
    }

    /// [`SaveFormat::of_path`] for a font whose file has the format `own`: where nothing is yet, a native font keeps its form.
    pub fn named(path: &Path, own: SourceFormat) -> Option<Self> {
        let format = Self::of_path(path)?;
        let keeps = format == SaveFormat::Native && own == SourceFormat::NativeFolder && !glyphcraft_format::output::exists(path);
        Some(if keeps { SaveFormat::Folder } else { format })
    }

    /// The format Save As starts with for `doc`: its own, and a folder for a font without a file.
    pub fn first_for(doc: &crate::DocState) -> Self {
        let own = Self::of_source(doc.file_format()).filter(|own| *own != SaveFormat::Native || doc.path.is_some());
        own.unwrap_or_else(Self::for_new)
    }

    /// The native format for a font without a file: a folder. The browser has no folders.
    pub fn for_new() -> Self {
        if cfg!(target_arch = "wasm32") { SaveFormat::Native } else { SaveFormat::Folder }
    }

    /// The file whose folder the relative image paths of a font at `path` start from: for a font that is a folder itself, the
    /// folder, so that its images go where it goes.
    pub fn image_base(self, path: &Path) -> PathBuf {
        if self == SaveFormat::Folder { path.join(FOLDER_MAIN) } else { path.to_path_buf() }
    }

    /// The format a document read from `source` is saved in by default.
    pub fn of_source(source: SourceFormat) -> Option<Self> {
        match source {
            SourceFormat::Native => Some(SaveFormat::Native),
            SourceFormat::NativeFolder => Some(SaveFormat::Folder),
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
        use SaveFormat::*;
        let all = [Folder, Native, Glyphs, GlyphsPackage, Ufo, Ufoz, Designspace];
        // The browser has no folders.
        let there = all.into_iter().filter(|format| *format != Folder || cfg!(not(target_arch = "wasm32")));
        std::iter::once(first).chain(there.filter(|format| *format != first)).collect()
    }

    /// What Save As calls the format.
    pub fn label(self) -> &'static str {
        match self {
            SaveFormat::Folder => "GlyphCraft",
            SaveFormat::Native => "GlyphCraft, Single File",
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
            SaveFormat::Folder => SourceFormat::NativeFolder,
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
            SaveFormat::Folder | SaveFormat::Native => &[Family::Native],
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

pub(crate) fn io_err(what: &str, path: &Path, e: std::io::Error) -> EngineError {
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
    pub fn same_but_date(&self, other: &Stamp, slack: std::time::Duration) -> bool {
        let near = match (self.modified, other.modified) {
            (Some(a), Some(b)) => a.duration_since(b).or_else(|_| b.duration_since(a)).is_ok_and(|apart| apart <= slack),
            (a, b) => a == b,
        };
        near && self.files == other.files && self.bytes == other.bytes
    }

    /// When the last of its files was written.
    pub fn modified(&self) -> Option<SystemTime> {
        self.modified
    }

    /// Whether something in it was written after everything in `other`.
    pub fn newer_than(&self, other: &Stamp) -> bool {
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
pub fn stamp_with(path: &Path, font: &Font, format: SourceFormat, written: &[String]) -> Option<Stamp> {
    stamp_files(&stamped_files(path, font, format, written))
}

/// The stamp of the font or source at `path` as it is now, for one that is read only afterwards: for a designspace also
/// of the UFOs it names.
#[cfg(not(target_arch = "wasm32"))]
pub fn stamp_unread(path: &Path) -> Option<Stamp> {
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
pub fn stamp_whole(files: &[PathBuf]) -> std::io::Result<Stamp> {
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
pub fn designspace_ufos(path: &Path, font: &Font, written: &[String]) -> Vec<PathBuf> {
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
    let look = if std::fs::metadata(path.join(FOLDER_MAIN)).is_ok_and(|main| main.is_file()) { FONT } else { EVERYTHING };
    let mut stack = vec![path.to_path_buf()];
    let root = path;
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let (path, m) = match entry.and_then(|entry| Ok((entry.path(), std::fs::symlink_metadata(entry.path())?))) {
                Ok(found) => found,
                Err(e) => {
                    unreadable(e)?;
                    continue;
                }
            };
            let of_font = |look: fn(&str) -> bool| relative(root, &path).is_none_or(|rel| look(&rel));
            if m.is_dir() {
                if of_font(look.folder) {
                    stack.push(path);
                }
            } else if m.is_file() && of_font(look.file) {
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
pub fn is_file(path: &Path) -> bool {
    glyphcraft_format::output::held_file(path) || path.is_file()
}

/// Whether `path` is a folder, on disk or in the memory store.
pub fn is_folder(path: &Path) -> bool {
    glyphcraft_format::output::held_dir(path) || path.is_dir()
}

/// Every regular file in a folder, by path relative to it with `/`. Symlinks are not followed. A
/// folder in the memory store is read from there.
pub fn read_folder(root: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    read_folder_of(root, EVERYTHING)
}

/// What a look into a folder takes, by paths relative to it with `/`: which files, and the files of which folders in it.
#[derive(Clone, Copy)]
pub(crate) struct Look {
    file: fn(&str) -> bool,
    folder: fn(&str) -> bool,
}

pub(crate) const EVERYTHING: Look = Look { file: |_| true, folder: |_| true };
/// What a native font that is a folder is read from. Whatever else a person keeps there, such as `.git`, is no part of it.
pub(crate) const FONT: Look = Look { file: folder::reads, folder: folder::reads_in };

/// `path` in the folder `root`, with `/`; `None` when that is no text.
fn relative(root: &Path, path: &Path) -> Option<String> {
    Some(path.strip_prefix(root).ok()?.to_str()?.replace('\\', "/"))
}

/// [`read_folder`] of the files `look` takes.
pub(crate) fn read_folder_of(root: &Path, look: Look) -> Result<BTreeMap<String, Vec<u8>>> {
    if glyphcraft_format::output::held_dir(root) {
        let mut files = glyphcraft_format::output::held_under(root);
        files.retain(|path, _| (look.file)(path));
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
            let rel = relative(root, &path);
            // A name that is no text is one of no font of ours, and stops the others.
            let taken = |look: fn(&str) -> bool| rel.as_deref().map_or_else(|| look("\u{fffd}"), look);
            if !taken(look.file) && !taken(look.folder) {
                continue;
            }
            let meta = std::fs::symlink_metadata(&path).map_err(|e| read_err("read", &path, e))?;
            if meta.is_dir() {
                if taken(look.folder) {
                    stack.push(path);
                }
                continue;
            }
            if !taken(look.file) {
                continue;
            }
            // What a killed save left half-written is no part of the font.
            if !meta.is_file() || entry.file_name().to_str().is_some_and(glyphcraft_format::is_partial_name) {
                continue;
            }
            if found.len() >= MAX_PACKAGE_FILES {
                return Err(EngineError::Input(format!("{} holds more than {MAX_PACKAGE_FILES} files", root.display())));
            }
            listed = listed.saturating_add(meta.len());
            if listed > glyphcraft_format::MAX_BYTES as u64 {
                return Err(glyphcraft_format::FormatError::TooLarge(usize::try_from(listed).unwrap_or(usize::MAX)).into());
            }
            let rel = rel.ok_or_else(|| EngineError::Input(format!("{}: a file name is not UTF-8", path.display())))?;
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
/// native for every native file, also one that holds a font first read from a compiled one. What the reader left out or
/// replaced goes to `warnings`: the file that is written lacks it.
pub fn open_with_format(path: &Path, face: Option<u32>, warnings: &mut Vec<String>) -> Result<(Font, SourceFormat)> {
    let mut native = false;
    let (font, read) = open_source(path, face, &mut native)?;
    warnings.extend(read);
    let format = if native { native_format(path) } else { font.source.format };
    Ok((font, format))
}

/// The format of the native font at `path`: a folder or a single file.
pub fn native_format(path: &Path) -> SourceFormat {
    if is_folder(path) { SourceFormat::NativeFolder } else { SourceFormat::Native }
}

/// The font `path` is of: the folder, when `path` is the main file in a native font that is one.
pub fn font_path(path: PathBuf) -> PathBuf {
    let main = path.file_name().is_some_and(|name| name.eq_ignore_ascii_case(FOLDER_MAIN)) && is_file(&path);
    let folder = main.then(|| glyphcraft_format::output::absolute(&path).ok()?.parent().map(Path::to_path_buf)).flatten();
    folder.filter(|folder| is_font_folder(folder)).unwrap_or(path)
}

/// The first bytes of the file `path`; none when it cannot be read.
fn head(path: &Path) -> Vec<u8> {
    const HEAD: usize = 4096;
    if let Some(mut bytes) = glyphcraft_format::output::held(path) {
        bytes.truncate(HEAD);
        return bytes;
    }
    let mut bytes = Vec::new();
    match crate::file_access::open(path).and_then(|file| file.take(HEAD as u64).read_to_end(&mut bytes)) {
        Ok(_) => bytes,
        Err(_) => Vec::new(),
    }
}

/// Whether the folder `path` is a native font, also one whose main file is damaged. One that holds a single-file font by the
/// name of the main file is none.
pub fn is_font_folder(path: &Path) -> bool {
    let main = path.join(FOLDER_MAIN);
    if !is_file(&main) {
        return false;
    }
    let head = head(&main);
    folder::is_main(&head) || !folder::is_single(&head)
}

/// Whether the folder `path` is a font of any format that is a folder.
pub fn is_source_folder(path: &Path) -> bool {
    MAINS.iter().any(|main| is_file(&path.join(main)))
}

/// [`SaveFormat::image_base`] of the font that is at `path`.
pub fn image_base(path: &Path) -> PathBuf {
    if is_font_folder(path) { path.join(FOLDER_MAIN) } else { path.to_path_buf() }
}

/// The version of the native font at `path`, where that is newer than this build knows.
pub fn newer_version_at(path: &Path) -> Option<u32> {
    let main = path.join(FOLDER_MAIN);
    glyphcraft_format::newer_version(&read_file(if is_file(&main) { &main } else { path }).ok()?)
}

/// Adds to `reply`, the answer of a command that wrote a source, what its reader left out (`warnings`, before those that
/// are there) and what the written format cannot hold (`losses`).
pub fn report_source(reply: &mut Value, mut read: Vec<String>, losses: Vec<Value>) {
    let Value::Object(map) = reply else { return };
    if !read.is_empty() {
        let own = map.remove("warnings").and_then(|w| w.as_array().cloned()).unwrap_or_default();
        read.dedup();
        let all: Vec<Value> = read.into_iter().map(Value::String).chain(own).collect();
        map.insert("warnings".into(), Value::Array(all));
    }
    if !losses.is_empty() {
        map.insert("losses".into(), Value::Array(losses));
    }
}

/// The format of the file a font was read from: the native one when `native` (a native file can
/// hold a font read from another format or a compiled one), else the font's own source format.
/// Refuses a file whose extension names another format than its content.
#[cfg(not(target_arch = "wasm32"))]
pub fn file_format_of(path: &Path, font: &Font, native: bool) -> Result<SourceFormat> {
    let format = if native { native_format(path) } else { font.source.format };
    if let (Some(named), Some(read)) = (SaveFormat::of_path(path), SaveFormat::of_source(format))
        && named != read
    {
        return Err(EngineError::Input(format!("{} is named as a {} file but holds {}", path.display(), named.name(), read.name())));
    }
    Ok(format)
}

/// [`open`], which sets `native` when the file is a native one, whatever its name and whatever
/// format its font was first read from ([`Font::source`]).
pub fn open_source(path: &Path, face: Option<u32>, native: &mut bool) -> Result<(Font, Vec<String>)> {
    open_source_reporting(path, face, native, &mut None, None)
}

/// [`open_source`], which also sets `metrics_from` to the name of the AFM or PFM file beside a
/// Type 1 font whose kerning was read into it.
pub fn open_source_reporting(
    path: &Path,
    face: Option<u32>,
    native: &mut bool,
    metrics_from: &mut Option<String>,
    newer: Option<&mut Option<u32>>,
) -> Result<(Font, Vec<String>)> {
    // Whatever stops a source from being read is an input error, whichever reader says it.
    let (mut font, mut warnings) = read_source(path, face, native, metrics_from, newer).map_err(EngineError::reading)?;
    crate::kept_pages::read_in(&mut font, &mut warnings);
    font.crops_to_masks();
    Ok((font, warnings))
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
        if is_font_folder(path) {
            *native = true;
            return folder_font(&read_folder_of(path, FONT)?, newer.take());
        }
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
    let whole = font_path(path.to_path_buf());
    if whole != path {
        return read_source(&whole, face, native, metrics_from, newer);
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
            if let Some(read) = d.layout.take() {
                crate::preview_shapers::keep_opened(&mut d.font, sfnt, face, read);
            }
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
    if folder::is_native(body) {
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
pub fn turn_truetype_contours(font: &mut Font) {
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
    Ok(noted_version(glyphcraft_format::load_any_version(bytes)?, newer))
}

/// [`open_native`] for the `files` of a native font that is a folder.
fn folder_font(files: &folder::Files, newer: Option<&mut Option<u32>>) -> Result<(Font, Vec<String>)> {
    let read = folder::read(files, newer.is_some())?;
    Ok(match newer {
        Some(newer) => noted_version(read, newer),
        None => (read.0, read.1),
    })
}

/// Puts the version of a font that a newer build wrote in `newer`, with a warning.
fn noted_version((font, mut warnings, version): (Font, Vec<String>, Option<u32>), newer: &mut Option<u32>) -> (Font, Vec<String>) {
    if let Some(version) = version {
        warnings.insert(0, format!("{}; it is view-only: Save As writes another file", newer_than_this(version)));
    }
    *newer = version;
    (font, warnings)
}

/// What a newer native file is told as, naming both versions.
pub fn newer_than_this(version: u32) -> String {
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
pub fn losses(font: &Font, targets: &[Family]) -> Vec<Value> {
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
    // What an image remembers of its file is no loss: it is there again with the next look at the links.
    let placed = |e: &glyphcraft_model::ExtraEntry| own(e) || native(e, &[crate::links::LINKED]);
    let drawn = |e: &glyphcraft_model::ExtraEntry| native(e, &[CAP_AXIS_KEY, MASK_MODE_KEY, nib::ANGLE_KEY, nib::TIP_KEY]);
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
            l.info.image.iter().for_each(|i| count(&i.extra, &placed));
            let background = l.info.background.as_ref();
            if let Some(b) = background {
                count(&b.extra, &own);
                b.guides.iter().for_each(|g| count(&g.extra, &own));
                b.annotations.iter().for_each(|a| count(&a.extra, &own));
                b.image.iter().for_each(|i| count(&i.extra, &placed));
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
                    Shape::Image(i) => count(&i.extra, &|e| native(e, &[crate::links::LINKED])),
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
pub fn side_files(files: &FileStore, format: SourceFormat) -> Value {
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
pub struct ParkedFiles {
    /// The format whose writer knows the files' paths.
    format: SourceFormat,
    files: Arc<FileStore>,
}

impl ParkedFiles {
    pub fn loss(&self) -> Value {
        side_files(&self.files, self.format)
    }

    /// Whether a document whose font is of `format` has no place for the files.
    pub fn left_out_of(&self, format: SourceFormat) -> bool {
        glyphcraft_model::is_ufo_family(self.format) != glyphcraft_model::is_ufo_family(format)
    }
}

/// Puts the files `font` holds beside its source where a save in `format` looks for them. Those of
/// the other format family (a package's in a UFO, a UFO's in a `.glyphs` file or a package) are
/// taken out, and `parked` ones `format` takes are put back when the font has none; a UFO's move
/// to where a designspace keeps them, and back. Returns what is left out, as losses, and the files
/// taken out, to park. The caller then makes `font` one of `format`.
pub fn place_files(font: &mut Font, format: SaveFormat, parked: Option<&ParkedFiles>) -> (Vec<Value>, Option<ParkedFiles>) {
    let from = font.source.format;
    let to = if format.is_native() { from } else { format.source() };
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
pub fn keep_advances(font: &mut Font, format: SaveFormat) -> bool {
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

/// Keeps the anchors composites get from their components when a document of another format becomes a UFO or a
/// designspace, which pass them on only where their filter list says so ([`glyphcraft_compile::keep_passed_anchors`]).
/// The caller then makes `font` one of `format`. Whether anything changed.
pub fn keep_anchors(font: &mut Font, format: SaveFormat) -> bool {
    !format.is_native() && glyphcraft_compile::keep_passed_anchors(font, format.is_ufo())
}

/// Keeps what each master's lists of several parts say (the code pages, the selection bits, the name records) when a
/// document of another format becomes a UFO or a designspace, where a master's list takes the place of the font's, or the
/// other way round, where they add up ([`glyphcraft_model::master_lists`]). The caller then makes `font` one of `format`.
/// Whether anything changed.
pub fn keep_lists(font: &mut Font, format: SaveFormat) -> bool {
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

/// States the heights that the masters leave out when a UFO or a designspace becomes a `.glyphs` file or package or the other
/// way round, and the font's em is not 1000 units: the formats mean different values then. The caller then makes `font` one of
/// `format`. Whether anything was stated.
pub fn keep_heights(font: &mut Font, format: SaveFormat) -> bool {
    use glyphcraft_model::is_ufo_family;
    let changes = !format.is_native() && is_ufo_family(font.source.format) != is_ufo_family(format.source());
    changes && font.units_per_em != 1000 && font.state_left_out_heights(false)
}

/// `font` with its files where a save in `format` looks for them ([`place_files`]) and its
/// advances, heights, the anchors of its composites and its masters' lists kept ([`keep_advances`],
/// [`keep_heights`], [`keep_anchors`], [`keep_lists`]), and the losses of that; `None` when nothing changes.
fn placed(font: &Font, format: SaveFormat) -> Option<(Font, Vec<Value>)> {
    if format.is_native() || font.source.format == format.source() {
        return None;
    }
    let mut font = font.clone();
    let anchors = keep_anchors(&mut font, format);
    let lists = keep_lists(&mut font, format);
    let heights = keep_heights(&mut font, format);
    if !keep_advances(&mut font, format) && !heights && !anchors && !lists && font.files.is_empty() {
        return None;
    }
    let (losses, _) = place_files(&mut font, format, None);
    Some((font, losses))
}

/// Layers a UFO has no place for: the other layers of masters stored as a layer of another UFO, and
/// in a UFO 2 every layer but the masters' own.
pub fn ufo_layer_losses(font: &Font, designspace: bool) -> Option<Value> {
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
pub fn ufo_info_losses(font: &Font, files: FilesFrom) -> Option<Value> {
    let designspace = files == FilesFrom::Designspace;
    let items = if designspace { glyphcraft_io_ufo::designspace::info_losses(font) } else { glyphcraft_io_ufo::ufo::info_losses_for(font, files) };
    let family = if font.source.format == SourceFormat::Glyphs { "glyphs" } else { "glyphcraft" };
    let what = if designspace { "what a designspace can't hold" } else { "what a UFO can't hold" };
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
pub fn version_loss(from: u32, to: u32, items: Vec<String>) -> Option<Value> {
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
pub fn read_back_losses(font: &Font) -> Result<Vec<String>> {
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
pub fn ufo_images_as_png(font: &Font, files: FilesFrom) -> Option<Font> {
    let convert = |bytes: &[u8]| -> Option<Vec<u8>> {
        let image = glyphcraft_imagery::decode_rgba(bytes, glyphcraft_imagery::MAX_PIXELS).ok()?;
        glyphcraft_imagery::to_png(&image).ok()
    };
    let mut out = glyphcraft_io_ufo::images::to_png(font, files, &convert)?;
    remember_converted(font, files, &mut out);
    Some(out)
}

/// Gives the images of `to`, which is `from` with other files for some, the records of those files.
fn remember_converted(from: &Font, files: FilesFrom, to: &mut Font) {
    use crate::image_carry::Converted;
    use crate::links::Linked;
    use glyphcraft_io_ufo::images::stored_key;
    // By the paths of the two files.
    let mut known: HashMap<(String, String), Converted> = HashMap::new();
    for i in 0..from.glyphs.len() {
        let (Some(was), Some(now)) = (from.glyphs.as_arcs().get(i), to.glyphs.as_arcs().get(i)) else { return };
        if Arc::ptr_eq(was, now) {
            continue;
        }
        let mut changed: Vec<Option<Converted>> = Vec::new();
        for (was, now) in was.layers.iter().zip(&now.layers) {
            for (old, new) in crate::assets::images_of(was).into_iter().zip(crate::assets::images_of(now)) {
                let (Some(path), Some(path_now)) = (&old.path, &new.path) else {
                    changed.push(None);
                    continue;
                };
                let keys = (path != path_now && Linked::of(old).is_some())
                    .then(|| stored_key(from, files, &was.master, path).zip(stored_key(to, files, &now.master, path_now)))
                    .flatten();
                changed.push(keys.and_then(|keys| {
                    if !known.contains_key(&keys) {
                        let (old, new) = (from.files.0.get(&keys.0)?, to.files.0.get(&keys.1)?);
                        known.insert(keys.clone(), Converted::new(old, new));
                    }
                    known.get(&keys).cloned()
                }));
            }
        }
        if changed.iter().all(Option::is_none) {
            continue;
        }
        let Some(mut glyph) = to.glyphs.get_mut_at(i) else { continue };
        for (image, converted) in glyph.layers.iter_mut().flat_map(crate::assets::images_mut).zip(changed) {
            if let Some(converted) = converted {
                converted.take_over(image);
            }
        }
    }
}

/// The result of a save.
pub struct Saved {
    pub bytes: usize,
    pub files_written: usize,
    pub files_removed: usize,
    pub losses: Vec<Value>,
    /// What stays in the folders it wrote to.
    pub left: LeftFiles,
}

/// The files a save found in the folders it wrote to and neither wrote nor removed: by UFO (`""` for a single UFO or a
/// package), then by path in it.
#[derive(Clone, Debug, Default)]
pub struct LeftFiles(pub BTreeMap<String, UfoFiles>);

impl LeftFiles {
    fn of(files: UfoFiles) -> Self {
        LeftFiles([(String::new(), files)].into())
    }

    /// Whether `bytes` are the file `path` of `ufo`.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn holds(&self, ufo: &str, path: &str, bytes: &[u8]) -> bool {
        self.0.get(ufo).and_then(|files| files.get(path)).is_some_and(|held| held == bytes)
    }

    /// Keeps the files `keep` answers yes to: it gets the UFO, the path in it and the contents.
    pub fn retain(&mut self, keep: impl Fn(&str, &str, &[u8]) -> bool) {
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
pub fn ufo_images_as_png_by_header(font: &Font, files: FilesFrom) -> Option<Font> {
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
    let (font, dropped) = as_saved(font, format);
    let mut losses = loss_report(&font, format);
    losses.extend(dropped);
    losses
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
    let mut losses = if format.is_native() { Vec::new() } else { losses(font, format.families()) };
    if format.is_ufo() {
        losses.extend(ufo_layer_losses(font, format == SaveFormat::Designspace));
    }
    if !format.is_native() {
        losses.extend(kept_stroke_loss(font));
    }
    losses
}

/// Scaled components drawn as outlines whose strokes follow only a share of the scale: the share is saved, but other
/// programs scale the components as a whole.
fn kept_stroke_loss(font: &Font) -> Option<Value> {
    let components = font.glyphs.iter().flat_map(|g| &g.layers).flat_map(|l| &l.shapes);
    let entries = components.filter(|s| matches!(s, Shape::Component(c) if glyphcraft_model::kept_outline::is_kept(font, c))).count();
    let what = "scaled components whose strokes other programs scale with them";
    (entries > 0).then(|| json!({ "family": "glyphcraft", "entries": entries, "what": what }))
}

/// The files already in the folder `path`; none when a dry run has not created it.
pub(crate) fn folder_files(path: &Path, look: Look) -> Result<BTreeMap<String, Vec<u8>>> {
    // The callers write there next, and were allowed to.
    if is_folder(path) { crate::file_access::unguarded(|| read_folder_of(path, look)) } else { Ok(BTreeMap::new()) }
}

/// Which files and UFOs that are already there a designspace save may replace. The other formats
/// write one file or folder, which the caller names.
pub enum Replace<'a> {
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
pub enum Place {
    /// Where the path leads ([`resolved`]).
    At(PathBuf),
    /// The device and number of the folder there, for one reached through two mounts.
    #[cfg_attr(not(unix), allow(dead_code))]
    Node(u64, u64),
    /// A name nothing has yet, in lower case, where the file system usually takes upper and lower case for the same.
    Folded(String),
}

/// Every [`Place`] of `path`: two paths that share one lead to the same file or folder.
pub fn places(path: &Path) -> Vec<Place> {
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

/// The files of one UFO, by path relative to it.
pub type UfoFiles = BTreeMap<String, Vec<u8>>;

/// The places a save of several UFOs writes, with the files each gets (`None` for the .designspace).
#[derive(Default)]
pub struct Places<'a>(pub BTreeMap<Place, (PathBuf, Option<&'a UfoFiles>)>);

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

    fn has(&self, path: &Path) -> bool {
        places(path).iter().any(|place| self.0.contains_key(place))
    }

    fn note(&mut self, path: &Path, files: Option<&'a UfoFiles>) {
        for place in places(path) {
            self.0.entry(place).or_insert_with(|| (path.to_path_buf(), files));
        }
    }

    /// [`Places::check`], then [`Places::note`].
    pub fn add(&mut self, path: &Path, files: &'a UfoFiles) -> Result<()> {
        self.check(path, files)?;
        self.note(path, Some(files));
        Ok(())
    }
}

/// What a save writes, made by [`prepare_save`] before anything is written.
pub struct PreparedSave {
    body: Body,
    losses: Vec<Value>,
}

pub enum Body {
    /// A `.glyphcraft` file, made as it is written.
    Native(Box<Font>),
    /// The files of a native font that is a folder.
    Folder(folder::Files),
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
pub fn prepare_save(font: &Font, data: &GlyphData, path: &Path, format: SaveFormat) -> Result<PreparedSave> {
    let own = crate::linked::unlinked(font);
    let (moved, dropped) = placed(&own, format).unzip();
    let font: &Font = moved.as_ref().unwrap_or(&own);
    let files_from = if format == SaveFormat::Designspace { FilesFrom::Designspace } else { FilesFrom::Single };
    let converted = if format.is_ufo() { ufo_images_as_png(font, files_from) } else { None };
    let font: &Font = converted.as_ref().unwrap_or(font);
    let (kept, left_out) = if format.is_native() { None } else { crate::kept_pages::for_file(&own, font) }.unzip();
    let font: &Font = kept.as_ref().unwrap_or(font);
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
    losses.extend(left_out.flatten());
    losses.extend(if format.is_native() { None } else { crate::scan_view::unfinished(font) });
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
        SaveFormat::Folder => {
            let pruned = glyphcraft_io_glyphs::without_stale_layouts(font);
            Body::Folder(folder::write(pruned.as_ref().unwrap_or(font), &folder_texts(path))?)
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
    pub fn ufos(&self) -> Vec<String> {
        match &self.body {
            Body::Designspace(_, ufos) => ufos.keys().cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// Whether the save is a single file, which is written whole or not at all.
    pub fn is_one_file(&self) -> bool {
        matches!(self.body, Body::Native(_) | Body::File(_) | Body::Ufoz(_))
    }

    /// Has the save of a folder write `images` with the font, those that go into it. The others stay in the list.
    pub fn take_images(&mut self, path: &Path, images: &mut crate::own_pictures::Writes) {
        let Body::Folder(files) = &mut self.body else { return };
        images.retain(|(file, bytes)| {
            let Some(rel) = relative(path, file) else { return true };
            files.insert(rel, bytes.to_vec());
            false
        });
    }

    /// The files, packages and UFOs a save to `path` writes.
    pub fn targets(&self, path: &Path) -> Vec<PathBuf> {
        let dir = path.parent().unwrap_or(Path::new("."));
        std::iter::once(path.to_path_buf()).chain(self.ufos().iter().map(|name| dir.join(name))).collect()
    }

    /// Refuses a designspace save to `path` that cannot write one of its files, that has different
    /// data for two spellings of one place, or that would replace a file or UFO `replace` does not cover. [`PreparedSave::write`] checks what the other
    /// formats write.
    pub fn check(&self, path: &Path, replace: &Replace<'_>) -> Result<()> {
        let ufos = match &self.body {
            Body::Designspace(_, ufos) => ufos,
            Body::Folder(_) => return check_font_folder(path),
            Body::Native(_) => return check_single_native(path),
            _ => return Ok(()),
        };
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
    pub fn write(self, path: &Path) -> Result<Saved> {
        self.write_keeping(path, &mut || {})
    }

    /// [`PreparedSave::write`], where `keep` puts the whole font in a safe place. It runs before the first of several files
    /// is changed, since a process that is killed after that leaves a mix ([`folder_save`]); not for one file alone.
    /// Cancelled before the first file is in its place, it changes nothing; after that it is too late to cancel.
    pub fn write_keeping(self, path: &Path, keep: &mut dyn FnMut()) -> Result<Saved> {
        crate::work::or_cancelled(self.write_body(path, keep))
    }

    fn write_body(self, path: &Path, keep: &mut dyn FnMut()) -> Result<Saved> {
        let losses = self.losses;
        match self.body {
            Body::Folder(mut files) => {
                check_font_folder(path)?;
                let new = !is_font_folder(path);
                let (ignore, text) = folder::IGNORE;
                if new && std::fs::symlink_metadata(path.join(ignore)).is_err() {
                    files.insert(ignore.into(), text.into());
                }
                let bytes = files.values().map(Vec::len).sum();
                glyphcraft_format::includes::check_folder(path, &files).map_err(|e| io_err("write", path, e))?;
                if is_file(path) {
                    folder_save::replace_file(path, &files, keep)?;
                    return Ok(Saved { bytes, files_written: files.len(), files_removed: 1, losses, left: LeftFiles::default() });
                }
                let (written, removed, left) = write_folder(font_plan(path, new, &files)?, keep)?;
                Ok(Saved { bytes, files_written: written, files_removed: removed, losses, left: LeftFiles::of(left) })
            }
            Body::Native(font) => {
                check_single_native(path)?;
                crate::work::plan(font.glyphs.len());
                let bytes = glyphcraft_format::write_atomic_with(path, |out| {
                    let bytes = glyphcraft_format::write_counted(&font, out, &mut |glyphs| crate::work::advance(glyphs, "Saving"))?;
                    // The old file is still there.
                    crate::work::seal().map_err(|_| glyphcraft_format::FormatError::Io("the save was stopped".into()))?;
                    Ok(bytes)
                })?;
                let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
                Ok(Saved { bytes, files_written: 1, files_removed: 0, losses, left: LeftFiles::default() })
            }
            Body::File(bytes) => {
                crate::work::seal()?;
                glyphcraft_format::write_atomic(path, &bytes)?;
                Ok(Saved { bytes: bytes.len(), files_written: 1, files_removed: 0, losses, left: LeftFiles::default() })
            }
            Body::Ufoz(bytes) => {
                if path.is_dir() {
                    return Err(EngineError::Io(format!("cannot write a UFOZ to {}: it is a folder", path.display())));
                }
                crate::work::seal()?;
                glyphcraft_format::write_atomic(path, &bytes)?;
                Ok(Saved { bytes: bytes.len(), files_written: 1, files_removed: 0, losses, left: LeftFiles::default() })
            }
            Body::Package(files) => {
                let (written, removed, left) = write_folder(package_plan(path, &files)?, keep)?;
                let bytes = files.values().map(Vec::len).sum();
                Ok(Saved { bytes, files_written: written, files_removed: removed, losses, left: LeftFiles::of(left) })
            }
            Body::Ufo(files) => {
                let (written, removed, left) = write_folder(ufo_plan(path, &files)?, keep)?;
                let bytes = files.values().map(Vec::len).sum();
                Ok(Saved { bytes, files_written: written, files_removed: removed, losses, left: LeftFiles::of(left) })
            }
            Body::Designspace(document, ufos) => {
                let dir = path.parent().unwrap_or(Path::new("."));
                let mut left = LeftFiles::default();
                let mut places = Places::default();
                let mut plans = Vec::new();
                for (rel, files) in &ufos {
                    let ufo = safe_join_relative(dir, rel)?;
                    // Only once the folder of the first of two is there does every file system show that they are one.
                    places.check(&ufo, files)?;
                    let mut plan = ufo_plan(&ufo, files)?;
                    left.0.insert(rel.clone(), std::mem::take(&mut plan.left));
                    if places.has(&ufo) {
                        plan.done_already();
                    }
                    places.note(&ufo, Some(files));
                    plans.push(plan);
                }
                let document_written = folder_save::write(&mut plans, Some((path, document.as_bytes())), keep)?;
                let written = plans.iter().map(|plan| plan.written).sum::<usize>() + usize::from(document_written);
                let removed = plans.iter().map(|plan| plan.removed).sum();
                let bytes = document.len() + ufos.values().flat_map(BTreeMap::values).map(Vec::len).sum::<usize>();
                Ok(Saved { bytes, files_written: written, files_removed: removed, losses, left })
            }
        }
    }

    /// The font these files give when they are read, with the files `left` beside them, as [`open_source`] reads them
    /// once they are written; and whether they are a native file.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn read_back(self, left: &LeftFiles) -> Result<(Font, bool)> {
        let ((mut font, _), native) = match self.body {
            Body::Native(font) => (open_native(&glyphcraft_format::save(&font)?, None)?, true),
            Body::Folder(files) => (folder_font(&files, None)?, true),
            Body::File(bytes) => {
                let text = std::str::from_utf8(&bytes).ok().filter(|_| !glyphcraft_format::is_compressed(&bytes));
                match text.filter(|text| !folder::is_native(text)) {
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
        crate::kept_pages::read_in(&mut font, &mut Vec::new());
        Ok((font, native))
    }
}

/// What to do about [`refuse_unread`], for a command with a `force` parameter.
pub const OR_FORCE: &str = "choose another folder, or pass force: true to replace it";

/// Refuses the first of `targets` where something is that is none of `own`; `instead` says what
/// the caller can do.
pub fn refuse_unread(targets: &[PathBuf], own: &[PathBuf], instead: &str) -> Result<()> {
    match unread(targets, own).first() {
        None => Ok(()),
        Some(taken) => Err(EngineError::Io(format!(
            "{} is already there, and what it holds now was neither read nor written here, so nothing was written: {instead}",
            taken.display()
        ))),
    }
}

/// Those of `targets` where something is that is none of `own`.
pub fn unread<'a>(targets: &'a [PathBuf], own: &[PathBuf]) -> Vec<&'a PathBuf> {
    let own: BTreeSet<PathBuf> = own.iter().map(|p| resolved(p)).collect();
    targets.iter().filter(|t| occupied(t) && !own.contains(&resolved(t))).collect()
}

/// Whether something is at `path` that a write there would replace: anything but a folder without files.
pub fn occupied(path: &Path) -> bool {
    use glyphcraft_format::output;
    if output::held_file(path) || output::held_dir(path) {
        return true;
    }
    match std::fs::symlink_metadata(path) {
        Err(_) => false,
        Ok(meta) if meta.is_dir() => !output::holds_nothing(path),
        Ok(_) => true,
    }
}

/// The UFOs the designspace at `path` names, as it spells them; none when there is no designspace
/// that can be read.
pub fn named_ufo_files(path: &Path) -> Vec<String> {
    // What a save would replace, wherever it is.
    let text = crate::file_access::unguarded(|| read_file(path)).ok().and_then(|bytes| String::from_utf8(bytes).ok());
    text.and_then(|t| glyphcraft_io_ufo::designspace::ufo_paths(&t).ok()).unwrap_or_default()
}

/// [`named_ufo_files`], where they are.
pub fn named_ufos(path: &Path) -> Vec<PathBuf> {
    let dir = path.parent().unwrap_or(Path::new("."));
    named_ufo_files(path).iter().map(|name| dir.join(name)).collect()
}

/// Refuses to write a native font as a folder to `path` where something else is than such a font, a free folder or a native
/// font in one file, or where writing is not allowed.
fn check_font_folder(path: &Path) -> Result<()> {
    let refuse = |why: &str| Err(EngineError::Io(format!("cannot write a font folder to {}: {why}", path.display())));
    if glyphcraft_format::output::held_file(path) {
        return refuse("a file is there");
    }
    if is_folder(path) {
        if !is_font_folder(path) && (glyphcraft_format::output::held_dir(path) || !glyphcraft_format::output::is_free(path)) {
            return refuse("the folder is not empty and not a GlyphCraft font");
        }
    } else if std::fs::symlink_metadata(path).is_ok() && !(is_file(path) && folder::is_single(&crate::file_access::unguarded(|| head(path)))) {
        return refuse("a file that is no GlyphCraft font is there");
    }
    write_allowed(path)?;
    Ok(glyphcraft_format::output::check_clobber(path)?)
}

/// Refuses to write a native font in one file over one that is a folder, which can hold more than the font, or over the main
/// file in one.
fn check_single_native(path: &Path) -> Result<()> {
    if is_folder(path) {
        return Err(EngineError::Io(format!("cannot write a single file to {}: a folder is there; give another name", path.display())));
    }
    let whole = crate::file_access::unguarded(|| font_path(path.to_path_buf()));
    if whole == path {
        return Ok(());
    }
    Err(EngineError::Io(format!("{} is a part of the font {}: give the folder, or another name", path.display(), whole.display())))
}

/// The files of kerning and feature code in the folder `path`: what is the font's there and what the user's.
fn folder_texts(path: &Path) -> folder::Texts {
    // The names alone, of whatever kind: what is there is not to be written over, and no more is told of it.
    crate::file_access::unguarded(|| {
        let mut there: BTreeSet<String> = glyphcraft_format::output::held_under(path).into_keys().collect();
        there.retain(|file| file.split_once('/').is_some_and(|(at, _)| folder::TEXT_FOLDERS.contains(&at)));
        for at in folder::TEXT_FOLDERS {
            let names = std::fs::read_dir(path.join(at)).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
            there.extend(names.map(|name| format!("{at}/{name}")));
        }
        let main = read_file(&path.join(FOLDER_MAIN)).unwrap_or_default();
        let works = std::fs::read_dir(path.join(folder::WORK_FOLDER)).into_iter().flatten().flatten();
        let works = works.filter_map(|entry| Some((format!("{}/{}", folder::WORK_FOLDER, entry.file_name().into_string().ok()?), entry.path())));
        let mut works: UfoFiles =
            works.filter(|(name, _)| folder::reads(name)).map(|(name, file)| (name, read_file(&file).unwrap_or_default())).collect();
        works.extend(
            glyphcraft_format::output::held_under(path).into_iter().filter(|(name, _)| name.starts_with(folder::WORK_FOLDER) && folder::reads(name)),
        );
        folder::Texts::new(&main, there).with_work(&main, &works)
    })
}

/// What gives the native font at the folder `path` its files. The main file, which names others, goes last into a font and
/// first into a new folder: one without it is no font, and the next save would refuse it after this one was killed.
fn font_plan<'a>(path: &Path, new: bool, files: &'a UfoFiles) -> Result<folder_save::Plan<'a>> {
    let texts = folder_texts(path);
    let mut plan = folder_save::Plan::new(path, new, files, FONT, |rel| rel == FOLDER_MAIN, |rel| folder::is_stale(rel, &texts))?;
    if new {
        plan.first(FOLDER_MAIN);
    }
    Ok(plan)
}

/// What gives the `.glyphspackage` at `path` its files: the writing of those whose bytes differ, and the removal of the
/// glyph files the document no longer has.
fn package_plan<'a>(path: &Path, files: &'a UfoFiles) -> Result<folder_save::Plan<'a>> {
    if glyphcraft_format::output::held_file(path) || (path.exists() && !path.is_dir()) {
        return Err(EngineError::Io(format!("cannot write a package to {}: it is a file", path.display())));
    }
    write_allowed(path)?;
    glyphcraft_format::output::check_clobber(path)?;
    let new = !is_file(&path.join("fontinfo.plist"));
    let stale = |rel: &str| rel.starts_with("glyphs/") && rel.ends_with(".glyph");
    folder_save::Plan::new(path, new, files, EVERYTHING, |_| false, stale)
}

/// Does what `plan` says: how many files it wrote and removed, and the other files that are there.
fn write_folder(plan: folder_save::Plan<'_>, keep: &mut dyn FnMut()) -> Result<(usize, usize, UfoFiles)> {
    let mut plans = [plan];
    folder_save::write(&mut plans, None, keep)?;
    let [plan] = plans;
    Ok((plan.written, plan.removed, plan.left))
}

/// The folder a UFOZ written to `path` holds its UFO in: the file's name with `.ufo`, as UFO
/// writers name it.
fn ufoz_root(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.is_empty() && !s.contains(['/', '\\']));
    format!("{}.ufo", stem.as_deref().unwrap_or("font"))
}

/// Strikes a UFO holds less of than the font does.
pub fn ufo_strike_losses(font: &Font) -> Option<Value> {
    let items = ufo_strikes::files(font).1;
    (!items.is_empty())
        .then(|| json!({ "family": "glyphcraft", "entries": items.len(), "what": "bitmap strikes a UFO holds only in part", "items": items }))
}

/// Refuses to write a UFO to `path` where that is a file or a link to nothing, or a folder that is
/// neither empty nor a UFO, or where writing is not allowed.
pub fn check_ufo_target(path: &Path) -> Result<()> {
    if glyphcraft_format::output::held_file(path) || (std::fs::symlink_metadata(path).is_ok() && !path.is_dir()) {
        return Err(EngineError::Io(format!("cannot write a UFO to {}: it is a file", path.display())));
    }
    if glyphcraft_format::output::held_dir(path) && !is_file(&path.join("metainfo.plist")) {
        return Err(EngineError::Io(format!("cannot write a UFO to {}: the folder is not empty and not a UFO", path.display())));
    }
    if path.is_dir() && !path.join("metainfo.plist").is_file() && !glyphcraft_format::output::holds_nothing(path) {
        return Err(EngineError::Io(format!("cannot write a UFO to {}: the folder is not empty and not a UFO", path.display())));
    }
    write_allowed(path)?;
    Ok(glyphcraft_format::output::check_clobber(path)?)
}

/// The files and folders a write made where nothing was, to take back those that stay off the disk
/// ([`glyphcraft_format::output::diverted`]) when it fails. Those on the disk are the
/// [`glyphcraft_format::rollback::atomic`] run's around it.
#[derive(Default)]
pub struct Created {
    files: Vec<PathBuf>,
    /// Each after the one it is in.
    folders: Vec<PathBuf>,
}

impl Created {
    /// Makes the folder `path` and those above it that are missing.
    pub fn folder(&mut self, path: &Path) -> Result<()> {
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

    /// Writes the file `path` atomically. One that another program makes there meanwhile stays, and is an error.
    pub fn file(&mut self, path: &Path, bytes: &[u8]) -> Result<()> {
        // Noted first: a write can fail after the file is in place.
        if !glyphcraft_format::output::exists(path) && std::fs::symlink_metadata(path).is_err() {
            self.files.push(path.to_path_buf());
            return Ok(glyphcraft_format::write_new(path, bytes)?);
        }
        Ok(glyphcraft_format::write_atomic(path, bytes)?)
    }

    /// Writes the file `path`, which was chosen because nothing was there. One that another program made since stays, and is an
    /// error.
    pub fn new_file(&mut self, path: &Path, bytes: &[u8]) -> Result<()> {
        self.files.push(path.to_path_buf());
        Ok(glyphcraft_format::write_new(path, bytes)?)
    }

    /// Removes the files, then the folders that are empty again. What cannot be removed stays.
    pub fn remove(self) {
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
pub fn write_ufo(path: &Path, files: &UfoFiles) -> Result<(usize, usize, UfoFiles)> {
    write_folder(ufo_plan(path, files)?, &mut || {})
}

fn ufo_plan<'a>(path: &Path, files: &'a UfoFiles) -> Result<folder_save::Plan<'a>> {
    check_ufo_target(path)?;
    let is_index = |rel: &str| rel.ends_with("/contents.plist") || rel == "layercontents.plist" || rel == "metainfo.plist";
    const STANDARD: [&str; 5] = ["groups.plist", "kerning.plist", "lib.plist", "features.fea", "layercontents.plist"];
    let stale = |rel: &str| {
        let in_layer = rel.starts_with("glyphs") && rel.split('/').count() == 2;
        let layer_file = rel.ends_with(".glif") || rel.ends_with("/contents.plist") || rel.ends_with("/layerinfo.plist");
        // A strike the document no longer has would otherwise open again.
        let strike = rel.starts_with(ufo_strikes::DIR) && (rel.ends_with(".bdf") || rel.ends_with(".json"));
        in_layer && layer_file || strike || STANDARD.contains(&rel)
    };
    let new = !is_file(&path.join("metainfo.plist"));
    let mut plan = folder_save::Plan::new(path, new, files, EVERYTHING, is_index, stale)?;
    if new {
        // A folder without it is no UFO: after a save that was killed the next one would refuse the folder.
        plan.first("metainfo.plist");
    }
    Ok(plan)
}

/// A designspace's `filename` relative to its folder. `./` is allowed, and `..`, as designspace
/// files use it for UFOs beside their folder, except while automation roots are in force
/// ([`crate::file_access`]); absolute paths, backslashes and a path that ends in `.` are not.
pub fn safe_join_relative(dir: &Path, rel: &str) -> Result<PathBuf> {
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
pub(crate) fn safe_join(root: &Path, rel: &str) -> Result<PathBuf> {
    let ok = !rel.is_empty()
        && !rel.starts_with('/')
        && rel.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains('\\'))
        // Windows takes `C:` for a disk.
        && Path::new(rel).components().all(|part| matches!(part, std::path::Component::Normal(_)));
    if !ok {
        return Err(EngineError::Io(format!("refusing to write `{rel}` outside the package")));
    }
    let target = root.join(rel);
    write_allowed(&target)?;
    Ok(target)
}

/// May `path` be written while automation roots are in force (a link inside a package can lead
/// out of the write root)? Always, without them.
pub fn write_allowed(path: &Path) -> Result<()> {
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
        assert!(folder::is_native("{\n  \"format\": \"glyphcraft\",\n  \"version\": 2"));
        assert!(!folder::is_native("{\n.appVersion = \"3343\";\n.formatVersion = 3;"));
        assert!(!folder::is_native("{\n\"Some Key\" = \"glyphcraft\";"));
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
