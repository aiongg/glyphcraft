//! What this process may put on disk (rows `cli.global.dryRun`, `.overwrite`, `.stdinStdout`).
//! [`write_atomic`](crate::write_atomic), the staging of compiled fonts and the file helpers here
//! all ask this module, so one switch covers every writing path:
//!
//! - In a dry run ([`set_dry_run`]) nothing is created, changed or removed. What would be is
//!   recorded and [`planned`] lists it. A write that could not succeed (its folder is missing, a
//!   folder has its name, the file is read-only) still fails.
//! - With [`set_no_clobber`], a file or folder that exists and that this process did not write is
//!   not replaced.
//! - While a [`Protected`] lives, the files and folders it names are not written to.
//! - Each change of the disk is one that a failed run can take back ([`crate::rollback`]).
//! - A folder or file that is *held* ([`hold`]) never reaches the disk: what is written there stays in
//!   memory, and [`held`] gives it back. It carries working files through a dry run, and the
//!   command line's standard input and output through commands that read and write paths.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::FormatError;

/// Most entries [`planned`] lists; more are only counted.
pub const MAX_PLANNED: usize = 100_000;
/// Most bytes held in memory at once.
pub const MAX_HELD: usize = 1 << 30;
/// Most files held in memory at once.
pub const MAX_HELD_FILES: usize = 200_000;

/// What a dry run left undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Write,
    CreateFolder,
    Remove,
}

/// One change a dry run left undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    pub action: Action,
    pub path: PathBuf,
    /// The size of a file that would be written, where it is known.
    pub bytes: Option<usize>,
}

struct State {
    /// `None`: taken back.
    planned: Vec<Option<Planned>>,
    more: usize,
    /// Where each write is in `planned`.
    writes: BTreeMap<PathBuf, usize>,
    /// Where each folder that would be created is in `planned` (`None` past [`MAX_PLANNED`]).
    folders: BTreeMap<PathBuf, Option<usize>>,
    roots: Vec<PathBuf>,
    held: BTreeMap<PathBuf, Vec<u8>>,
    held_bytes: usize,
    /// What this process wrote, while no-clobber is on.
    own: BTreeSet<PathBuf>,
    /// What [`protect`] names, canonical.
    protected: Vec<PathBuf>,
}

