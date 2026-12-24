//! Earlier versions of a document's file, kept beside the recovery folder.
//!
//! With the user setting `user.useVersions` on, each save of a document that has a file first keeps what the file held
//! (read as a font and stored in the native format, whatever format the file has). `file.listVersions` lists them,
//! `file.revertTo` opens one as unsaved changes. A version is never written into the user's own file.
//!
//! Layout: `<folder>/<document key>/<milliseconds>-<number>.glyphcraft`, where the key is a hash of the file's path.
//! A version's id is `<document key>/<name without extension>`. Past [`Limits`] the oldest versions of a document are
//! removed. Only plain files this module names are read, listed or removed; never a link, nor anything else.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use glyphcraft_model::Font;

/// The folder's name, beside the recovery folder.
pub const FOLDER: &str = "Versions";
/// The extension of a version, without the dot.
pub const EXTENSION: &str = "glyphcraft";
/// Most files of one document's folder looked at.
const MAX_ENTRIES: usize = 10_000;

/// How much of a document's history is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Most versions.
    pub count: usize,
    /// Most bytes of all versions of a document.
    pub bytes: u64,
    /// Oldest age of a version, in seconds.
    pub age: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { count: 20, bytes: 256 << 20, age: 90 * 24 * 60 * 60 }
    }
}

/// A kept version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// Names the version to `file.revertTo`.
    pub id: String,
    /// When it was kept, in seconds since 1970.
    pub saved: u64,
    pub bytes: u64,
}

/// The versions folder that goes with the recovery folder `recovery`.
pub fn folder_beside(recovery: &Path) -> Option<PathBuf> {
    Some(recovery.parent()?.join(FOLDER))
}

/// The folder name of a document's versions: a hash of its path.
pub fn document_key(path: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.to_string_lossy().bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The milliseconds in a version's file stem (`<milliseconds>-<number>`), `None` for any other name.
fn stem_millis(stem: &str) -> Option<u64> {
    let (ms, n) = stem.split_once('-')?;
    let plain = |s: &str| !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit());
    (plain(ms) && plain(n)).then(|| ms.parse().ok())?
}

/// Whether `key` is a document key.
fn is_key(key: &str) -> bool {
    key.len() == 16 && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The versions of the document at `path`, newest first.
pub fn list(dir: &Path, path: &Path) -> Vec<Version> {
    let key = document_key(path);
    list_key(&dir.join(&key), &key)
}

fn list_key(folder: &Path, key: &str) -> Vec<Version> {
    let Ok(read) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut out = Vec::new();
    for e in read.flatten().take(MAX_ENTRIES) {
        let Ok(name) = e.file_name().into_string() else { continue };
        let Some(stem) = name.strip_suffix(&format!(".{EXTENSION}")) else { continue };
        let Some(ms) = stem_millis(stem) else { continue };
        let Ok(meta) = std::fs::symlink_metadata(e.path()) else { continue };
        if meta.is_file() {
            out.push((stem.to_owned(), Version { id: format!("{key}/{stem}"), saved: ms / 1000, bytes: meta.len() }));
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out.into_iter().map(|(_, v)| v).collect()
}

/// Keeps `font` as a new version of the document at `path`, then removes what the limits no longer allow.
pub fn keep(dir: &Path, path: &Path, font: &Font, limits: &Limits) -> Result<(), String> {
    keep_at(dir, path, font, limits, now_millis())
}

/// [`keep`] with the time in milliseconds given.
pub fn keep_at(dir: &Path, path: &Path, font: &Font, limits: &Limits, now: u64) -> Result<(), String> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let bytes = crate::recovery::encode(font)?;
    let folder = dir.join(document_key(path));
    std::fs::create_dir_all(&folder).map_err(|e| format!("cannot make {}: {e}", folder.display()))?;
    let n = NUMBER.fetch_add(1, Ordering::Relaxed) % 1_000_000;
    let file = folder.join(format!("{now:013}-{n:06}.{EXTENSION}"));
    craft_atomic::atomic_write(&file, &bytes).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    prune(&folder, limits, now);
    Ok(())
}

/// Removes the versions in `folder` that are too old, too many, or past the byte limit (oldest first). The newest
/// version always stays.
fn prune(folder: &Path, limits: &Limits, now: u64) {
    let key = folder.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
    let versions = list_key(folder, &key);
    let mut total = 0u64;
    for (at, v) in versions.iter().enumerate() {
        total = total.saturating_add(v.bytes);
        let too_old = now / 1000 > v.saved && now / 1000 - v.saved > limits.age;
        if at > 0 && (too_old || at >= limits.count || total > limits.bytes) {
            let _ = std::fs::remove_file(file_of(folder, &v.id));
        }
    }
}

fn file_of(folder: &Path, id: &str) -> PathBuf {
    let stem = id.rsplit_once('/').map_or(id, |(_, s)| s);
    folder.join(format!("{stem}.{EXTENSION}"))
}

/// The file of version `id`. Refuses an id that is not one this module made, a link, and anything but a plain file.
pub fn path_of(dir: &Path, id: &str) -> Result<PathBuf, String> {
    let (key, stem) = id.split_once('/').ok_or("that is not the id of a version")?;
    if !is_key(key) || stem_millis(stem).is_none() {
        return Err("that is not the id of a version".into());
    }
    let file = dir.join(key).join(format!("{stem}.{EXTENSION}"));
    let meta = std::fs::symlink_metadata(&file).map_err(|_| "there is no such version".to_string())?;
    if !meta.is_file() {
        return Err("that version is not a plain file".into());
    }
    if meta.len() > glyphcraft_format::MAX_BYTES as u64 {
        return Err("that version is too large".into());
    }
    Ok(file)
}

/// The bytes of version `id`, refused as [`path_of`] does.
pub fn read(dir: &Path, id: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path_of(dir, id)?).map_err(|e| format!("cannot read the version: {e}"))
}

impl crate::Session {
    /// Sets the folder earlier versions of saved files are kept in ([`folder_beside`] of the recovery folder); `None`
    /// keeps none (tests, the browser).
    pub fn set_versions_dir(&mut self, dir: Option<PathBuf>) {
        self.versions_dir = dir;
    }

    /// The folder versions are kept in, whatever the setting says: earlier versions stay listed and open when it is turned
    /// off.
    pub(crate) fn versions_dir_any(&self) -> Option<&Path> {
        self.versions_dir.as_deref()
    }

    /// The earlier versions of the active document's file, newest first, each with the file it is kept in: a window
    /// reads one on a thread of its own. Empty for a document without a file.
    pub fn kept_versions(&self) -> Vec<(Version, PathBuf)> {
        let path = self.active().and_then(|d| d.path.as_deref());
        let Some((dir, path)) = self.versions_dir_any().zip(path) else { return Vec::new() };
        let folder = dir.join(document_key(path));
        list(dir, path)
            .into_iter()
            .map(|v| {
                let file = file_of(&folder, &v.id);
                (v, file)
            })
            .collect()
    }

    /// The folder versions are kept in, when the user setting `user.useVersions` is on and there is one.
    pub(crate) fn versions_folder(&self) -> Option<&Path> {
        self.versions_dir.as_deref().filter(|_| self.settings().get_bool("user.useVersions").unwrap_or(false))
    }
}
