//! Image and SVG files of a document, for display and export (`docs/plans/M11.md` § 3 › Where
//! image bytes come from).
//!
//! Rows: `image.storedAsRelativePath`, `color.images.referencedNotEmbedded`.
//!
//! Contract:
//! - Stored paths are relative to the document's folder, and may climb out of it with `..`: the
//!   document stores only a relative path, wherever the file is. An unsaved document stores
//!   absolute paths; a save into another folder (the first save included) rewrites every image
//!   path relative to the new file ([`rebase_image_paths`], built on [`relative_to`]). Undo steps
//!   keep the paths of the folder they were made in; undo and redo rewrite them for the
//!   document's current folder ([`rebased`]). A file name in a UFO's `images/` folder is not a path
//!   on disk and stays ([`crate::image_carry`] moves such files); in the document of a UFO the
//!   path of a file on disk names a folder, `./` for the UFO's own ([`crate::image_carry::disk_path`]).
//! - In the document of a UFO an image with a bare file name is read from the `images/` folder of the UFO of its layer's
//!   master ([`AssetStore::on_layer`]), as the font holds that folder ([`glyphcraft_model::Font::files`]), so nothing outside
//!   the UFO is reached that way. A name the folder lacks is looked up beside the document. A save looks only in the folder.
//! - An image the font holds itself ([`crate::links::PACKED`]) is read from [`glyphcraft_model::Font::files`] in every document.
//! - [`FsAssets`] reads regular files at most [`most_bytes`] long and
//!   caches their bytes by absolute path and state ([`AssetStore::version`]), at most [`MAX_CACHE_BYTES`] in
//!   all, least recently used evicted. The cache is shared by every store of one session.
//! - [`Session::assets`] gives the store of the active document: the file store on the desktop
//!   and in the CLI, the files uploaded to the session in the web build, behind the files of its UFOs. What is kept for longer than one call reads
//!   through [`Session::files_seen`] ([`crate::kept_files`]).
//! - A path that is empty, holds a NUL, names a network share or a device, is relative in an
//!   unsaved document or cannot be read is an [`AssetError`], never a panic. Absolute paths and
//!   paths that climb out of the folder with `..` are read, except outside the automation read
//!   root while one is in force where the store is made ([`crate::file_access`]): such an image is missing.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use glyphcraft_color::{AssetError, AssetStore, MAX_ASSET_BYTES, MemoryAssets};
use glyphcraft_imagery::most_bytes;
use glyphcraft_io_ufo::images;
use glyphcraft_io_ufo::ufo::FilesFrom;
use glyphcraft_model::{FileStore, Layer, Master, Shape, SourceFormat};

use crate::file_access::{self, Scope};
use crate::image_carry::KEYED;
use crate::{DocState, Session};

/// Most bytes the session's file cache keeps.
pub const MAX_CACHE_BYTES: usize = 256 << 20;
/// Most files one Add Image call takes.
pub const MAX_ADD_IMAGE_FILES: usize = 10_000;

/// A file and what [`stamp`] says of it.
pub type CacheKey = (PathBuf, u64);

/// File bytes by absolute path and state, shared by a session's stores.
#[derive(Debug, Default)]
pub struct ByteCache {
    entries: Mutex<HashMap<CacheKey, CacheEntry>>,
    /// Counts reads, so entries can be ordered by last use.
    tick: AtomicU64,
    /// The byte budget; `None` is [`MAX_CACHE_BYTES`] (tests use a smaller one).
    limit: Option<usize>,
}

#[derive(Debug)]
pub struct CacheEntry {
    bytes: Arc<[u8]>,
    /// When the entry was last handed out, counted in reads, for eviction.
    last_used: u64,
}

impl ByteCache {
    /// The bytes cached in all.
    pub fn len_bytes(&self) -> usize {
        self.entries.lock().map_or(0, |e| e.values().map(|v| v.bytes.len()).sum())
    }

    /// Forgets every file, so the next read goes to disk.
    pub fn clear(&self) {
        if let Ok(mut e) = self.entries.lock() {
            e.clear();
        }
    }

    fn next_tick(&self) -> u64 {
        self.tick.fetch_add(1, Ordering::Relaxed).saturating_add(1)
    }