static DRY_RUN: AtomicBool = AtomicBool::new(false);
static NO_CLOBBER: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<State> = Mutex::new(State {
    planned: Vec::new(),
    more: 0,
    writes: BTreeMap::new(),
    folders: BTreeMap::new(),
    roots: Vec::new(),
    held: BTreeMap::new(),
    held_bytes: 0,
    own: BTreeSet::new(),
    protected: Vec::new(),
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One spelling per place, so that a path given relative and absolute meet.
fn key(path: &Path) -> PathBuf {
    absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Whether `path` is absolute. In the browser that is a path that starts at the root, which
/// [`Path::is_absolute`] never says there.
pub fn is_absolute(path: &Path) -> bool {
    path.is_absolute() || (cfg!(target_arch = "wasm32") && path.has_root())
}

/// [`std::path::absolute`]. In the browser, where `std` refuses every path, a path that starts at
/// the root is absolute as it stands; there is no current folder, so a relative one is refused.
pub fn absolute(path: &Path) -> io::Result<PathBuf> {
    if cfg!(target_arch = "wasm32") && path.has_root() {
        return Ok(path.to_path_buf());
    }
    std::path::absolute(path)
}

impl State {
    fn push(&mut self, entry: Planned) -> Option<usize> {
        if self.planned.len() >= MAX_PLANNED {
            self.more = self.more.saturating_add(1);
            return None;
        }
        self.planned.push(Some(entry));
        Some(self.planned.len().saturating_sub(1))
    }

    fn forget(&mut self, at: Option<usize>) {
        if let Some(slot) = at.and_then(|i| self.planned.get_mut(i)) {
            *slot = None;
        }
    }

    fn is_held(&self, key: &Path) -> bool {
        self.roots.iter().any(|r| key.starts_with(r))
    }

    fn drop_held(&mut self, under: &Path) {
        let gone: Vec<PathBuf> = self.held.keys().filter(|k| k.starts_with(under)).cloned().collect();
        for k in gone {
            let bytes = self.held.remove(&k).map_or(0, |b| b.len());
            self.held_bytes = self.held_bytes.saturating_sub(bytes);
        }
    }

    fn is_dir(&self, key: &Path) -> bool {
        self.folders.contains_key(key) || self.is_held(key) || key.is_dir()
    }
}

/// Turns the dry run on or off for the whole process.
pub fn set_dry_run(on: bool) {
    DRY_RUN.store(on, Ordering::Relaxed);
}

/// Whether the process is in a dry run.
pub fn dry_run() -> bool {
    DRY_RUN.load(Ordering::Relaxed)
}

/// Refuses, for the whole process, to replace a file or folder that another process wrote.
pub fn set_no_clobber(on: bool) {
    NO_CLOBBER.store(on, Ordering::Relaxed);
}

/// Whether [`set_no_clobber`] is on.
pub fn no_clobber() -> bool {
    NO_CLOBBER.load(Ordering::Relaxed)
}

/// What the dry run left undone, in order, and how many entries past [`MAX_PLANNED`] there were.
pub fn planned() -> (Vec<Planned>, usize) {
    let s = state();
    (s.planned.iter().flatten().cloned().collect(), s.more)
}

/// Whether what is written to `path` stays off the disk: a dry run, or a held place. The code that
/// stages files asks this before it creates a temporary one, and calls [`plan_write`] instead.
pub fn diverted(path: &Path) -> bool {
    dry_run() || (has_roots() && state().is_held(&key(path)))
}

static HAS_ROOTS: AtomicBool = AtomicBool::new(false);

fn has_roots() -> bool {
    HAS_ROOTS.load(Ordering::Relaxed)
}

/// Keeps what is written to `place` (a file, or anything under a folder) in memory until
/// [`release`].
pub fn hold(place: &Path) {
    HAS_ROOTS.store(true, Ordering::Relaxed);
    let key = key(place);
    let mut s = state();
    if !s.roots.contains(&key) {
        s.roots.push(key);
    }
}

/// Puts `bytes` at `place`, as a write there would, holding `place` unless a folder above it is
/// held already.
pub fn put_held(place: &Path, bytes: Vec<u8>) -> Result<(), FormatError> {
    let key = key(place);
    let mut s = state();
    store(&mut s, &key, bytes)?;
    if !s.is_held(&key) {
        HAS_ROOTS.store(true, Ordering::Relaxed);
        s.roots.push(key);
    }
    Ok(())
}

/// Drops what is held at `place` and under it, and ends every [`hold`] at or under it. A hold
/// above `place` stays, so a later write there is kept in memory again.
pub fn release_under(place: &Path) {
    let key = key(place);
    let mut s = state();
    s.roots.retain(|r| !r.starts_with(&key));
    s.drop_held(&key);
}

/// How deep [`holds_nothing`] looks.
const MAX_EMPTY_DEPTH: usize = 4;

/// Whether the folder `dir` holds no file but the partial ones of saves, those of a killed process too, which are nobody's.
pub fn holds_nothing(dir: &Path) -> bool {
    fn nothing_in(dir: &Path, depth: usize) -> bool {
        let nothing = |entry: io::Result<std::fs::DirEntry>| {
            let Ok(entry) = entry else { return false };
            let partial = || entry.file_name().to_str().is_some_and(crate::is_partial_name);
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => depth > 0 && nothing_in(&entry.path(), depth.saturating_sub(1)),
                Ok(kind) => kind.is_file() && partial(),
                Err(_) => false,
            }
        };
        std::fs::read_dir(dir).is_ok_and(|mut entries| entries.all(nothing))
    }
    nothing_in(dir, MAX_EMPTY_DEPTH)
}

/// Whether the folder `path` holds nothing a person would look for in it: nothing at all, or hidden entries such as `.git`.
pub fn is_free(path: &Path) -> bool {
    let hidden = |entry: io::Result<std::fs::DirEntry>| entry.is_ok_and(|entry| entry.file_name().to_string_lossy().starts_with('.'));
    holds_nothing(path) || std::fs::read_dir(path).is_ok_and(|mut entries| entries.all(hidden))
}

/// Whether a file is held at `path`.
pub fn held_file(path: &Path) -> bool {
    has_roots() && state().held.contains_key(&key(path))
}

/// Whether something is at `path`: on the disk, or held in memory.
pub fn exists(path: &Path) -> bool {
    path.exists() || held_file(path) || held_dir(path)
}

/// Whether some held file lies under the folder `path`.
pub fn held_dir(path: &Path) -> bool {
    if !has_roots() {
        return false;
    }
    let key = key(path);
    let s = state();
    // Paths order by component, so what lies under `key` follows it without a gap.
    s.held.range(key.clone()..).find(|(k, _)| **k != key).is_some_and(|(k, _)| k.starts_with(&key))
}

/// The files held under the folder `root`, by path relative to it with `/`. Names that are not
/// UTF-8 are left out.
pub fn held_under(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    if !has_roots() {
        return out;
    }
    let key = key(root);
    let s = state();
    for (k, bytes) in s.held.range(key.clone()..).take_while(|(k, _)| k.starts_with(&key)) {
        let Ok(rel) = k.strip_prefix(&key) else { continue };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let Some(rel) = rel.to_str() else { continue };
        out.insert(rel.replace('\\', "/"), bytes.clone());
    }
    out
}

/// Every held file at or under `prefix` (all of them without one), with its size, in path order.
pub fn held_files(prefix: Option<&Path>) -> Vec<(PathBuf, usize)> {
    if !has_roots() {
        return Vec::new();
    }
    let s = state();
    match prefix.map(key) {
        None => s.held.iter().map(|(k, b)| (k.clone(), b.len())).collect(),
        Some(key) => s.held.range(key.clone()..).take_while(|(k, _)| k.starts_with(&key)).map(|(k, b)| (k.clone(), b.len())).collect(),
    }
}

/// Ends [`hold`] and drops what it kept.
pub fn release(place: &Path) {
    let key = key(place);
    let mut s = state();
    s.roots.retain(|r| *r != key);
    s.drop_held(&key);
}

/// The bytes written to the held `path`.
pub fn held(path: &Path) -> Option<Vec<u8>> {
    if !has_roots() {
        return None;
    }
    state().held.get(&key(path)).cloned()
}

fn store(s: &mut State, key: &Path, bytes: Vec<u8>) -> Result<(), FormatError> {
    let before = s.held.get(key).map(Vec::len);
    if before.is_none() && s.held.len() >= MAX_HELD_FILES {
        return Err(FormatError::Io(format!("cannot keep {}: more than {MAX_HELD_FILES} files are held in memory", key.display())));
    }
    let before = before.unwrap_or(0);
    let total = s.held_bytes.saturating_sub(before).saturating_add(bytes.len());
    if total > MAX_HELD {
        return Err(FormatError::TooLarge(total));
    }
    s.held_bytes = total;
    s.held.insert(key.to_path_buf(), bytes);
    Ok(())
}

/// Records that `bytes` would be written to `path` (or keeps them, for a held path). Fails where
/// the write would: the folder is missing, a folder has that name, the file is read-only.
pub fn plan_write(path: &Path, bytes: &[u8]) -> Result<(), FormatError> {
    let key = key(path);
    let mut s = state();
    if s.is_held(&key) {
        return store(&mut s, &key, bytes.to_vec());
    }
    let cannot = |why: &str| FormatError::Io(format!("cannot write {}: {why}", path.display()));
    if path.is_dir() {
        return Err(cannot("it is a folder"));
    }
    if std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        return Err(cannot("it is read-only"));
    }
    record_write(&mut s, path, key, Some(bytes.len()))
}

/// Records that `path`, a folder (a UFO) with `bytes` of files, or a file whose size is not
/// known, would be written as a whole.
pub fn plan_whole(path: &Path, bytes: Option<usize>) -> Result<(), FormatError> {
    record_write(&mut state(), path, key(path), bytes)
}

/// [`plan_whole`] for a folder (a UFO) of `files`, by path relative to it with `/`. For a held path the files are kept,
/// and replace what is held there. All or nothing: when they do not fit, what was held stays.
pub fn plan_folder(path: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<(), FormatError> {
    let root = key(path);
    let mut s = state();
    if !s.is_held(&root) {
        drop(s);
        return plan_whole(path, Some(files.values().map(Vec::len).sum()));
    }
    let cannot = |why: &str| FormatError::Io(format!("cannot write {}: {why}", path.display()));
    if s.held.contains_key(&root) {
        return Err(cannot("it is a file"));
    }
    let plain = |rel: &str| Path::new(rel).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if let Some(rel) = files.keys().find(|rel| rel.is_empty() || !plain(rel)) {
        return Err(cannot(&format!("`{rel}` is not a path inside it")));
    }
    let before: Vec<(PathBuf, Vec<u8>)> = s.held.iter().filter(|(k, _)| k.starts_with(&root)).map(|(k, b)| (k.clone(), b.to_vec())).collect();
    s.drop_held(&root);
    for (rel, bytes) in files {
        if let Err(e) = store(&mut s, &root.join(rel), bytes.clone()) {
            s.drop_held(&root);
            for (k, b) in before {
                store(&mut s, &k, b)?;
            }
            return Err(e);
        }
    }
    Ok(())
}

fn record_write(s: &mut State, path: &Path, key: PathBuf, bytes: Option<usize>) -> Result<(), FormatError> {
    if let Some(folder) = key.parent()
        && !s.is_dir(folder)
    {
        return Err(FormatError::Io(format!("cannot write {}: the folder {} does not exist", path.display(), folder.display())));
    }
    let entry = Planned { action: Action::Write, path: path.to_path_buf(), bytes };
    let known = s.writes.get(&key).copied();
    if let Some(slot) = known.and_then(|i| s.planned.get_mut(i)) {
        *slot = Some(entry);
        return Ok(());
    }
    if let Some(i) = s.push(entry) {
        s.writes.insert(key, i);
    }
    Ok(())
}

/// Takes back what [`plan_write`], [`plan_whole`] or [`plan_folder`] recorded or kept for `path`: the run that would
/// have written it failed.
pub fn unplan(path: &Path) {
    let key = key(path);
    let mut s = state();
    let at = s.writes.remove(&key);
    s.forget(at);
    s.drop_held(&key);
}

/// Notes that this process wrote `path`, so that no-clobber lets it write there again.
pub(crate) fn note_written(path: &Path) {
    if NO_CLOBBER.load(Ordering::Relaxed) {
        state().own.insert(key(path));
    }
}

static HAS_PROTECTED: AtomicBool = AtomicBool::new(false);

/// Ends what [`protect`] began.
#[must_use = "the files are protected while this lives"]
pub struct Protected(());

impl Drop for Protected {
    fn drop(&mut self) {
        HAS_PROTECTED.store(false, Ordering::Relaxed);
        state().protected.clear();
    }
}

/// Refuses, for the whole process and until the answer is dropped, to write to `paths` or inside
/// those that are folders: the inputs of a run that must stay as they are. Paths that do not exist
/// are left out, since no output can replace them. A second call replaces the paths of the first.
pub fn protect<P: AsRef<Path>>(paths: impl IntoIterator<Item = P>) -> Protected {
    let paths: Vec<PathBuf> = paths.into_iter().filter_map(|p| std::fs::canonicalize(p.as_ref()).ok()).collect();
    HAS_PROTECTED.store(!paths.is_empty(), Ordering::Relaxed);
    state().protected = paths;
    Protected(())
}

/// Whether `path`, or the nearest folder above it that exists, is protected or lies in a
/// protected folder.
fn is_protected(path: &Path) -> bool {
    if !HAS_PROTECTED.load(Ordering::Relaxed) {
        return false;
    }
    let Some(place) = key(path).ancestors().find_map(|a| std::fs::canonicalize(a).ok()) else { return false };
    state().protected.iter().any(|p| place.starts_with(p))
}

/// Refuses a `path` that [`protect`] names and, with [`set_no_clobber`], one that exists and that
/// this process did not write. A request of an agent writes only inside its write root ([`crate::access`]).
pub fn check_clobber(path: &Path) -> Result<(), FormatError> {
    crate::access::check_write(path).map_err(|e| FormatError::Io(format!("refusing to write {}: {e}", path.display())))?;
    if is_protected(path) {
        return Err(FormatError::Io(format!("{} is an input of this run: give another output", path.display())));
    }
    if !NO_CLOBBER.load(Ordering::Relaxed) || std::fs::symlink_metadata(path).is_err() || state().own.contains(&key(path)) {
        return Ok(());
    }
    Err(FormatError::Io(format!("{} exists and noClobber is set", path.display())))
}

/// Whether `path` is a folder, or would be one after the dry run.
pub fn is_dir(path: &Path) -> bool {
    path.is_dir() || ((dry_run() || has_roots()) && state().is_dir(&key(path)))
}

fn not_found(path: &Path) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("{} does not exist", path.display()))
}

