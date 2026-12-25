//! Takes back the files a run wrote, for a batch that fails or is cancelled.
//!
//! Every writer asks [`crate::output::check_clobber`] before it touches a path; that call tells the journal
//! ([`note`]) what was there. While [`collect`] runs, the journal keeps the first state it saw of each path:
//! absent, a file's bytes, or a folder's files. [`Journal::undo`] puts that state back. Dropping the journal
//! keeps what was written.
//!
//! `undo` touches only what differs: a file that holds the same is left alone, one that does not is replaced
//! whole through a temporary file beside it, and in a folder only what was not there before is removed. The
//! folder itself and links stay. What cannot be put back stays as it is, `undo` names it and goes on with the
//! rest.
//!
//! Limits: what was there is kept in memory up to [`MAX_BACKUP_BYTES`] and [`MAX_BACKUP_FILES`]. A path beyond
//! them and a folder deeper than [`MAX_DEPTH`] are not restored; `undo` names them unless it can tell that they
//! did not change. What a link inside a folder leads to is kept only when it is written to by its own path.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// Most bytes of earlier files kept in memory by one journal.
pub const MAX_BACKUP_BYTES: usize = 256 << 20;
/// Most earlier files kept by one journal.
pub const MAX_BACKUP_FILES: usize = 100_000;
/// Deepest folder level backed up.
pub const MAX_DEPTH: usize = 8;

/// What was at a path before the first write.
enum Before {
    /// Nothing: undo removes what is there now.
    Absent,
    /// A folder that did not exist and was created for a file below it: undo removes it if it is empty.
    AbsentFolder,
    File(Vec<u8>),
    Folder(Tree),
    /// Too large, too deep or not a plain file or folder: undo leaves it, and says so when its stamps differ or
    /// it has none.
    Unsaved(Option<Vec<Stamp>>),
}

/// What was in a folder, by path relative to it.
#[derive(Default)]
struct Tree {
    files: Vec<(PathBuf, Vec<u8>)>,
    /// Each after the one it is in.
    folders: Vec<PathBuf>,
    /// The links, each with where it leads.
    links: Vec<(PathBuf, PathBuf)>,
}

/// What tells whether a file or folder changed, without its content.
#[derive(PartialEq)]
struct Stamp {
    path: PathBuf,
    /// Size, time of the last change and inode of a file; `None` for a folder and for a link to nothing.
    file: Option<(u64, SystemTime, u64)>,
}

#[derive(Default)]
struct State {
    entries: Vec<(PathBuf, Before)>,
    seen: BTreeSet<PathBuf>,
    /// The noted paths whose undo also puts back everything below them.
    whole: BTreeSet<PathBuf>,
    /// The links inside noted folders: what is behind them is not part of the folder.
    links: BTreeSet<PathBuf>,
    bytes: usize,
    files: usize,
}

impl State {
    /// Whether the undo of a noted folder also puts back `key`.
    fn covers(&self, key: &Path) -> bool {
        // `a/..` is not in `a`.
        if key.components().any(|c| c == Component::ParentDir) || key.ancestors().any(|a| self.links.contains(a)) {
            return false;
        }
        key.ancestors().skip(1).any(|a| self.whole.contains(a))
    }

    fn add(&mut self, key: PathBuf, before: Before) {
        match &before {
            Before::Absent => {
                self.whole.insert(key.clone());
            }
            Before::Folder(tree) => {
                self.whole.insert(key.clone());
                self.links.extend(tree.links.iter().map(|(rel, _)| key.join(rel)));
            }
            Before::AbsentFolder | Before::File(_) | Before::Unsaved(_) => {}
        }
        self.entries.push((key, before));
    }
}