    fn get(&self, key: &CacheKey) -> Option<Arc<[u8]>> {
        let tick = self.next_tick();
        let mut entries = self.entries.lock().ok()?;
        let entry = entries.get_mut(key)?;
        entry.last_used = tick;
        Some(Arc::clone(&entry.bytes))
    }

    /// Keeps `bytes` for `key`, drops older versions of the same file, then evicts the least
    /// recently used files until the cache is within [`MAX_CACHE_BYTES`].
    fn put(&self, key: CacheKey, bytes: Arc<[u8]>) {
        let limit = self.limit.unwrap_or(MAX_CACHE_BYTES);
        if bytes.len() > limit {
            return;
        }
        let tick = self.next_tick();
        let Ok(mut entries) = self.entries.lock() else { return };
        entries.retain(|(path, _), _| *path != key.0);
        entries.insert(key, CacheEntry { bytes, last_used: tick });
        let mut total: usize = entries.values().map(|v| v.bytes.len()).sum();
        while total > limit {
            let Some(oldest) = entries.iter().min_by_key(|(_, v)| v.last_used).map(|(k, _)| k.clone()) else { break };
            if let Some(gone) = entries.remove(&oldest) {
                total = total.saturating_sub(gone.bytes.len());
            }
        }
    }
}

/// Files beside a document, as the one it was made for may read them, whoever a thread works for that reads through it
/// later.
#[derive(Clone, Debug)]
pub struct FsAssets {
    /// The document's folder; `None` for an unsaved document, which stores absolute paths.
    pub base: Option<PathBuf>,
    cache: Arc<ByteCache>,
    scope: Scope,
}

impl FsAssets {
    pub fn new(base: Option<PathBuf>, cache: Arc<ByteCache>) -> Self {
        Self { base, cache, scope: file_access::scope() }
    }

    /// The file a stored path names, or `None` when the path is not usable: empty, holding a
    /// NUL, a network or device path ([`is_network_or_device`]), or relative while the document
    /// has no folder.
    pub fn resolve(&self, stored: &str) -> Option<PathBuf> {
        if stored.is_empty() || stored.contains('\0') || is_network_or_device(stored) {
            return None;
        }
        let path = Path::new(stored);
        if path.is_absolute() {
            return Some(path.to_path_buf());
        }
        Some(self.base.as_ref()?.join(path))
    }

    fn unusable(&self, stored: &str) -> AssetError {
        let message = if is_network_or_device(stored) {
            "network and device paths are not read"
        } else if self.base.is_none() && !stored.is_empty() && !stored.contains('\0') {
            // A relative path in a font that lies nowhere yet leads to no file.
            return AssetError::Missing(stored.to_string());
        } else {
            "the path is empty or not usable"
        };
        AssetError::Unreadable { path: stored.to_string(), message: message.into() }
    }
}

/// Whether `stored` starts with two separators, `/` or `\` in any mix: a network share
/// (`\\host\share`, `//host/share`) or a device or verbatim path (`\\?\`, `\\.\`). A document
/// names image files; opening one of these could reach another machine or a device, so they
/// are refused on every platform.
pub fn is_network_or_device(stored: &str) -> bool {
    let mut chars = stored.chars();
    let separator = |c: Option<char>| matches!(c, Some('/' | '\\'));
    separator(chars.next()) && separator(chars.next())
}

impl FsAssets {
    fn may_read(&self, file: &Path) -> bool {
        self.scope.run(|| file_access::check_read(file)).is_ok() || crate::own_pictures::holds(file)
    }

    /// The file `path` names and its metadata, whatever its size.
    fn named(&self, path: &str) -> Result<(PathBuf, std::fs::Metadata), AssetError> {
        let file = self.resolve(path).ok_or_else(|| self.unusable(path))?;
        // An image outside the automation read root shows as missing.
        if !self.may_read(&file) {
            return Err(AssetError::Missing(path.to_string()));
        }
        let meta = std::fs::metadata(&file).map_err(|e| unreadable(path, e))?;
        if !meta.is_file() {
            return Err(AssetError::Unreadable { path: path.to_string(), message: "it is not a file".into() });
        }
        Ok((file, meta))
    }

