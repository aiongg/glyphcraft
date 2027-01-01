//! The folder of copies of unsaved work, and the lock that keeps two runs apart.
//!
//! A copy is `<key>.<extension>` and a sidecar `<key>.json` that says what it is, both written atomically, the copy
//! first. A new document's key is `doc-<run>-<id>`, `<run>` unique to the process; a recovered document takes the key
//! it was loaded from, so its next copies replace that one. Each run holds an exclusive lock on an `instance-*.lock`
//! file in the folder and records its name in every sidecar it writes, so a run lists only the copies of runs that are
//! gone; a run that recovers a copy writes its own name into the sidecar first, and only one run at a time does so. The
//! folder is private to its owner (mode 0700 on Unix). The layout is the one the suite's other apps use.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::{Duration, SystemTime};

use glyphcraft_format::FormatError;
use glyphcraft_model::SourceFormat;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::OpenedThrough;

/// The folder's name.
pub const FOLDER: &str = "Recovery";
/// Largest sidecar read.
const MAX_SIDECAR: u64 = 1 << 24;
/// A temporary file of an interrupted write is removed, as a run starts, once nothing was written to it for this long. A
/// write of another run goes on all the time.
const ORPHAN_AGE: Duration = Duration::from_secs(10 * 60);
/// The lock file a run holds while it takes or removes a leftover.
const TAKING: &str = "taking.lock";
/// How often, and after what pause, a run tries for [`TAKING`].
const TAKING_TRIES: u32 = 50;
const TAKING_PAUSE: Duration = Duration::from_millis(10);
/// Most entries of the folder looked at.
const MAX_ENTRIES: usize = 100_000;

/// What the sidecar says about a copy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    /// The document's title.
    pub name: String,
    /// The file it was opened from or last saved to.
    pub original: Option<PathBuf>,
    /// The format of the document's file; `None` for a project. This record and the next count as none when they make
    /// no sense, so the rest of the sidecar is still read.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "read_format", serialize_with = "write_format")]
    pub format: Option<SourceFormat>,
    /// The format module `original` was opened through.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "or_none")]
    pub through: Option<OpenedThrough>,
    /// The copy's extension, without the dot.
    pub extension: String,
    /// The revision the copy holds.
    pub revision: u64,
    /// The copy needs a password to open.
    #[serde(default)]
    pub protected: bool,
    /// The checksums of the images the font holds, which lie beside the copies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<String>,
}

/// A copy an earlier run left.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The file stem the copy and its sidecar share.
    pub key: String,
    pub meta: Meta,
    /// When the copy was written: its sidecar's modification time.
    pub saved: SystemTime,
    /// The copy.
    pub path: PathBuf,
}

/// How the sidecar names the format of a font that is a folder, which the model gives no name.
const FOLDER_FORMAT: &str = "nativeFolder";

fn write_format<S: Serializer>(format: &Option<SourceFormat>, to: S) -> Result<S::Ok, S::Error> {
    match format {
        Some(SourceFormat::NativeFolder) => to.serialize_str(FOLDER_FORMAT),
        format => format.serialize(to),
    }
}

fn read_format<'de, D: Deserializer<'de>>(from: D) -> Result<Option<SourceFormat>, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    if value.as_str() == Some(FOLDER_FORMAT) {
        return Ok(Some(SourceFormat::NativeFolder));
    }
    Ok(serde_json::from_value(value).ok())
}

fn or_none<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(value).ok())
}

#[derive(Serialize, Deserialize)]
struct Sidecar {
    #[serde(flatten)]
    meta: Meta,
    #[serde(default)]
    instance: Option<String>,
    /// The copy it was written for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    copy: Option<Written>,
}

/// A copy as it was when its sidecar was written. A run that ended between the two left one that the sidecar tells nothing of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Written {
    size: u64,
    seconds: u64,
    nanos: u32,
}

impl Written {
    fn of(path: &Path) -> Option<Written> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        let since = meta.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        Some(Written { size: meta.len(), seconds: since.as_secs(), nanos: since.subsec_nanos() })
    }
}