/// [`std::fs::create_dir`], which a dry run records; a folder already there or recorded is
/// accepted in a dry run.
pub fn create_dir(path: &Path) -> io::Result<()> {
    crate::access::may_write(path)?;
    if !diverted(path) {
        return crate::rollback::create_dir(path);
    }
    if path.parent().is_some_and(|p| !p.as_os_str().is_empty() && !is_dir(p)) {
        return Err(not_found(path));
    }
    create_dir_all(path)
}

/// [`std::fs::create_dir_all`], which a dry run records.
pub fn create_dir_all(path: &Path) -> io::Result<()> {
    crate::access::may_write(path)?;
    if !diverted(path) {
        let missing: Vec<&Path> = path.ancestors().take_while(|a| !a.as_os_str().is_empty() && !a.is_dir()).collect();
        for folder in missing.into_iter().rev() {
            match crate::rollback::create_dir(folder) {
                // Another program made it, or it is `new/..`, which is there once `new` is.
                Err(_) if folder.is_dir() => {}
                made => made?,
            }
        }
        return Ok(());
    }
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    let key = key(path);
    let mut s = state();
    if s.is_dir(&key) {
        return Ok(());
    }
    let missing: Vec<PathBuf> = key.ancestors().take_while(|a| !s.is_dir(a)).map(Path::to_path_buf).collect();
    if let Some(file) = missing.iter().find(|m| m.exists()) {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} is a file", file.display())));
    }
    for folder in missing.into_iter().rev() {
        let at = s.push(Planned { action: Action::CreateFolder, path: folder.clone(), bytes: None });
        s.folders.insert(folder, at);
    }
    Ok(())
}