    /// [`FsAssets::named`], refused as [`AssetStore::read`] refuses.
    fn checked(&self, path: &str) -> Result<(PathBuf, std::fs::Metadata), AssetError> {
        let (file, meta) = self.named(path)?;
        let limit = most_bytes(path);
        if meta.len() > limit as u64 {
            return Err(AssetError::TooLarge { path: path.to_string(), size: meta.len(), limit });
        }
        Ok((file, meta))
    }
}

/// Changes with the file `meta` is of: from its modification time and length, and on Unix the time of the last change of
/// any kind, which also moves when the file becomes readable or its modification time is set back. `None` without a
/// modification time.
fn stamp(meta: &std::fs::Metadata) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (meta.modified().ok()?, meta.len()).hash(&mut h);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (meta.ctime(), meta.ctime_nsec()).hash(&mut h);
    }
    Some(h.finish())
}

fn unreadable(path: &str, e: std::io::Error) -> AssetError {
    match e.kind() {
        std::io::ErrorKind::NotFound => AssetError::Missing(path.to_string()),
        _ => AssetError::Unreadable { path: path.to_string(), message: e.to_string() },
    }
}

impl AssetStore for FsAssets {
    fn read(&self, path: &str) -> Result<Arc<[u8]>, AssetError> {
        use std::io::Read;
        let (file, meta) = self.checked(path)?;
        let limit = most_bytes(path);
        // A file without a modification time is read every time: nothing tells a stale copy.
        let key = stamp(&meta).map(|state| (file.clone(), state));
        if let Some(bytes) = key.as_ref().and_then(|k| self.cache.get(k)) {
            return Ok(bytes);
        }
        let mut buf = Vec::new();
        // The file may grow between the size check and the read.
        std::fs::File::open(&file).and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut buf)).map_err(|e| unreadable(path, e))?;
        if buf.len() > limit {
            return Err(AssetError::TooLarge { path: path.to_string(), size: buf.len() as u64, limit });
        }
        let bytes: Arc<[u8]> = buf.into();
        if let Some(key) = key {
            self.cache.put(key, Arc::clone(&bytes));
        }
        Ok(bytes)
    }

    fn read_head(&self, path: &str, max: usize) -> Result<Arc<[u8]>, AssetError> {
        use std::io::Read;
        let (file, meta) = self.checked(path)?;
        if let Some(bytes) = stamp(&meta).and_then(|state| self.cache.get(&(file.clone(), state))) {
            return Ok(bytes);
        }
        let mut buf = Vec::new();
        let max = u64::try_from(max.min(most_bytes(path))).unwrap_or(0);
        std::fs::File::open(&file).and_then(|f| f.take(max).read_to_end(&mut buf)).map_err(|e| unreadable(path, e))?;
        Ok(buf.into())
    }

    fn exists(&self, path: &str) -> bool {
        self.resolve(path).filter(|f| self.may_read(f)).and_then(|f| std::fs::metadata(f).ok()).is_some_and(|m| m.is_file())
    }

    fn version(&self, path: &str) -> Option<u64> {
        // Also of a file that is too large to read, which is refused until it is another one.
        let (_, meta) = self.named(path).ok()?;
        stamp(&meta)
    }
}

/// The image files a document's font holds: those of the `images/` folders of its UFOs, and those packed into a single file.
#[derive(Clone, Debug)]
pub struct UfoImages {
    files: Arc<FileStore>,
    masters: Arc<Vec<Master>>,
    /// The document is one of UFOs.
    in_ufo: bool,
    /// Where `files` holds the UFO of each master of a designspace; `None` for the document of one UFO, whose files are at
    /// the root for every master.
    prefixes: Option<HashMap<String, String>>,
}

impl UfoImages {
    /// Those of `doc`; `None` when it holds no such files.
    pub fn of(doc: Option<&DocState>) -> Option<UfoImages> {
        let doc = doc.filter(|d| holds_images(d))?;
        let (font, in_ufo) = (&doc.font, has_ufo_files(doc));
        let prefix = |m: &Master| Some((m.id.clone(), images::folder(font, FilesFrom::Designspace, &m.id)?));
        let prefixes = (in_ufo && font.source.format == SourceFormat::Designspace).then(|| font.masters.iter().filter_map(prefix).collect());
        Some(UfoImages { files: Arc::clone(&font.files), masters: Arc::clone(&font.masters), in_ufo, prefixes })
    }