/// The copies of one run.
pub struct Store {
    dir: PathBuf,
    run: String,
    adopted: Mutex<HashMap<u64, String>>,
    /// The name of this run's lock file.
    instance: String,
    lock: std::fs::File,
}

impl Store {
    /// Opens the folder `dir` (made if missing) and takes this run's lock in it.
    pub fn open(dir: impl Into<PathBuf>) -> std::io::Result<Store> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static OPENED: AtomicU64 = AtomicU64::new(0);
        let dir = dir.into();
        create_private_dir(&dir)?;
        let n = OPENED.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        // The time is in the name: a new process can get the process id of a crashed one.
        let run = format!("{nanos:x}_{pid:x}_{n:x}");
        let instance = format!("instance-{nanos:x}-{pid:x}-{n:x}.lock");
        let path = dir.join(&instance);
        let lock = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path)?;
        if let Err(e) = lock.try_lock() {
            let _ = std::fs::remove_file(&path);
            return Err(match e {
                std::fs::TryLockError::Error(e) => e,
                std::fs::TryLockError::WouldBlock => std::io::Error::new(std::io::ErrorKind::WouldBlock, "the lock of this run is held"),
            });
        }
        let store = Store { dir, run, adopted: Mutex::new(HashMap::new()), instance, lock };
        sweep_temporary(&store.dir);
        Ok(store)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The key document `id` is copied under.
    pub fn key(&self, id: u64) -> String {
        let adopted = self.adopted.lock().unwrap_or_else(PoisonError::into_inner);
        adopted.get(&id).cloned().unwrap_or_else(|| format!("doc-{}-{id}", self.run))
    }

    /// Writes document `id`'s copy in place of its last one, which stays until `content` has written the new one whole.
    pub fn write(&self, id: u64, meta: &Meta, content: impl FnOnce(&mut dyn Write) -> Result<u64, FormatError>) -> Result<(), FormatError> {
        create_private_dir(&self.dir)?;
        let key = self.key(id);
        let mut meta = meta.clone();
        meta.extension = clean_extension(&meta.extension);
        let copy = self.dir.join(format!("{key}.{}", meta.extension));
        glyphcraft_format::stage(&copy, content)?;
        let json =
            serde_json::to_vec(&Sidecar { meta, instance: Some(self.instance.clone()), copy: Written::of(&copy) }).map_err(std::io::Error::other)?;
        Ok(craft_atomic::atomic_write(&self.dir.join(format!("{key}.json")), &json)?)
    }

    /// Removes document `id`'s copy: it was saved or closed.
    pub fn discard(&self, id: u64) -> std::io::Result<()> {
        let adopted = self.adopted.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
        let key = adopted.unwrap_or_else(|| format!("doc-{}-{id}", self.run));
        remove_key(&self.dir, &key)
    }

    /// The copies of runs that are gone, newest first. A copy whose sidecar cannot be read is listed under its key,
    /// unless it may be a first write in progress.
    pub fn leftovers(&self) -> Vec<Entry> {
        let Ok(read) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut keys: HashMap<String, Vec<(String, PathBuf)>> = HashMap::new();
        for e in read.flatten().take(MAX_ENTRIES) {
            let Ok(name) = e.file_name().into_string() else { continue };
            let Some((stem, ext)) = name.split_once('.') else { continue };
            if stem.is_empty() || ext == "lock" || clean_key(stem) != stem {
                continue;
            }
            keys.entry(stem.to_owned()).or_default().push((ext.to_owned(), e.path()));
        }
        let mut out = Vec::new();
        for (key, files) in keys {
            let sidecar = files.iter().find(|(ext, _)| ext == "json").map(|(_, p)| p);
            let copies: Vec<&(String, PathBuf)> = files.iter().filter(|(ext, _)| ext != "json").collect();
            let parsed = sidecar.and_then(|p| read_sidecar(p));
            if let Some((side, _)) = &parsed
                && side.instance.as_deref().is_some_and(|i| i == self.instance || self.held_by_another(i))
            {
                continue;
            }
            let entry = match parsed {
                Some((side, saved)) => {
                    let wanted = format!("{key}.{}", side.meta.extension);
                    let path = copies
                        .iter()
                        .map(|(_, p)| p)
                        .find(|p| p.file_name().is_some_and(|n| *n == *wanted))
                        .or_else(|| copies.first().map(|(_, p)| p));
                    path.map(|path| Entry { key, meta: side.meta, saved, path: path.clone() })
                }
                None if self.owns_key(&key) || self.other_run_alive() => None,
                None => copies.first().map(|(ext, path)| {
                    let saved = std::fs::metadata(path).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
                    let meta = Meta {
                        name: key.clone(),
                        original: None,
                        format: None,
                        through: None,
                        extension: ext.clone(),
                        revision: 0,
                        protected: false,
                        pictures: Vec::new(),
                    };
                    Entry { key: key.clone(), meta, saved, path: path.clone() }
                }),
            };
            out.extend(entry);
        }
        out.sort_by(|a, b| b.saved.cmp(&a.saved).then_with(|| a.key.cmp(&b.key)));
        out
    }

    /// The images the copies with `extension` name, also those of runs that are gone. `None` when that can't be said of all: the
    /// folder or a sidecar can't be read, or a copy is not the one its sidecar was written for.
    pub(super) fn pictures(&self, extension: &str) -> Option<HashSet<String>> {
        let mut out = HashSet::new();
        for (at, file) in std::fs::read_dir(&self.dir).ok()?.enumerate() {
            let path = file.ok().filter(|_| at < MAX_ENTRIES)?.path();
            if path.extension().is_some_and(|x| x == extension) {
                let (side, _) = read_sidecar(&path.with_extension("json"))?;
                side.copy.filter(|copy| Written::of(&path).as_ref() == Some(copy))?;
                out.extend(side.meta.pictures);
            }
        }
        Some(out)
    }

    /// Whether this run writes `key`: a new document's or an adopted one.
    fn owns_key(&self, key: &str) -> bool {
        let adopted = self.adopted.lock().unwrap_or_else(PoisonError::into_inner);
        key.starts_with(&format!("doc-{}-", self.run)) || adopted.values().any(|k| k == key)
    }

    /// Whether another run holds its lock in this folder.
    pub(super) fn other_run_alive(&self) -> bool {
        let Ok(read) = std::fs::read_dir(&self.dir) else { return false };
        let names: Vec<String> = read.flatten().take(MAX_ENTRIES).filter_map(|e| e.file_name().into_string().ok()).collect();
        names.iter().any(|n| n.starts_with("instance-") && n.ends_with(".lock") && *n != self.instance && self.held_by_another(n))
    }

    /// Whether `instance`, a name read from an untrusted sidecar, is the lock of another run that is still alive. A lock
    /// nobody holds is a crash's leftover and is removed.
    fn held_by_another(&self, instance: &str) -> bool {
        let plain = instance.starts_with("instance-")
            && instance.ends_with(".lock")
            && instance.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
            && !instance.contains("..");
        if !plain {
            return false;
        }
        let path = self.dir.join(instance);
        let Ok(file) = std::fs::OpenOptions::new().read(true).write(true).open(&path) else { return false };
        match file.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => true,
            Ok(()) => {
                let _ = file.unlock();
                drop(file);
                let _ = std::fs::remove_file(&path);
                false
            }
            // A file system without locks: offered, as if that run were gone.
            Err(std::fs::TryLockError::Error(_)) => false,
        }
    }

    /// Document `id` was recovered from `entry`: its copies go under that key from now on, and the sidecar names this run
    /// at once, so that no other run takes the same copy. `false` when another run has it, or when that could not be
    /// settled: the document's copies then go under a key of its own, and `entry` stays as it is.
    pub fn adopt(&self, id: u64, entry: &Entry) -> bool {
        let Ok(_alone) = self.take_alone() else { return false };
        if clean_key(&entry.key) != entry.key || self.taken_by_another(&entry.key) {
            return false;
        }
        // The copy stays the one the sidecar was written for, or not.
        let copy = read_sidecar(&self.dir.join(format!("{}.json", entry.key))).and_then(|(side, _)| side.copy);
        let side = Sidecar { meta: entry.meta.clone(), instance: Some(self.instance.clone()), copy };
        let written = serde_json::to_vec(&side)
            .map_err(std::io::Error::other)
            .and_then(|json| craft_atomic::atomic_write(&self.dir.join(format!("{}.json", entry.key)), &json));
        if written.is_err() {
            return false;
        }
        self.adopted.lock().unwrap_or_else(PoisonError::into_inner).insert(id, entry.key.clone());
        true
    }

    /// Removes a leftover, unless another run has recovered it since it was listed.
    pub fn remove(&self, entry: &Entry) -> std::io::Result<()> {
        if clean_key(&entry.key) != entry.key {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "the name of a copy has path parts"));
        }
        let _alone = self.take_alone()?;
        if self.taken_by_another(&entry.key) { Ok(()) } else { remove_key(&self.dir, &entry.key) }
    }

    /// Whether the sidecar of `key` names another run that is still alive.
    fn taken_by_another(&self, key: &str) -> bool {
        read_sidecar(&self.dir.join(format!("{key}.json")))
            .and_then(|(side, _)| side.instance)
            .is_some_and(|i| i != self.instance && self.held_by_another(&i))
    }

    /// Keeps every other run from taking or removing a leftover until the result is dropped. The lock is held for one
    /// small write; a run that holds it longer hangs, and waiting for it would hang this one.
    fn take_alone(&self) -> std::io::Result<std::fs::File> {
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(self.dir.join(TAKING))?;
        for _ in 0..TAKING_TRIES {
            match file.try_lock() {
                Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(TAKING_PAUSE),
                // A file system without locks: as if this run were the only one.
                Ok(()) | Err(std::fs::TryLockError::Error(_)) => return Ok(file),
            }
        }
        Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "another run is taking a copy of unsaved work"))
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = self.lock.unlock();
        let _ = std::fs::remove_file(self.dir.join(&self.instance));
    }
}