/// [`std::fs::remove_file`]; a dry run takes back a planned write, or records the removal.
pub fn remove_file(path: &Path) -> io::Result<()> {
    crate::access::may_write(path)?;
    if !diverted(path) {
        return crate::rollback::changing(path, false, || std::fs::remove_file(path))?;
    }
    let key = key(path);
    let mut s = state();
    if let Some(bytes) = s.held.remove(&key) {
        s.held_bytes = s.held_bytes.saturating_sub(bytes.len());
        return Ok(());
    }
    if let Some(at) = s.writes.remove(&key) {
        s.forget(Some(at));
        return Ok(());
    }
    if std::fs::symlink_metadata(path).is_err() {
        return Err(not_found(path));
    }
    s.push(Planned { action: Action::Remove, path: path.to_path_buf(), bytes: None });
    Ok(())
}

/// [`std::fs::remove_dir`]; a dry run takes back a planned folder that nothing would be written
/// into, or records the removal.
pub fn remove_dir(path: &Path) -> io::Result<()> {
    crate::access::may_write(path)?;
    if !diverted(path) {
        return crate::rollback::changing(path, false, || std::fs::remove_dir(path))?;
    }
    let key = key(path);
    let mut s = state();
    if s.writes.range(key.clone()..).next().is_some_and(|(k, _)| k.starts_with(&key)) {
        return Err(io::Error::other(format!("{} is not empty", path.display())));
    }
    if let Some(at) = s.folders.remove(&key) {
        s.forget(at);
        return Ok(());
    }
    if !path.is_dir() {
        return Err(not_found(path));
    }
    s.push(Planned { action: Action::Remove, path: path.to_path_buf(), bytes: None });
    Ok(())
}