    /// Whether `kept` is certainly what [`UfoImages::of`] gives for `doc`, found without working it out.
    pub fn is_of(kept: Option<&UfoImages>, doc: Option<&DocState>) -> bool {
        match (kept, doc.filter(|d| holds_images(d))) {
            (None, None) => true,
            (Some(kept), Some(doc)) => {
                Arc::ptr_eq(&kept.files, &doc.font.files)
                    && Arc::ptr_eq(&kept.masters, &doc.font.masters)
                    && kept.in_ufo == has_ufo_files(doc)
                    && kept.prefixes.is_some() == (kept.in_ufo && doc.font.source.format == SourceFormat::Designspace)
            }
            _ => false,
        }
    }

    /// Whether every image of a layer is the same file in both.
    pub fn same(a: Option<&UfoImages>, b: Option<&UfoImages>) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(&a.files, &b.files) && a.in_ufo == b.in_ufo && a.prefixes == b.prefixes,
            _ => false,
        }
    }

    /// The path in [`glyphcraft_model::Font::files`] of the file that the image path `path` of a layer of `master` names.
    fn key(&self, master: &str, path: &str) -> Option<String> {
        if crate::links::is_packed(&self.files, path) {
            return Some(path.to_owned());
        }
        if !self.in_ufo || path.is_empty() || crate::image_carry::on_disk(path) {
            return None;
        }
        let prefix = match &self.prefixes {
            Some(prefixes) => prefixes.get(master)?.as_str(),
            None => "",
        };
        let key = format!("{prefix}images/{path}");
        self.files.0.contains_key(&key).then_some(key)
    }
}

fn holds_images(doc: &DocState) -> bool {
    has_ufo_files(doc) || crate::links::has_packed(&doc.font.files)
}

fn has_ufo_files(doc: &DocState) -> bool {
    ImageBase::of(doc).in_ufo && !doc.font.files.is_empty()
}

/// The files of a document's UFOs, and the store of the files beside it for every other path.
struct UfoAssets {
    images: UfoImages,
    beside: Arc<dyn AssetStore>,
}

impl UfoAssets {
    /// For a path [`AssetStore::on_layer`] made of a file the font holds, and for that of a packed one as an image has it: its
    /// name and its bytes. `None` for another path.
    fn held(&self, path: &str) -> Option<(String, Option<&Arc<[u8]>>)> {
        let key = path.strip_prefix(KEYED).or_else(|| crate::links::is_packed(&self.images.files, path).then_some(path))?;
        Some((crate::image_carry::file_name(key), self.images.files.0.get(key)))
    }
}

impl AssetStore for UfoAssets {
    fn on_layer<'a>(&self, master: &str, path: &'a str) -> Cow<'a, str> {
        self.images.key(master, path).map_or(Cow::Borrowed(path), |key| Cow::Owned(format!("{KEYED}{key}")))
    }

    fn read(&self, path: &str) -> Result<Arc<[u8]>, AssetError> {
        match self.held(path) {
            None => self.beside.read(path),
            Some((name, None)) => Err(AssetError::Missing(name)),
            Some((name, Some(bytes))) if bytes.len() > MAX_ASSET_BYTES => {
                Err(AssetError::TooLarge { path: name, size: bytes.len() as u64, limit: MAX_ASSET_BYTES })
            }
            Some((_, Some(bytes))) => Ok(Arc::clone(bytes)),
        }
    }

    fn read_head(&self, path: &str, max: usize) -> Result<Arc<[u8]>, AssetError> {
        if self.held(path).is_some() { self.read(path) } else { self.beside.read_head(path, max) }
    }

    fn exists(&self, path: &str) -> bool {
        self.held(path).map_or_else(|| self.beside.exists(path), |(_, bytes)| bytes.is_some())
    }

    /// Of a file of a UFO, from what it holds: the store has nothing else that tells one state of it from another.
    fn version(&self, path: &str) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let Some((_, bytes)) = self.held(path) else { return self.beside.version(path) };
        let bytes = bytes?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        // One that is too large is refused whatever it holds.
        bytes.len().hash(&mut h);
        if bytes.len() <= MAX_ASSET_BYTES {
            bytes.hash(&mut h);
        }
        Some(h.finish())
    }
}

