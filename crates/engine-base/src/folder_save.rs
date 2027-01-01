//! Saving a font that is a folder of many files: a native one, a UFO, a `.glyphspackage`, a designspace with its UFOs.
//!
//! No file system changes many files as one. So a save goes in steps ([`write`]):
//!
//! 1. The caller's `keep` puts the whole font in a safe place: the session's copies of unsaved work
//!    ([`Session::recovery_before_save`](crate::Session::recovery_before_save)). A process that is killed from here on leaves
//!    a folder with old and new files; the next start offers that copy. The command line tool and the browser keep no copies.
//! 2. All new files are written beside their places, and the disk confirms them once ([`glyphcraft_format::Batch`]).
//! 3. They are renamed into their places, and the files the font no longer has are removed.
//!
//! An error on the way is another matter: the run around the save puts every file back as it was
//! ([`glyphcraft_format::rollback`]). A cancel counts until the first file goes into its place; from then on it is too late.
//!
//! A save writes nothing outside the folder, whatever the links in it say ([`inside`]), and leaves nothing in it that a
//! later reading acts on.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use glyphcraft_format::output;

use crate::cmd::file_io::resolved;
use crate::io::{Created, Look, UfoFiles, io_err, safe_join};
use crate::{EngineError, Result};

/// What a save does in one folder.
pub struct Plan<'a> {
    root: PathBuf,
    files: &'a UfoFiles,
    /// The files to write, in this order.
    changed: Vec<&'a str>,
    /// Those that are there and that the font no longer has.
    stale: Vec<String>,
    /// Whether the folder was no font before.
    new: bool,
    created: Created,
    pub written: usize,
    pub removed: usize,
    /// The other files that are there.
    pub left: UfoFiles,
}

impl<'a> Plan<'a> {
    /// The changes that give the folder `root` the `files`; `look` finds those that are there. It is those whose bytes differ, the ones `last` answers yes to after
    /// the others, then the removal of those `stale` answers yes to. Makes the folder.
    pub(crate) fn new(
        root: &Path,
        new: bool,
        files: &'a UfoFiles,
        look: Look,
        last: impl Fn(&str) -> bool,
        stale: impl Fn(&str) -> bool,
    ) -> Result<Plan<'a>> {
        let mut created = Created::default();
        created.folder(root)?;
        let mut left = crate::io::folder_files(root, look)?;
        let mut changed = Vec::new();
        for pass in [false, true] {
            let these = files.iter().filter(|(path, bytes)| last(path) == pass && left.get(*path) != Some(*bytes));
            changed.extend(these.map(|(path, _)| path.as_str()));
        }
        inside(root, files.keys().map(String::as_str), &changed)?;
        #[cfg(not(target_arch = "wasm32"))]
        if !output::diverted(root) {
            let folders: BTreeSet<&Path> = left.keys().filter_map(|path| Path::new(path).parent()).collect();
            folders.into_iter().for_each(|folder| glyphcraft_format::sweep_left_behind(&root.join(folder)));
        }
        let gone = left.keys().filter(|path| stale(path) && !files.contains_key(*path)).cloned().collect();
        left.retain(|path, _| !stale(path) && !files.contains_key(path));
        let written = changed.len();
        Ok(Plan { root: root.to_path_buf(), files, changed, stale: gone, new, created, written, removed: 0, left })
    }

    /// Writes `path` before the others.
    pub fn first(&mut self, path: &str) {
        self.changed.sort_by_key(|changed| *changed != path);
    }

    /// The same folder under another name: the plan before this one does the work.
    pub fn done_already(&mut self) {
        self.changed.clear();
        self.stale.clear();
        self.written = 0;
    }

    /// The files to write, each with its bytes.
    fn changes(&self) -> impl Iterator<Item = (&'a str, &'a [u8])> + use<'a> {
        let files = self.files;
        self.changed.clone().into_iter().filter_map(move |path| files.get(path).map(|bytes| (path, bytes.as_slice())))
    }
}