/// Moves `temp`, a file or folder staged beside `target`, into its place. A link at `target` is replaced itself. What was
/// there comes back when the move fails, or the [`crate::rollback::atomic`] run around it. The caller has asked
/// [`diverted`], for which nothing is staged.
pub fn put(temp: &Path, target: &Path) -> io::Result<()> {
    crate::access::may_write(target)?;
    crate::rollback::atomic(|| crate::rollback::move_in(temp, target))
        .map_err(|(e, left)| if left.is_empty() { e } else { io::Error::other(format!("{e}; {}", crate::rollback::names(&left))) })
}

/// [`std::fs::rename`], which a dry run records as a removal and a write.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    crate::access::may_write(from)?;
    crate::access::may_write(to)?;
    if !diverted(from) && !diverted(to) {
        return crate::rollback::changing(from, false, || crate::rollback::changing(to, false, || std::fs::rename(from, to)))??;
    }
    let bytes = std::fs::metadata(from).ok().and_then(|m| usize::try_from(m.len()).ok());
    remove_file(from)?;
    plan_whole(to, bytes).map_err(|e| io::Error::other(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_folder_lists_its_files_and_forgets_them() {
        let root = std::env::temp_dir().join(format!("glyphcraft-held-{}", std::process::id())).join("A.ufo");
        put_held(&root.join("metainfo.plist"), b"meta".to_vec()).unwrap();
        put_held(&root.join("glyphs/a.glif"), b"glif".to_vec()).unwrap();
        // A sibling whose name starts with the folder's is not inside it.
        let sibling = root.with_file_name("A.ufo2").join("metainfo.plist");
        put_held(&sibling, b"other".to_vec()).unwrap();
        assert!(held_dir(&root));
        assert!(held_file(&root.join("metainfo.plist")) && !held_file(&root));
        assert!(exists(&root) && exists(&root.join("metainfo.plist")) && !exists(&root.join("lib.plist")));
        assert!(!held_dir(&root.join("metainfo.plist")));
        let files = held_under(&root);
        assert_eq!(files.keys().map(String::as_str).collect::<Vec<_>>(), ["glyphs/a.glif", "metainfo.plist"]);
        assert_eq!(held_files(Some(&root)).len(), 2);
        assert!(diverted(&root.join("metainfo.plist")));
        release_under(&root);
        assert!(!held_dir(&root));
        assert!(held(&root.join("metainfo.plist")).is_none());
        assert_eq!(held(&sibling).as_deref(), Some(&b"other"[..]));
        release_under(&sibling);
    }

    #[test]
    fn a_protected_file_is_not_written_until_the_run_ends() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-protect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.join("In.ufo");
        std::fs::create_dir_all(&folder).unwrap();
        let file = dir.join("in.ttf");
        std::fs::write(&file, b"font").unwrap();
        let guard = protect([file.clone(), folder.clone(), dir.join("missing.ttf")]);
        assert!(crate::write_atomic(&dir.join("In.ufo").join("..").join("in.ttf"), b"x").is_err(), "another spelling of the same file");
        assert!(crate::write_atomic(&folder.join("lib.plist"), b"x").is_err(), "a new file inside an input folder");
        crate::write_atomic(&dir.join("out.ttf"), b"x").unwrap();
        crate::write_atomic(&dir.join("missing.ttf"), b"x").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"font");
        drop(guard);
        crate::write_atomic(&file, b"x").unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