/// The session's asset state: the file cache, and the files uploaded in the web build.
#[derive(Debug, Default)]
pub struct SessionAssets {
    pub cache: Arc<ByteCache>,
    /// Files added to the session in memory (the web build's uploads, tests).
    pub memory: MemoryAssets,
    pub(crate) looks: crate::kept_files::KeptLooks,
    /// Shared with the sessions detached from this one.
    pub(crate) facts: Arc<crate::links::KeptFacts>,
}

impl Session {
    /// The asset store of the active document (see the module documentation).
    pub fn assets(&self) -> Arc<dyn AssetStore> {
        #[cfg(target_arch = "wasm32")]
        let beside: Arc<dyn AssetStore> = Arc::new(self.assets.memory.clone());
        #[cfg(not(target_arch = "wasm32"))]
        let beside: Arc<dyn AssetStore> = Arc::new(FsAssets::new(self.document_folder(), Arc::clone(&self.assets.cache)));
        match UfoImages::of(self.active()) {
            Some(images) => Arc::new(UfoAssets { images, beside }),
            None => beside,
        }
    }

    /// The file on disk of an image of the active document, for revealing it in the file manager. `stored` is what
    /// [`AssetStore::on_layer`] gives. `None` in the web build, for a path that is not usable, and for a file of a UFO that
    /// is not on disk by itself: the document was never saved, or its UFO is compressed.
    pub fn asset_file(&self, stored: &str) -> Option<PathBuf> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = stored;
            None
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(key) = stored.strip_prefix(KEYED) else {
                return FsAssets::new(self.document_folder(), Arc::clone(&self.assets.cache)).resolve(stored);
            };
            let doc = self.active()?;
            let root = match doc.font.source.format {
                SourceFormat::Designspace => self.document_folder()?,
                _ => std::path::absolute(doc.path.as_deref()?).ok()?,
            };
            Some(root.join(key)).filter(|file| file.is_file())
        }
    }

    /// The absolute folder the image paths of the active document start from, if it has been saved.
    #[cfg(not(target_arch = "wasm32"))]
    fn document_folder(&self) -> Option<PathBuf> {
        let path = self.active()?.image_base()?;
        std::path::absolute(path).ok()?.parent().map(Path::to_path_buf)
    }

    /// The path Add Image stores for `file`. In a saved document: an absolute `file` relative
    /// to the document's folder, a relative one as given (it is already relative to that
    /// folder). In an unsaved document: absolute, a relative `file` taken from the working
    /// directory. In a UFO's document it names a folder ([`crate::image_carry::disk_path`]), so that
    /// a save tells it from a file of `images/`. In the web build: as given, the name of an
    /// uploaded file.
    pub fn stored_image_path(&self, file: &str) -> Option<String> {
        if file.is_empty() || file.contains('\0') {
            return None;
        }
        #[cfg(target_arch = "wasm32")]
        {
            Some(file.to_string())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = Path::new(file);
            let stored = match self.document_folder() {
                Some(base) if path.is_absolute() => Some(relative_to(file, None, &base).unwrap_or_else(|| file.to_string())),
                Some(_) => Some(file.to_string()),
                None if path.is_absolute() => Some(file.to_string()),
                None => std::path::absolute(path).ok()?.to_str().map(str::to_string),
            };
            let in_ufo = self.active().is_some_and(|d| glyphcraft_model::is_ufo_family(d.file_format()));
            if in_ufo { stored.map(crate::image_carry::disk_path) } else { stored }
        }
    }
}

/// `stored` (absolute, or relative to `old_base`) rewritten relative to `new_base`, for the first
/// save of a document; `None` leaves it as it is (on another drive, or not usable).
///
/// The result uses `/` between folders, as the file formats store it, and climbs with `..`
/// where needed. Both folders must be absolute; the rewrite is lexical and touches no file.
pub fn relative_to(stored: &str, old_base: Option<&Path>, new_base: &Path) -> Option<String> {
    if stored.is_empty() || stored.contains('\0') {
        return None;
    }
    let stored_path = Path::new(stored);
    let file_path = if stored_path.is_absolute() { normalize(stored_path)? } else { normalize(&old_base?.join(stored_path))? };
    let base_path = normalize(new_base)?;
    let file: Vec<Component> = file_path.components().collect();
    let base: Vec<Component> = base_path.components().collect();
    // A different root or drive has no relative path.
    if file.first() != base.first() {
        return None;
    }
    let common = file.iter().zip(&base).take_while(|(a, b)| a == b).count();
    // The folder itself is not a file.
    if file.len() <= common {
        return None;
    }
    let mut parts: Vec<&str> = vec![".."; base.len().saturating_sub(common)];
    for c in file.get(common..)? {
        parts.push(c.as_os_str().to_str()?);
    }
    Some(parts.join("/"))
}

