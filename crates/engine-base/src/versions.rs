//! Earlier versions of a document's file, kept beside the recovery folder.
//!
//! With the user setting `user.useVersions` on, or always where the host asks for it, each save of a document that has a file first keeps what the file held
//! (read as a font and stored in the native format, whatever format the file has). `file.listVersions` lists them,
//! `file.revertTo` opens one as unsaved changes. A version is never written into the user's own file.
//!
//! Layout: `<folder>/<document key>/<milliseconds>-<number>.glyphcraft`, where the key is a hash of the file's path.
//! A version's id is `<document key>/<name without extension>`. Past [`Limits`] the oldest versions of a document are
//! removed. Only plain files this module names are read, listed or removed; never a link, nor anything else.

use std::path::{Path, PathBuf};

/// The extension of a version, without the dot.
pub const EXTENSION: &str = "glyphcraft";
/// Most files of one document's folder looked at.
const MAX_ENTRIES: usize = 10_000;

/// A kept version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// Names the version to `file.revertTo`.
    pub id: String,
    /// When its content was saved, in seconds since 1970.
    pub saved: u64,
    pub bytes: u64,
}

/// The folder name of a document's versions: a hash of its path.
pub fn document_key(path: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.to_string_lossy().bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The milliseconds in a version's file stem (`<milliseconds>-<number>`), `None` for any other name.
pub fn stem_millis(stem: &str) -> Option<u64> {
    let (ms, n) = stem.split_once('-')?;
    let plain = |s: &str| !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit());
    (plain(ms) && plain(n)).then(|| ms.parse().ok())?
}

/// The versions of the document at `path`, newest first.
pub fn list(dir: &Path, path: &Path) -> Vec<Version> {
    let key = document_key(path);
    list_key(&dir.join(&key), &key)
}

pub fn list_key(folder: &Path, key: &str) -> Vec<Version> {
    let Ok(read) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut out = Vec::new();
    for e in read.flatten().take(MAX_ENTRIES) {
        let Ok(name) = e.file_name().into_string() else { continue };
        let Some(stem) = name.strip_suffix(&format!(".{EXTENSION}")) else { continue };
        let Some(ms) = stem_millis(stem) else { continue };
        let Ok(meta) = std::fs::symlink_metadata(e.path()) else { continue };
        if meta.is_file() {
            let written = meta.modified().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
            let saved = written.map_or(ms / 1000, |since| since.as_secs().min(ms / 1000));
            out.push((stem.to_owned(), Version { id: format!("{key}/{stem}"), saved, bytes: meta.len() }));
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out.into_iter().map(|(_, v)| v).collect()
}

pub fn file_of(folder: &Path, id: &str) -> PathBuf {
    let stem = id.rsplit_once('/').map_or(id, |(_, s)| s);
    folder.join(format!("{stem}.{EXTENSION}"))
}

impl crate::Session {
    /// Sets the folder earlier versions of saved files are kept in ([`folder_beside`] of the recovery folder); `None`
    /// keeps none (tests, the browser).
    pub fn set_versions_dir(&mut self, dir: Option<PathBuf>) {
        self.versions_dir = dir;
    }

    /// Saves keep versions whatever `user.useVersions` says. That setting also saves a document when it closes, which a host
    /// that asks about unsaved changes doesn't want.
    pub fn always_keep_versions(&mut self) {
        self.always_versions = true;
    }

    /// The folder versions are kept in, whatever the setting says: earlier versions stay listed and open when it is turned
    /// off.
    pub fn versions_dir_any(&self) -> Option<&Path> {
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

    /// The folder versions are kept in, when saves keep versions and there is one.
    pub fn versions_folder(&self) -> Option<&Path> {
        self.versions_dir.as_deref().filter(|_| self.always_versions || self.settings().get_bool("user.useVersions").unwrap_or(false))
    }
}