thread_local! {
    static JOURNAL: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// What [`collect`] kept; [`Journal::undo`] takes the writes back.
pub struct Journal(State);

impl Journal {
    /// Whether no path was noted.
    pub fn is_empty(&self) -> bool {
        self.0.entries.is_empty()
    }

    /// Puts every noted path back as it was, last noted first. Returns the paths that could not be put back and
    /// may differ from what was there.
    pub fn undo(self) -> Vec<PathBuf> {
        let mut left = Vec::new();
        for (path, before) in self.0.entries.into_iter().rev() {
            let done = match before {
                Before::Absent => remove(&path),
                Before::AbsentFolder => remove_empty_folder(&path),
                Before::File(bytes) => restore_file(&path, &bytes),
                Before::Folder(tree) => {
                    restore_folder(&path, &tree, &mut left);
                    true
                }
                Before::Unsaved(was) => was.is_some() && stamps(&path) == was,
            };
            if !done {
                left.push(path);
            }
        }
        left.sort();
        left.dedup();
        left
    }
}

/// Puts back what collected before.
struct Restore(Option<State>);

impl Drop for Restore {
    fn drop(&mut self) {
        let before = self.0.take();
        JOURNAL.with(|j| {
            if let Ok(mut j) = j.try_borrow_mut() {
                *j = before;
            }
        });
    }
}

/// Runs `f` and keeps the state of every path it writes. Nothing is put back until [`Journal::undo`].
pub fn collect<T>(f: impl FnOnce() -> T) -> (T, Journal) {
    let _restore = Restore(JOURNAL.with(|j| j.replace(Some(State::default()))));
    let out = f();
    let state = JOURNAL.with(|j| j.take()).unwrap_or_default();
    (out, Journal(state))
}

/// Runs `f`, which writes several files that belong together. When it fails, every path it wrote is put
/// back; the error then comes with those that could not be. When it succeeds, a [`collect`] around this
/// call knows what it wrote.
pub fn atomic<T, E>(f: impl FnOnce() -> Result<T, E>) -> Result<T, (E, Vec<PathBuf>)> {
    let (out, journal) = collect(f);
    match out {
        Ok(v) => {
            JOURNAL.with(|j| {
                if let Ok(mut j) = j.try_borrow_mut()
                    && let Some(outer) = j.as_mut()
                {
                    outer.bytes = outer.bytes.saturating_add(journal.0.bytes);
                    outer.files = outer.files.saturating_add(journal.0.files);
                    for (path, before) in journal.0.entries {
                        if !outer.covers(&path) && outer.seen.insert(path.clone()) {
                            outer.add(path, before);
                        }
                    }
                }
            });
            Ok(v)
        }
        Err(e) => Err((e, journal.undo())),
    }
}

/// Tells the journal that `path` is about to be written. The first note of a path keeps its state.
pub(crate) fn note(path: &Path) {
    if crate::output::diverted(path) {
        return;
    }
    JOURNAL.with(|j| {
        let Ok(mut j) = j.try_borrow_mut() else { return };
        let Some(state) = j.as_mut() else { return };
        let Ok(key) = std::path::absolute(path) else { return };
        if state.covers(&key) || !state.seen.insert(key.clone()) {
            return;
        }
        let before = match std::fs::symlink_metadata(&key) {
            Err(_) => {
                // The folders the write will create go with it, if nothing else is put in them.
                let missing: Vec<PathBuf> =
                    key.ancestors().skip(1).take_while(|a| !a.as_os_str().is_empty() && !a.exists()).map(Path::to_path_buf).collect();
                for folder in missing.into_iter().rev() {
                    if state.seen.insert(folder.clone()) {
                        state.add(folder, Before::AbsentFolder);
                    }
                }
                Before::Absent
            }
            Ok(_) => back_up(state, &key),
        };
        state.add(key, before);
    });
}

fn back_up(state: &mut State, path: &Path) -> Before {
    let (bytes, files) = (state.bytes, state.files);
    // A link is followed, as the writers do.
    let saved = match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => read_capped(state, path).map(Before::File),
        Ok(meta) if meta.is_dir() => {
            let mut tree = Tree::default();
            walk(state, path, Path::new(""), 0, &mut tree).then_some(Before::Folder(tree))
        }
        _ => None,
    };
    saved.unwrap_or_else(|| {
        // What was read of it is dropped.
        state.bytes = bytes;
        state.files = files;
        Before::Unsaved(stamps(path))
    })
}