/// An absolute `path` with `.` dropped and `..` applied; `None` for a relative path or one that
/// climbs above its root.
pub fn normalize(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    Some(out)
}

/// Rewrites every image path of `font` for a document about to be written to `new_path`, last
/// saved at `old_path` (`None`: never saved): each becomes relative to the new file's folder.
/// Nothing changes when the folder stays the same, and a name of a file in the font's UFO
/// `images/` folder stays. Returns how many paths changed.
pub fn rebase_image_paths(font: &mut glyphcraft_model::Font, old_path: Option<&Path>, new_path: &Path) -> usize {
    rebase(font, old_path, new_path, false)
}

/// [`rebase_image_paths`] for a font in the document of a UFO, whose bare file names are files of
/// its `images/` folder, there or missing: only the paths of files on disk
/// ([`crate::image_carry::on_disk`]) change.
pub fn rebase_disk_images(font: &mut glyphcraft_model::Font, old_path: Option<&Path>, new_path: &Path) -> usize {
    rebase(font, old_path, new_path, true)
}

fn rebase(font: &mut glyphcraft_model::Font, old_path: Option<&Path>, new_path: &Path, in_ufo: bool) -> usize {
    let folder = |p: &Path| std::path::absolute(p).ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let Some(new_base) = folder(new_path) else { return 0 };
    let old_base = old_path.and_then(folder);
    if old_base.as_deref() == Some(new_base.as_path()) {
        return 0;
    }
    let pages = crate::kept_pages::rewrite_paths(font, |file| relative_to(file, old_base.as_deref(), &new_base));
    pages
        + rewrite_image_paths(font, |stored| {
            if in_ufo && !crate::image_carry::on_disk(stored) {
                return None;
            }
            let moved = relative_to(stored, old_base.as_deref(), &new_base)?;
            Some(if in_ufo { crate::image_carry::disk_path(moved) } else { moved })
        })
}

/// A document's file and whether bare image names in it are files of its UFO's `images/` folder.
#[derive(Clone)]
pub struct ImageBase {
    /// The file whose folder the image paths start from ([`crate::DocState::image_base`]). `None`: never saved.
    pub path: Option<PathBuf>,
    pub in_ufo: bool,
}

impl ImageBase {
    pub fn of(doc: &crate::DocState) -> Self {
        let ufo = glyphcraft_model::is_ufo_family;
        ImageBase { path: doc.image_base(), in_ufo: ufo(doc.file_format()) && ufo(doc.font.source.format) }
    }

    /// The base of `font`, read from the file or folder at `path`.
    pub fn of_file(path: &Path, font: &glyphcraft_model::Font) -> Self {
        let in_ufo = glyphcraft_model::is_ufo_family(font.source.format);
        ImageBase { path: Some(crate::io::image_base(path)), in_ufo }
    }
}

/// Keeps the images of `font`, copied out of the document `from`, naming the same files on disk in the document `to`:
/// relative to its folder, or absolute when it was never saved. The names of files inside a UFO stay
/// ([`crate::image_carry::keyed`] takes those along).
pub fn carry_image_paths(font: &mut glyphcraft_model::Font, from: &ImageBase, to: &ImageBase) {
    let folder = |p: &Path| std::path::absolute(p).ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let (old, new) = (from.path.as_deref().and_then(folder), to.path.as_deref().and_then(folder));
    let moved = |stored: &str| match (&old, &new) {
        (Some(old), Some(new)) if old == new => None,
        (old, Some(new)) => relative_to(stored, old.as_deref(), new),
        (Some(old), None) => normalize(&old.join(stored)).and_then(|p| p.to_str().map(str::to_string)),
        (None, None) => None,
    };
    crate::kept_pages::rewrite_paths(font, moved);
    rewrite_image_paths(font, |stored| {
        if stored.is_empty() || stored.contains('\0') || (from.in_ufo && !crate::image_carry::on_disk(stored)) {
            return None;
        }
        let moved = moved(stored).unwrap_or_else(|| stored.to_string());
        Some(if to.in_ufo { crate::image_carry::disk_path(moved) } else { moved })
    });
}

