//! Takes back the files a run wrote, for a batch that fails or is cancelled.
//!
//! Every writer asks [`crate::output::check_clobber`] before it touches a path; that call tells the journal
//! ([`note`]) what was there. While [`collect`] runs, the journal keeps the first state it saw of each path:
//! absent, a file's bytes, or a folder's files. [`Journal::undo`] puts that state back. Dropping the journal
//! keeps what was written.
//!
//! Limits: what was there is kept in memory up to [`MAX_BACKUP_BYTES`] and [`MAX_BACKUP_FILES`]; a path
//! beyond them is not restored and `undo` names it. A folder deeper than [`MAX_DEPTH`] and links inside a
//! folder are not backed up.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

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
    /// A folder: its files by path relative to it, and the folders (so empty ones come back).
    Folder {
        files: Vec<(PathBuf, Vec<u8>)>,
        folders: Vec<PathBuf>,
    },
    /// Too large, too deep or not a plain file or folder: undo leaves it and says so.
    Unsaved,
}

#[derive(Default)]
struct State {
    entries: Vec<(PathBuf, Before)>,
    seen: BTreeSet<PathBuf>,
    bytes: usize,
    files: usize,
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

    /// Puts every noted path back as it was, last noted first. Returns the paths that could not be put back.
    pub fn undo(self) -> Vec<PathBuf> {
        let mut left = Vec::new();
        for (path, before) in self.0.entries.into_iter().rev() {
            let done = match before {
                Before::Absent => remove(&path),
                Before::AbsentFolder => remove_empty_folder(&path),
                Before::File(bytes) => restore_file(&path, &bytes),
                Before::Folder { files, folders } => restore_folder(&path, &files, &folders),
                Before::Unsaved => false,
            };
            if !done {
                left.push(path);
            }
        }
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
                        if outer.seen.insert(path.clone()) {
                            outer.entries.push((path, before));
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
        if !state.seen.insert(key.clone()) {
            return;
        }
        let before = match std::fs::symlink_metadata(&key) {
            Err(_) => {
                // The folders the write will create go with it, if nothing else is put in them.
                let missing: Vec<PathBuf> =
                    key.ancestors().skip(1).take_while(|a| !a.as_os_str().is_empty() && !a.exists()).map(Path::to_path_buf).collect();
                for folder in missing.into_iter().rev() {
                    if state.seen.insert(folder.clone()) {
                        state.entries.push((folder, Before::AbsentFolder));
                    }
                }
                Before::Absent
            }
            Ok(_) => back_up(state, &key),
        };
        state.entries.push((key, before));
    });
}

fn back_up(state: &mut State, path: &Path) -> Before {
    // A link to a file is followed, as the writers do.
    let Ok(meta) = std::fs::metadata(path) else { return Before::Unsaved };
    if meta.is_file() {
        return match read_capped(state, path) {
            Some(bytes) => Before::File(bytes),
            None => Before::Unsaved,
        };
    }
    if !meta.is_dir() {
        return Before::Unsaved;
    }
    let (mut files, mut folders) = (Vec::new(), Vec::new());
    if walk(state, path, Path::new(""), 0, &mut files, &mut folders) { Before::Folder { files, folders } } else { Before::Unsaved }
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

fn walk(state: &mut State, root: &Path, rel: &Path, depth: usize, files: &mut Vec<(PathBuf, Vec<u8>)>, folders: &mut Vec<PathBuf>) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let Ok(read) = std::fs::read_dir(root.join(rel)) else { return false };
    for entry in read {
        let Ok(entry) = entry else { return false };
        let Ok(kind) = entry.file_type() else { return false };
        let at = rel.join(entry.file_name());
        if kind.is_dir() {
            folders.push(at.clone());
            if !walk(state, root, &at, depth + 1, files, folders) {
                return false;
            }
        } else if kind.is_file() {
            match read_capped(state, &root.join(&at)) {
                Some(bytes) => files.push((at, bytes)),
                None => return false,
            }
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

fn restore_file(path: &Path, bytes: &[u8]) -> bool {
    if std::fs::read(path).is_ok_and(|now| now == bytes) {
        return true;
    }
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) && std::fs::remove_dir_all(path).is_err() {
        return false;
    }
    std::fs::write(path, bytes).is_ok()
}

fn restore_folder(path: &Path, files: &[(PathBuf, Vec<u8>)], folders: &[PathBuf]) -> bool {
    if !remove(path) || std::fs::create_dir_all(path).is_err() {
        return false;
    }
    let made = folders.iter().all(|f| std::fs::create_dir_all(path.join(f)).is_ok());
    made && files.iter().all(|(rel, bytes)| std::fs::write(path.join(rel), bytes).is_ok())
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

    #[test]
    fn nothing_is_noted_outside_collect() {
        note(Path::new("/nonexistent/x"));
        let ((), journal) = collect(|| {});
        assert!(journal.is_empty());
    }
}