/// The stamps of `path` and everything below it, by path; `None` when they would not show every change.
fn stamps(path: &Path) -> Option<Vec<Stamp>> {
    let mut all = Vec::new();
    let mut open = vec![path.to_path_buf()];
    while let Some(at) = open.pop() {
        let link = std::fs::symlink_metadata(&at).ok()?.is_symlink();
        let file = match std::fs::metadata(&at) {
            Ok(meta) if meta.is_dir() => {
                // A folder behind a link can lead back here.
                if link && at != path {
                    return None;
                }
                for entry in std::fs::read_dir(&at).ok()? {
                    if all.len().saturating_add(open.len()) >= MAX_BACKUP_FILES {
                        return None;
                    }
                    open.push(entry.ok()?.path());
                }
                None
            }
            Ok(meta) => Some((meta.len(), meta.modified().ok()?, inode(&meta))),
            Err(_) if link => None,
            Err(_) => return None,
        };
        all.push(Stamp { path: at, file });
    }
    all.sort_by(|a, b| a.path.cmp(&b.path));
    Some(all)
}

#[cfg(unix)]
fn inode(meta: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(meta)
}

#[cfg(not(unix))]
fn inode(_: &std::fs::Metadata) -> u64 {
    0
}

fn read_capped(state: &mut State, path: &Path) -> Option<Vec<u8>> {
    let size = usize::try_from(std::fs::metadata(path).ok()?.len()).ok()?;
    if state.files >= MAX_BACKUP_FILES || state.bytes.checked_add(size)? > MAX_BACKUP_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    state.files += 1;
    state.bytes = state.bytes.saturating_add(bytes.len());
    Some(bytes)
}

fn walk(state: &mut State, root: &Path, rel: &Path, depth: usize, tree: &mut Tree) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let Ok(read) = std::fs::read_dir(root.join(rel)) else { return false };
    for entry in read {
        let Ok(entry) = entry else { return false };
        let Ok(kind) = entry.file_type() else { return false };
        let at = rel.join(entry.file_name());
        if kind.is_dir() {
            tree.folders.push(at.clone());
            if !walk(state, root, &at, depth + 1, tree) {
                return false;
            }
        } else if kind.is_file() {
            match read_capped(state, &root.join(&at)) {
                Some(bytes) => tree.files.push((at, bytes)),
                None => return false,
            }
        } else if kind.is_symlink() {
            let Ok(target) = std::fs::read_link(root.join(&at)) else { return false };
            tree.links.push((at, target));
        } else {
            return false;
        }
    }
    true
}

fn remove(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Err(_) => true,
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path).is_ok(),
        Ok(_) => std::fs::remove_file(path).is_ok(),
    }
}

fn remove_empty_folder(path: &Path) -> bool {
    // A folder that is gone, or holds something else now, is not this journal's to remove.
    std::fs::remove_dir(path).is_ok() || !path.exists() || std::fs::read_dir(path).is_ok_and(|mut r| r.next().is_some())
}

/// Gives the file at `path` the content `bytes`, whole or not at all: what is there stays when it cannot be replaced.
fn restore_file(path: &Path, bytes: &[u8]) -> bool {
    let holds = || std::fs::read(path).is_ok_and(|now| now == bytes);
    // A replacement can fail after the file is in place.
    holds() || replace(path, bytes).is_ok() || holds()
}

/// Not [`crate::write_atomic`], which asks and tells the journal.
#[cfg(not(target_arch = "wasm32"))]
fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    craft_atomic::atomic_write(path, bytes)
}