/// Gives every image path of `font` the path `rewrite` makes of it; `None` keeps it. Returns how many changed.
fn rewrite_image_paths(font: &mut glyphcraft_model::Font, rewrite: impl Fn(&str) -> Option<String>) -> usize {
    let mut changed = 0;
    for i in 0..font.glyphs.as_arcs().len() {
        // Only glyphs with images are copied for editing.
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(has_image)) {
            continue;
        }
        let in_ufo = font.glyphs.as_arcs().get(i).map(|g| crate::image_carry::stored(font, g)).unwrap_or_default();
        let Some(mut glyph) = font.glyphs.get_mut_at(i) else { continue };
        for layer in glyph.layers.iter_mut().filter(|l| has_image(l)) {
            let master = layer.master.clone();
            for image in images_mut(layer) {
                if let Some(stored) = &image.path
                    && !in_ufo.contains_key(&(master.clone(), stored.clone()))
                    && let Some(rebased) = rewrite(stored)
                    && rebased != *stored
                {
                    image.path = Some(rebased);
                    changed += 1;
                }
            }
        }
    }
    changed
}

/// `font` with its image paths rewritten from `old_path`'s folder to `new_path`'s, for a font kept
/// from before a save into another folder (an undo step, a batch's starting point). The same
/// font when nothing changes. In a document of the UFO family (`ufo`), a font read from a UFO
/// names its images by file name inside its own `images/` folder, so those names never change.
pub fn rebased(font: Arc<glyphcraft_model::Font>, old_path: Option<&Path>, new_path: Option<&Path>, ufo: bool) -> Arc<glyphcraft_model::Font> {
    let Some(new_path) = new_path else { return font };
    if old_path == Some(new_path) {
        return font;
    }
    let in_ufo = ufo && glyphcraft_model::is_ufo_family(font.source.format);
    let mut copy = glyphcraft_model::Font::clone(&font);
    if rebase(&mut copy, old_path, new_path, in_ufo) == 0 { font } else { Arc::new(copy) }
}

/// [`rebased`], for a font that comes back into its document. Out of a UFO (`ufo` is false) nothing looks for images in `images/`, so a
/// font that names some there, kept from before the document was saved in another format, holds them itself then.
pub fn brought_back(font: Arc<glyphcraft_model::Font>, old_path: Option<&Path>, new_path: Option<&Path>, ufo: bool) -> Arc<glyphcraft_model::Font> {
    let moved = new_path.is_some() && old_path != new_path;
    let font = rebased(font, old_path, new_path, ufo);
    if ufo || !moved || !glyphcraft_model::is_ufo_family(font.source.format) {
        return font;
    }
    let mut out: Option<glyphcraft_model::Font> = None;
    let mut held = std::collections::HashMap::new();
    for (i, glyph) in font.glyphs.as_arcs().iter().enumerate() {
        let mut renames = std::collections::HashMap::new();
        for (image, key) in crate::image_carry::stored(&font, glyph) {
            let Some(bytes) = font.files.0.get(&key).filter(|_| !key.starts_with(crate::links::PACKED)) else { continue };
            let out = out.get_or_insert_with(|| glyphcraft_model::Font::clone(&font));
            let path = held.entry(key).or_insert_with_key(|key| crate::links::hold(out, key, bytes));
            renames.insert(image, path.clone());
        }
        if let Some(out) = &mut out {
            crate::image_carry::rename(out, i, &renames);
        }
    }
    let Some(mut out) = out else { return font };
    Arc::make_mut(&mut out.files).0.retain(|path, _| !held.contains_key(path));
    Arc::new(out)
}

/// Whether `layer` holds a placed image, an image shape, or either in its background.
pub(crate) fn has_image(layer: &Layer) -> bool {
    let shapes = |s: &[Shape]| s.iter().any(|s| matches!(s, Shape::Image(_)));
    layer.info.image.is_some() || shapes(&layer.shapes) || layer.info.background.as_ref().is_some_and(|b| b.image.is_some() || shapes(&b.shapes))
}