fn read_sidecar(path: &Path) -> Option<(Sidecar, SystemTime)> {
    let meta = std::fs::symlink_metadata(path).ok().filter(|m| m.is_file() && m.len() <= MAX_SIDECAR)?;
    let side: Sidecar = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    Some((side, meta.modified().ok()?))
}

/// ASCII letters and digits of `extension`; `bin` when none.
fn clean_extension(extension: &str) -> String {
    let s: String = extension.chars().filter(char::is_ascii_alphanumeric).collect();
    if s.is_empty() { "bin".into() } else { s }
}

/// `key` with everything but ASCII letters, digits, `-` and `_` replaced by `_`; `untitled` when empty.
pub fn clean_key(key: &str) -> String {
    let s: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if s.is_empty() { "untitled".into() } else { s }
}

/// Removes every file of `key`: the copy, whatever its extension, and the sidecar.
fn remove_key(dir: &Path, key: &str) -> std::io::Result<()> {
    let mut result = Ok(());
    for e in std::fs::read_dir(dir)?.flatten().take(MAX_ENTRIES) {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.split_once('.').is_some_and(|(stem, ext)| stem == key && ext != "lock")
            && let Err(err) = std::fs::remove_file(e.path())
            && err.kind() != std::io::ErrorKind::NotFound
        {
            result = Err(err);
        }
    }
    result
}

pub(super) fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Removes the temporary files of interrupted writes that were last touched [`ORPHAN_AGE`] ago or longer.
fn sweep_temporary(dir: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for e in read.flatten().take(MAX_ENTRIES) {
        let temporary = e.file_name().to_str().is_some_and(|n| n.starts_with('.') && n.ends_with(".craft_tmp"));
        let old = e
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= ORPHAN_AGE);
        if temporary && old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}