/// The browser writes only to held paths, which are not noted.
#[cfg(target_arch = "wasm32")]
fn replace(_: &Path, _: &[u8]) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// Puts the folder `path` back as `tree`, touching only what differs. Adds to `left` what could not be put back.
fn restore_folder(path: &Path, tree: &Tree, left: &mut Vec<PathBuf>) {
    if !path.is_dir() && std::fs::create_dir_all(path).is_err() {
        left.push(path.to_path_buf());
        return;
    }
    let kept = Kept {
        files: tree.files.iter().map(|(rel, _)| rel.as_path()).collect(),
        folders: tree.folders.iter().map(PathBuf::as_path).collect(),
        links: tree.links.iter().map(|(rel, _)| rel.as_path()).collect(),
    };
    // First, since something new can have the name of what was there.
    remove_new(path, Path::new(""), 0, &kept, left);
    for rel in &tree.folders {
        let at = path.join(rel);
        if !at.is_dir() && std::fs::create_dir(&at).is_err() {
            left.push(at);
        }
    }
    for (rel, bytes) in &tree.files {
        let at = path.join(rel);
        if !restore_file(&at, bytes) {
            left.push(at);
        }
    }
    for (rel, target) in &tree.links {
        let at = path.join(rel);
        if !std::fs::read_link(&at).is_ok_and(|now| now == *target) {
            left.push(at);
        }
    }
}

/// The paths of a [`Tree`].
struct Kept<'a> {
    files: BTreeSet<&'a Path>,
    folders: BTreeSet<&'a Path>,
    links: BTreeSet<&'a Path>,
}