/// Every image of `layer`: the placed image, the background's, and image shapes on both sides.
pub fn images_of(layer: &Layer) -> Vec<&glyphcraft_model::Image> {
    fn shape_image(s: &Shape) -> Option<&glyphcraft_model::Image> {
        match s {
            Shape::Image(i) => Some(&**i),
            _ => None,
        }
    }
    let info = &*layer.info;
    let background = info.background.iter().flat_map(|b| b.image.iter().chain(b.shapes.iter().filter_map(shape_image)));
    info.image.iter().chain(background).chain(layer.shapes.iter().filter_map(shape_image)).collect()
}

/// [`images_of`], to change them.
pub(crate) fn images_mut(layer: &mut Layer) -> Vec<&mut glyphcraft_model::Image> {
    fn shape_image(s: &mut Shape) -> Option<&mut glyphcraft_model::Image> {
        match s {
            Shape::Image(i) => Some(&mut **i),
            _ => None,
        }
    }
    let mut out = Vec::new();
    let info = &mut *layer.info;
    out.extend(info.image.as_mut());
    if let Some(b) = info.background.as_mut() {
        out.extend(b.image.as_mut());
        out.extend(b.shapes.iter_mut().filter_map(shape_image));
    }
    out.extend(layer.shapes.iter_mut().filter_map(shape_image));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn paths_are_rewritten_relative_to_the_new_folder() {
        let new = Path::new("/fonts/Sans");
        assert_eq!(relative_to("/fonts/Sans/images/A.png", None, new).as_deref(), Some("images/A.png"));
        assert_eq!(relative_to("/scans/A.png", None, new).as_deref(), Some("../../scans/A.png"));
        assert_eq!(relative_to("images/A.png", Some(Path::new("/old")), new).as_deref(), Some("../../old/images/A.png"));
        assert_eq!(relative_to("../x/./A.png", Some(Path::new("/fonts/Sans/sub")), new).as_deref(), Some("x/A.png"));
        // Not usable: relative with no old folder, climbing above the root, empty, the folder.
        assert_eq!(relative_to("A.png", None, new), None);
        assert_eq!(relative_to("/../A.png", None, new), None);
        assert_eq!(relative_to("", None, new), None);
        assert_eq!(relative_to("/fonts/Sans", None, new), None);
    }

    #[test]
    fn network_and_device_paths_are_refused_with_a_message() {
        let store = FsAssets::new(Some(std::env::temp_dir()), Arc::new(ByteCache::default()));
        for stored in [r"\\host\share\A.png", "//host/share/A.png", r"\\?\C:\A.png", r"\\.\PhysicalDrive0", r"/\host\A.png", r"\/host/A.png"] {
            assert_eq!(store.resolve(stored), None, "{stored}");
            assert!(!store.exists(stored), "{stored}");
            match store.read(stored) {
                Err(AssetError::Unreadable { message, .. }) => assert!(message.contains("network and device"), "{stored}: {message}"),
                other => panic!("{stored}: {other:?}"),
            }
        }
        // An absolute path and one that climbs out of the folder are still resolved.
        assert!(store.resolve("../A.png").is_some());
        let absolute = std::env::temp_dir().join("A.png");
        assert_eq!(store.resolve(absolute.to_str().unwrap()), Some(absolute.clone()));
    }

    #[test]
    fn the_cache_evicts_the_least_recently_used_file() {
        let cache = ByteCache { limit: Some(1_000), ..ByteCache::default() };
        let chunk = 500;
        let key = |n: &str| (PathBuf::from(n), 1);
        cache.put(key("a"), vec![0u8; chunk].into());
        cache.put(key("b"), vec![0u8; chunk].into());
        assert!(cache.get(&key("a")).is_some());
        cache.put(key("c"), vec![0u8; 16].into());
        assert!(cache.get(&key("b")).is_none(), "b was used least recently");
        assert!(cache.get(&key("a")).is_some() && cache.get(&key("c")).is_some());
        assert!(cache.len_bytes() <= 1_000);
        // A newer version of a file replaces the older one.
        cache.put((PathBuf::from("a"), 2), vec![1u8; 4].into());
        assert!(cache.get(&key("a")).is_none());
    }
}