/// Refuses a save into the folder `root` in which one of its `files` lies outside: in a folder that is a link, or, for one
/// of `changed`, through a link in its own place.
fn inside<'f>(root: &Path, files: impl Iterator<Item = &'f str>, changed: &[&str]) -> Result<()> {
    if output::diverted(root) {
        return Ok(());
    }
    let real = resolved(root);
    let refuse = |path: &str| {
        let why = "a link leads out of the font's folder there, and a save writes nothing outside. Put a real file or folder in its place";
        Err(EngineError::Io(format!("cannot save {}: {why}", root.join(path).display())))
    };
    let mut folders = BTreeSet::new();
    for path in files {
        let target = safe_join(root, path)?;
        if let Some(folder) = target.parent().filter(|folder| !folders.contains(*folder)) {
            if !resolved(folder).starts_with(&real) {
                return refuse(path);
            }
            folders.insert(folder.to_path_buf());
        }
    }
    for path in changed {
        let target = safe_join(root, path)?;
        // A link to nowhere counts as one that leads out: the write would make the file it names.
        if std::fs::symlink_metadata(&target).is_ok_and(|meta| meta.file_type().is_symlink())
            && !std::fs::canonicalize(&target).is_ok_and(|file| file.starts_with(&real))
        {
            return refuse(path);
        }
    }
    Ok(())
}

/// Does what `plans` say, and writes the designspace `document` they belong to, where its text differs. Tells whether it
/// did. `keep` runs before the first file is changed, when more than one will be. What was in place when it fails is taken
/// back by the run around it; what stays off the disk, here.
pub fn write(plans: &mut [Plan<'_>], document: Option<(&Path, &[u8])>, keep: &mut dyn FnMut()) -> Result<bool> {
    let document = document.filter(|(path, bytes)| std::fs::read(path).ok().as_deref() != Some(*bytes));
    let count = plans.iter().map(|plan| plan.changed.len().saturating_add(plan.stale.len())).sum::<usize>();
    let diverted = plans.iter().any(|plan| output::diverted(&plan.root)) || document.is_some_and(|(path, _)| output::diverted(path));
    // One file is whole by itself.
    if !diverted && count.saturating_add(usize::from(document.is_some())) > 1 {
        keep();
    }
    let done = if diverted { write_held(plans, document) } else { write_disk(plans, document) };
    if done.is_err() {
        for plan in plans.iter_mut().filter(|plan| plan.new) {
            std::mem::take(&mut plan.created).remove();
        }
    }
    done.map(|()| document.is_some())
}

/// Puts a new folder with `files` in the place of the file `path`. The folder is made whole beside it, and the two change
/// places in one step where the system can do that. The file comes back when the run around the save fails.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn replace_file(path: &Path, files: &UfoFiles, keep: &mut dyn FnMut()) -> Result<()> {
    static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if output::diverted(path) {
        return Ok(output::plan_folder(path, files)?);
    }
    let n = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let temp = path.with_file_name(format!(".{name}.{}-{n}.tmp", std::process::id()));
    crate::io::write_allowed(&temp)?;
    let mut created = Created::default();
    created.folder(&temp)?;
    let mut staged = Vec::with_capacity(files.len());
    // The main file first: an agent may write it only into a folder without files.
    let is_main = |rel: &str| rel == glyphcraft_format::folder::MAIN;
    for (rel, bytes) in files.iter().filter(|(rel, _)| is_main(rel)).chain(files.iter().filter(|(rel, _)| !is_main(rel))) {
        step();
        let target = safe_join(&temp, rel)?;
        if let Some(folder) = target.parent() {
            created.folder(folder)?;
        }
        staged.push((target, bytes.as_slice()));
    }
    // Nobody sees the folder yet.
    put_all(&staged, || Ok(()))?;
    keep();
    crate::work::seal()?;
    step();
    output::put(&temp, path).map_err(|e| io_err("write", path, e))?;
    glyphcraft_format::written::record(path);
    Ok(glyphcraft_format::flush_folders(&[path.to_path_buf()])?)
}

/// The browser has no disk.
#[cfg(target_arch = "wasm32")]
pub(crate) fn replace_file(path: &Path, _: &UfoFiles, _: &mut dyn FnMut()) -> Result<()> {
    Err(EngineError::Io(format!("cannot write a font folder to {}: a file is there", path.display())))
}

/// What a save says of its progress.
#[cfg(not(target_arch = "wasm32"))]
const SAVING: &str = "Saving";

/// Writes `files`, puts each in its place and waits until the disk has them. `ready` runs before the first is in its place.
#[cfg(not(target_arch = "wasm32"))]
fn put_all(files: &[(PathBuf, &[u8])], ready: impl FnOnce() -> Result<()>) -> Result<()> {
    use crate::work;
    use glyphcraft_format::FormatError;

    let stopped = || FormatError::Io("the save was stopped".into());
    let done = |units: usize| {
        work::advance(units, SAVING);
        if work::cancelled() { Err(stopped()) } else { Ok(()) }
    };
    // Each is written, confirmed by the disk and put in its place.
    work::plan(files.len().saturating_mul(3));
    let mut batch = glyphcraft_format::Batch::default();
    batch.add(files, done)?;
    batch.put(|| ready().map_err(|_| stopped()), step, done)?;
    let places: Vec<PathBuf> = files.iter().map(|(path, _)| path.clone()).collect();
    Ok(glyphcraft_format::flush_folders(&places)?)
}