/// Removes the files and folders under `root/rel` that `kept` does not have. No writer makes links, so none is removed.
fn remove_new(root: &Path, rel: &Path, depth: usize, kept: &Kept<'_>, left: &mut Vec<PathBuf>) {
    let folder = root.join(rel);
    let entries = std::fs::read_dir(&folder).and_then(|read| read.collect::<std::io::Result<Vec<_>>>());
    let Some(entries) = entries.ok().filter(|_| depth <= MAX_DEPTH) else {
        left.push(folder);
        return;
    };
    for entry in entries {
        let at = rel.join(entry.file_name());
        let Ok(kind) = entry.file_type() else {
            left.push(root.join(at));
            continue;
        };
        if kind.is_symlink() || kept.links.contains(at.as_path()) {
            continue;
        }
        let removed = if kind.is_dir() {
            remove_new(root, &at, depth + 1, kept, left);
            kept.folders.contains(at.as_path()) || std::fs::remove_dir(root.join(&at)).is_ok()
        } else {
            kept.files.contains(at.as_path()) || std::fs::remove_file(root.join(&at)).is_ok()
        };
        if !removed {
            left.push(root.join(at));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_removes_new_files_and_folders_and_restores_replaced_ones() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-rollback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("old.ufo/glyphs")).unwrap();
        std::fs::write(dir.join("old.ufo/glyphs/a.glif"), b"one").unwrap();
        std::fs::write(dir.join("kept.txt"), b"before").unwrap();

        let ((), journal) = collect(|| {
            note(&dir.join("kept.txt"));
            std::fs::write(dir.join("kept.txt"), b"after").unwrap();
            note(&dir.join("old.ufo"));
            std::fs::remove_dir_all(dir.join("old.ufo")).unwrap();
            std::fs::create_dir_all(dir.join("old.ufo")).unwrap();
            note(&dir.join("out/deeper/new.bin"));
            std::fs::create_dir_all(dir.join("out/deeper")).unwrap();
            std::fs::write(dir.join("out/deeper/new.bin"), b"x").unwrap();
            // Noting a path twice keeps the first state.
            note(&dir.join("kept.txt"));
        });
        assert!(!journal.is_empty());
        assert!(journal.undo().is_empty());
        assert_eq!(std::fs::read(dir.join("kept.txt")).unwrap(), b"before");
        assert_eq!(std::fs::read(dir.join("old.ufo/glyphs/a.glif")).unwrap(), b"one");
        assert!(!dir.join("out").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn atomic_puts_back_a_failed_run_and_tells_the_journal_around_a_finished_one() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-rollback-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        std::fs::write(&a, b"old").unwrap();
        let write = |fail: bool| {
            atomic(|| {
                note(&a);
                std::fs::write(&a, b"new").unwrap();
                note(&b);
                std::fs::write(&b, b"made").unwrap();
                if fail { Err("stop") } else { Ok(()) }
            })
        };
        assert_eq!(write(true), Err(("stop", Vec::new())));
        assert_eq!(std::fs::read(&a).unwrap(), b"old");
        assert!(!b.exists());

        let (done, journal) = collect(|| write(false));
        assert_eq!(done, Ok(()));
        assert_eq!(std::fs::read(&a).unwrap(), b"new");
        assert!(journal.undo().is_empty());
        assert_eq!(std::fs::read(&a).unwrap(), b"old", "the run around it takes the files back");
        assert!(!b.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// An empty folder for one test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("glyphcraft-rollback-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A UFO at `path` with three files.
    fn ufo(path: &Path) {
        std::fs::create_dir_all(path.join("glyphs")).unwrap();
        for (rel, text) in [("metainfo.plist", "meta"), ("lib.plist", "lib"), ("glyphs/a.glif", "one")] {
            std::fs::write(path.join(rel), text).unwrap();
        }
    }

    /// The run changes, removes and adds files, and cannot write to `glyphs`.
    #[cfg(unix)]
    #[test]
    fn a_folder_with_a_read_only_part_is_put_back_by_what_differs() {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        let dir = scratch("read-only");
        let path = dir.join("a.ufo");
        ufo(&path);
        let glyphs = path.join("glyphs");
        std::fs::set_permissions(&glyphs, std::fs::Permissions::from_mode(0o555)).unwrap();
        let inode = |rel: &str| std::fs::metadata(path.join(rel)).unwrap().ino();
        let (root, glyph) = (inode(""), inode("glyphs/a.glif"));
        let failed = atomic(|| {
            note(&path);
            std::fs::write(path.join("lib.plist"), b"changed").unwrap();
            std::fs::remove_file(path.join("metainfo.plist")).unwrap();
            std::fs::create_dir_all(path.join("data/new")).unwrap();
            std::fs::write(path.join("data/new/x"), b"x").unwrap();
            // Refused, unless the test runs as root.
            let _ = std::fs::write(glyphs.join("b.glif"), b"two");
            Err::<(), _>("stop")
        });
        let kept = [("metainfo.plist", "meta"), ("lib.plist", "lib"), ("glyphs/a.glif", "one")]
            .map(|(rel, text)| std::fs::read(path.join(rel)).is_ok_and(|now| now == text.as_bytes()));
        let same = (inode(""), inode("glyphs/a.glif"));
        let mode = std::fs::metadata(&glyphs).unwrap().permissions().mode() & 0o777;
        std::fs::set_permissions(&glyphs, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(failed, Err(("stop", Vec::new())));
        assert_eq!((kept, mode), ([true; 3], 0o555));
        assert_eq!(same, (root, glyph), "what did not change is not written again");
        assert!(!path.join("data").exists() && !glyphs.join("b.glif").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A file that cannot be put back is named, and those after it are put back all the same.
    #[cfg(unix)]
    #[test]
    fn one_file_that_cannot_be_put_back_does_not_stop_the_others() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = scratch("one-fails");
        let path = dir.join("a.ufo");
        ufo(&path);
        let glyphs = path.join("glyphs");
        let ((), journal) = collect(|| {
            note(&path);
            for rel in ["glyphs/a.glif", "lib.plist", "metainfo.plist"] {
                std::fs::write(path.join(rel), b"changed").unwrap();
            }
            std::fs::set_permissions(&glyphs, std::fs::Permissions::from_mode(0o555)).unwrap();
        });
        let bound = std::fs::write(glyphs.join("probe"), b"").is_err();
        let left = journal.undo();
        std::fs::set_permissions(&glyphs, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Root may write any folder.
        if bound {
            assert_eq!(left, [std::path::absolute(glyphs.join("a.glif")).unwrap()]);
            assert_eq!(std::fs::read(glyphs.join("a.glif")).unwrap(), b"changed", "what is there stays whole");
        }
        assert_eq!(std::fs::read(path.join("lib.plist")).unwrap(), b"lib");
        assert_eq!(std::fs::read(path.join("metainfo.plist")).unwrap(), b"meta");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_to_a_folder_and_inside_it_stay_links() {
        use std::os::unix::fs::symlink;
        let dir = scratch("links");
        let (real, link, shared) = (dir.join("real.ufo"), dir.join("link.ufo"), dir.join("shared.fea"));
        ufo(&real);
        std::fs::write(&shared, b"fea").unwrap();
        symlink(&shared, real.join("features.fea")).unwrap();
        symlink(&real, &link).unwrap();
        let ((), journal) = collect(|| {
            note(&link);
            std::fs::write(link.join("lib.plist"), b"changed").unwrap();
            std::fs::write(link.join("groups.plist"), b"new").unwrap();
            // Behind a link: the folder's backup does not have it.
            note(&link.join("features.fea"));
            std::fs::write(link.join("features.fea"), b"changed").unwrap();
        });
        assert_eq!(journal.undo(), Vec::<PathBuf>::new());
        assert_eq!(std::fs::read_link(&link).unwrap(), real);
        assert_eq!(std::fs::read_link(real.join("features.fea")).unwrap(), shared);
        assert_eq!(std::fs::read(&shared).unwrap(), b"fea");
        assert_eq!(std::fs::read(real.join("lib.plist")).unwrap(), b"lib");
        assert!(!real.join("groups.plist").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Whoever has the file open while it is put back never sees it cut short.
    #[cfg(unix)]
    #[test]
    fn a_file_is_put_back_whole_and_through_its_link() {
        use std::io::Read as _;
        let dir = scratch("whole");
        let (real, link) = (dir.join("real.ttf"), dir.join("link.ttf"));
        std::fs::write(&real, b"before").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let ((), journal) = collect(|| {
            note(&link);
            std::fs::write(&link, b"after").unwrap();
        });
        let mut open = std::fs::File::open(&real).unwrap();
        assert!(journal.undo().is_empty());
        let mut seen = Vec::new();
        open.read_to_end(&mut seen).unwrap();
        assert_eq!(seen, b"after", "the file is replaced, not cut and written again");
        assert_eq!(std::fs::read(&real).unwrap(), b"before");
        assert_eq!(std::fs::read_link(&link).unwrap(), real);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "no temporary file is left behind");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Too deep to be kept: named only when something in it changed.
    #[test]
    fn a_path_that_was_not_kept_is_named_only_when_it_changed() {
        let dir = scratch("unsaved");
        let deep = (0..=MAX_DEPTH + 1).fold(dir.join("a.ufo"), |at, _| at.join("in"));
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("x"), b"one").unwrap();
        let noted = |change: bool| {
            let ((), journal) = collect(|| {
                note(&dir.join("a.ufo"));
                if change {
                    std::fs::write(deep.join("x"), b"three").unwrap();
                }
            });
            journal.undo()
        };
        assert_eq!(noted(false), Vec::<PathBuf>::new());
        assert_eq!(noted(true), [std::path::absolute(dir.join("a.ufo")).unwrap()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The files of a kept folder are not kept a second time, which would use up the limit.
    #[test]
    fn a_path_in_a_kept_folder_is_kept_once() {
        let dir = scratch("once");
        ufo(&dir.join("a.ufo"));
        let ((), journal) = collect(|| {
            note(&dir.join("a.ufo"));
            note(&dir.join("a.ufo/glyphs/a.glif"));
            note(&dir.join("a.ufo/../b.txt"));
        });
        assert_eq!(journal.0.entries.len(), 2);
        assert_eq!(journal.0.files, 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nothing_is_noted_outside_collect() {
        note(Path::new("/nonexistent/x"));
        let ((), journal) = collect(|| {});
        assert!(journal.is_empty());
    }
}
