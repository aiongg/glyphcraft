//! Part of `versions`: what only this area uses of it.

pub use glyphcraft_engine_base::versions::*;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use glyphcraft_model::Font;

/// The folder's name, beside the recovery folder.
pub const FOLDER: &str = "Versions";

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

/// The versions folder that goes with the recovery folder `recovery`.
pub fn folder_beside(recovery: &Path) -> Option<PathBuf> {
    Some(recovery.parent()?.join(FOLDER))
}

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Whether `key` is a document key.
fn is_key(key: &str) -> bool {
    key.len() == 16 && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Keeps `font` as a new version of the document at `path`, then removes what the limits no longer allow.
pub fn keep(dir: &Path, path: &Path, font: &Font, limits: &Limits) -> Result<(), String> {
    keep_at(dir, path, font, limits, now_millis())
}

/// [`keep`] with the time in milliseconds given.
pub fn keep_at(dir: &Path, path: &Path, font: &Font, limits: &Limits, now: u64) -> Result<(), String> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let folder = dir.join(document_key(path));
    std::fs::create_dir_all(&folder).map_err(|e| format!("cannot make {}: {e}", folder.display()))?;
    let n = NUMBER.fetch_add(1, Ordering::Relaxed) % 1_000_000;
    let file = folder.join(format!("{now:013}-{n:06}.{EXTENSION}"));
    glyphcraft_format::stage(&file, |out| glyphcraft_format::write_to(font, out)).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    // The version is listed by the time its content was saved, not the time it was replaced.
    if let Some(was) = crate::io::stamp(path).and_then(|stamp| stamp.modified()) {
        let _ = std::fs::File::options().write(true).open(&file).and_then(|kept| kept.set_modified(was));
    }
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
        // By the time it was kept: a file saved long ago still gets its full days.
        let kept = v.id.rsplit_once('/').and_then(|(_, stem)| stem_millis(stem)).map_or(v.saved, |ms| ms / 1000);
        let too_old = now / 1000 > kept && now / 1000 - kept > limits.age;
        if at > 0 && (too_old || at >= limits.count || total > limits.bytes) {
            let _ = std::fs::remove_file(file_of(folder, &v.id));
        }
    }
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