#[cfg(not(target_arch = "wasm32"))]
fn write_disk(plans: &mut [Plan<'_>], document: Option<(&Path, &[u8])>) -> Result<()> {
    let mut files = Vec::new();
    for plan in plans.iter_mut() {
        for (path, bytes) in plan.changes() {
            step();
            let target = safe_join(&plan.root, path)?;
            if let Some(folder) = target.parent() {
                plan.created.folder(folder)?;
            }
            files.push((target, bytes));
        }
    }
    // Last, so that it names UFOs that are there.
    if let Some((path, bytes)) = document {
        step();
        files.push((path.to_path_buf(), bytes));
    }
    put_all(&files, crate::work::seal)?;
    let mut removed = Vec::new();
    for plan in plans.iter_mut() {
        // The run around the save has the folders too.
        plan.new = false;
        removed.extend(remove_stale(plan)?);
    }
    Ok(glyphcraft_format::flush_folders(&removed)?)
}

/// The browser has no disk: what is not held in memory is refused.
#[cfg(target_arch = "wasm32")]
fn write_disk(plans: &mut [Plan<'_>], document: Option<(&Path, &[u8])>) -> Result<()> {
    write_held(plans, document)
}

/// [`write`] off the disk: in memory, or for a dry run in the list of what it would do.
fn write_held(plans: &mut [Plan<'_>], document: Option<(&Path, &[u8])>) -> Result<()> {
    for plan in plans.iter_mut() {
        for (path, bytes) in plan.changes() {
            let target = safe_join(&plan.root, path)?;
            if let Some(folder) = target.parent() {
                plan.created.folder(folder)?;
            }
            plan.created.file(&target, bytes)?;
        }
        remove_stale(plan)?;
        plan.new = false;
    }
    document.map_or(Ok(()), |(path, bytes)| Ok(glyphcraft_format::write_atomic(path, bytes)?))
}

/// Removes the files the font no longer has, and gives them.
fn remove_stale(plan: &mut Plan<'_>) -> Result<Vec<PathBuf>> {
    let mut removed = Vec::new();
    for path in not_among(&plan.stale, plan.files.keys().map(String::as_str), |path| file_id(&plan.root, path)) {
        step();
        let target = safe_join(&plan.root, path)?;
        output::remove_file(&target).map_err(|e| io_err("remove", &target, e))?;
        if !output::dry_run() {
            glyphcraft_format::written::record(&plan.root);
        }
        // A layer folder left empty goes too.
        if let Some(folder) = target.parent().filter(|folder| *folder != plan.root)
            && std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none())
        {
            output::remove_dir(folder).map_err(|e| io_err("remove", folder, e))?;
        }
        removed.push(target);
    }
    plan.removed = removed.len();
    Ok(removed)
}

/// Those of `stale` that are not one of the font's `files` under another spelling: many disks take `A.glif` and `a.glif`
/// for the same file. `id` tells the files apart.
fn not_among<'s, 'f, I: Ord>(stale: &'s [String], files: impl Iterator<Item = &'f str>, id: impl Fn(&str) -> Option<I>) -> Vec<&'s str> {
    if stale.is_empty() {
        return Vec::new();
    }
    let ids: BTreeSet<I> = files.filter_map(&id).collect();
    stale.iter().map(String::as_str).filter(|path| id(path).is_none_or(|id| !ids.contains(&id))).collect()
}

/// What is the same for two names of one file; `None` where nothing is.
#[cfg(unix)]
fn file_id(root: &Path, path: &str) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::symlink_metadata(root.join(path)).ok()?;
    Some((meta.dev(), meta.ino()))
}

/// The standard library has no such number here, so names that differ in upper and lower case alone count as one file.
#[cfg(not(unix))]
fn file_id(root: &Path, path: &str) -> Option<String> {
    (!output::diverted(root)).then(|| path.to_lowercase())
}

thread_local! {
    static WATCH: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) };
}

/// For tests: `watch` runs on this thread before each change a save makes on the disk, where a process could be killed.
#[doc(hidden)]
pub fn watch(watch: Option<Box<dyn FnMut()>>) {
    WATCH.set(watch);
}

fn step() {
    WATCH.with(|watch| {
        if let Ok(mut watch) = watch.try_borrow_mut()
            && let Some(watch) = watch.as_mut()
        {
            watch();
        }
    });
}

#[cfg(test)]
#[path = "folder_save_tests.rs"]
mod tests;
