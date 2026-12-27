//! Saving a font that is a folder of many files (a UFO, a `.glyphspackage`, a designspace with its UFOs) as one change:
//! whatever stops a save, the next reading gives the font as it was before it or as it is after it, never a mix.
//!
//! A save that changes more than one file first writes what it is about to do, with the new contents, into one record
//! ([`NAME`]) in the folder. The save counts from the moment the record is in place. Then it writes the files, waits once
//! until all of them are on the disk, and removes the record. So a folder with a record is one whose save was stopped, or
//! is running:
//!
//! - Reading ([`complete`]) puts the record's contents in the place of what it found, and changes nothing on the disk: the
//!   process that saves may still be at work.
//! - The next save ([`finish`]) first does on the disk what the record says.
//! - A record is only followed while every file it names is as it was before that save or as it is after it. Otherwise
//!   somebody changed the folder since, and the folder counts as it is.
//!
//! The UFOs of a designspace get a record each, which names the record beside the designspace document ([`beside`]). They
//! count from the moment that one is in place, all of them or none.
//!
//! What stays off the disk (a dry run, the browser) needs no record.

use std::borrow::Cow;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use glyphcraft_format::output;
use serde::{Deserialize, Serialize};

use crate::cmd::file_io::resolved;
use crate::io::{Created, UfoFiles, safe_join};
use crate::{EngineError, Result};

/// The name of the record in the folder it is about.
pub const NAME: &str = ".glyphcraft-save";
const MAGIC: &str = "glyphcraft save 1 ";
/// Most bytes read of one record: what a font may have, and the list of its files.
const MAX_RECORD: u64 = glyphcraft_format::MAX_BYTES as u64 + (256 << 20);

/// The size of a file and a checksum of its contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    size: usize,
    sum: u64,
}

impl Mark {
    fn of(bytes: &[u8]) -> Self {
        Mark { size: bytes.len(), sum: checksum(bytes) }
    }
}

/// FNV-1a, 64 bits: tells whether somebody changed a file, not whether they meant harm.
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// The second line of a record; the new contents follow it, one after the other.
#[derive(Serialize, Deserialize)]
struct Head {
    /// The process that saves.
    process: u32,
    /// The record this one counts with, relative to the folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    with: Option<String>,
    /// The records that count with this one: the folder of each and the checksum of its head.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    folders: Vec<(String, u64)>,
    files: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    path: String,
    /// What the save found there, if anything.
    was: Option<Mark>,
    /// What it leaves there; nothing for a file it removes.
    now: Option<Mark>,
}

struct Record {
    /// The checksum of the head.
    id: u64,
    head: Head,
    contents: Vec<Option<Vec<u8>>>,
}

impl Record {
    /// The record at `path`; `None` when there is none that is whole.
    fn read(path: &Path) -> Option<Record> {
        // A named pipe would wait for a writer.
        if !std::fs::symlink_metadata(path).ok()?.is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path).ok()?.take(MAX_RECORD.saturating_add(1)).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > MAX_RECORD {
            return None;
        }
        let mut parts = bytes.splitn(3, |b| *b == b'\n');
        let (first, head, mut rest) = (parts.next()?, parts.next()?, parts.next()?);
        let id = u64::from_str_radix(std::str::from_utf8(first).ok()?.strip_prefix(MAGIC)?, 16).ok()?;
        if checksum(head) != id {
            return None;
        }
        let head: Head = serde_json::from_slice(head).ok()?;
        let mut contents = Vec::new();
        for file in &head.files {
            contents.push(match file.now {
                None => None,
                Some(mark) => {
                    let (own, after) = rest.split_at_checked(mark.size)?;
                    rest = after;
                    (Mark::of(own) == mark).then_some(())?;
                    Some(own.to_vec())
                }
            });
        }
        (rest.is_empty() && head.files.iter().all(|file| crate::io::stays_inside(&file.path))).then_some(Record { id, head, contents })
    }

    /// The record in the folder `root`, if its save counts.
    fn in_folder(root: &Path) -> Option<Record> {
        let record = Record::read(&root.join(NAME))?;
        let Some(with) = &record.head.with else { return Some(record) };
        let main = resolved(root).join(with);
        // Only whether it is there matters, so it may lie outside the read root.
        let main = main.to_string_lossy().ends_with(NAME).then(|| Record::read(&main)).flatten()?;
        main.head.folders.iter().any(|(_, id)| *id == record.id).then_some(record)
    }

    /// Whether every file is as the save found it or as it leaves it.
    fn fits(&self, mut now: impl FnMut(&str) -> Option<Mark>) -> bool {
        self.head.files.iter().all(|file| {
            let there = now(&file.path);
            there == file.now || there == file.was
        })
    }

    fn changes(self) -> Vec<Change<'static>> {
        let files = self.head.files.into_iter().zip(self.contents);
        files.map(|(file, now)| Change { path: file.path, was: file.was, now: now.map(Cow::Owned) }).collect()
    }
}

/// What reading found of an earlier save.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Found {
    /// Nothing: the last save ended.
    Ended,
    /// A save that was stopped; what was read is as that save leaves it.
    Completed,
    /// A save that was stopped, and files that were changed since: what was read is what is there.
    Changed,
}

impl Found {
    /// What to tell a person who opens `path`.
    pub fn warning(self, path: &Path) -> Option<String> {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        match self {
            Found::Ended => None,
            Found::Completed => Some(format!(
                "the last save of {name} was stopped before all files were in place. The font was read as that save leaves it, nothing is missing. Save it again, so that other programs find all files too"
            )),
            Found::Changed => Some(format!(
                "the last save of {name} was stopped before all files were in place, and files in it were changed since. The font was read as the files are now: some can be older than others"
            )),
        }
    }
}

/// Whether `name`, in a folder that is a font, belongs to a save and not to the font.
pub fn is_own(name: &str) -> bool {
    name == NAME || (name.starts_with(&format!(".{NAME}.")) && name.ends_with(".craft_tmp"))
}

/// Puts what a stopped save was about to write in the place of `files`, those read from the folder `root`.
pub fn complete(root: &Path, files: &mut UfoFiles) -> Found {
    let Some(record) = Record::in_folder(root) else { return Found::Ended };
    if !record.fits(|path| files.get(path).map(|bytes| Mark::of(bytes))) {
        return Found::Changed;
    }
    for change in record.changes() {
        match change.now {
            Some(bytes) => files.insert(change.path, bytes.into_owned()),
            None => files.remove(&change.path),
        };
    }
    Found::Completed
}

/// Whether a stopped save brings the file `name` into the folder `root`.
pub fn brings(root: &Path, name: &str) -> bool {
    Record::in_folder(root).is_some_and(|record| record.head.files.iter().any(|file| file.path == name && file.now.is_some()))
}

/// The record beside the designspace document `path`.
fn beside(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}{NAME}"))
}

/// The text of the designspace document `path`, of which `text` was read, as a stopped save leaves it.
pub fn complete_document(path: &Path, text: &str) -> String {
    let Some(record) = Record::read(&beside(path)) else { return text.to_string() };
    let mark = Mark::of(text.as_bytes());
    let now = if record.fits(|_| Some(mark)) { record.contents.into_iter().flatten().next() } else { None };
    now.and_then(|bytes| String::from_utf8(bytes).ok()).unwrap_or_else(|| text.to_string())
}

/// Does on the disk what a stopped save of the folder `root` was about to do. A record that is not to be followed goes.
pub fn finish(root: &Path) -> Result<()> {
    let place = root.join(NAME);
    if output::diverted(&place) || std::fs::symlink_metadata(&place).is_err() {
        return Ok(());
    }
    crate::io::write_allowed(&place)?;
    let there = crate::file_access::unguarded(|| crate::io::folder_as_is(root))?;
    if let Some(record) = Record::in_folder(root).filter(|record| record.fits(|path| there.get(path).map(|bytes| Mark::of(bytes)))) {
        let process = record.head.process;
        let written = apply(root, &record.changes(), true, &mut Created::default())?;
        glyphcraft_format::flush(&written)?;
        sweep(root, process);
    }
    remove(&place)
}

/// [`finish`] for the designspace document `path` and every UFO that was saved with it.
pub fn finish_document(path: &Path) -> Result<()> {
    let place = beside(path);
    if output::diverted(&place) || std::fs::symlink_metadata(&place).is_err() {
        return Ok(());
    }
    crate::io::write_allowed(&place)?;
    let dir = path.parent().unwrap_or(Path::new("."));
    if let Some(record) = Record::read(&place) {
        for (folder, id) in &record.head.folders {
            let root = dir.join(folder);
            crate::io::write_allowed(&root)?;
            if Record::read(&root.join(NAME)).is_some_and(|own| own.id == *id) {
                finish(&root)?;
            }
        }
        // It names the document alone.
        let own = path.file_name().unwrap_or_default().to_string_lossy();
        let there = crate::file_access::unguarded(|| crate::io::read_file(path)).ok().map(|bytes| Mark::of(&bytes));
        if record.head.files.iter().all(|file| file.path == own) && record.fits(|_| there) {
            let written = apply(dir, &record.changes(), true, &mut Created::default())?;
            glyphcraft_format::flush(&written)?;
        }
    }
    remove(&place)
}

fn remove(record: &Path) -> Result<()> {
    step();
    output::remove_file(record).map_err(|e| crate::io::io_err("remove", record, e))
}

/// Removes the originals that the stopped `process` kept beside the font `root` ([`glyphcraft_format::rollback`]).
fn sweep(root: &Path, process: u32) {
    if process == std::process::id() {
        return;
    }
    let root = resolved(root);
    let mark = format!(".{process}-");
    for entry in root.parent().and_then(|dir| std::fs::read_dir(dir).ok()).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let kept = name.to_str().and_then(|name| name.strip_prefix('.')?.strip_suffix(".old")?.rsplit_once(&mark));
        if kept.is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            // What cannot be removed stays.
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// One file a save writes or removes.
struct Change<'a> {
    path: String,
    was: Option<Mark>,
    now: Option<Cow<'a, [u8]>>,
}

/// What a save does in one folder.
pub struct Plan<'a> {
    root: PathBuf,
    changes: Vec<Change<'a>>,
    /// Whether the folder was no font before.
    new: bool,
    created: Created,
    pub written: usize,
    pub removed: usize,
    /// The other files that are there.
    pub left: UfoFiles,
}

impl<'a> Plan<'a> {
    /// The changes that give the folder `root` the `files`: those whose bytes differ, the ones `last` answers yes to after
    /// the others, then the removal of those `stale` answers yes to. Finishes an earlier save, and makes the folder.
    pub fn new(root: &Path, new: bool, files: &'a UfoFiles, last: impl Fn(&str) -> bool, stale: impl Fn(&str) -> bool) -> Result<Plan<'a>> {
        finish(root)?;
        let mut created = Created::default();
        created.folder(root)?;
        let mut left = crate::io::folder_files(root)?;
        let mut changes = Vec::new();
        for pass in [false, true] {
            for (path, bytes) in files.iter().filter(|(path, _)| last(path) == pass) {
                let there = left.get(path);
                if there != Some(bytes) {
                    changes.push(Change { path: path.clone(), was: there.map(|bytes| Mark::of(bytes)), now: Some(Cow::Borrowed(bytes)) });
                }
            }
        }
        let written = changes.len();
        for (path, bytes) in left.iter().filter(|(path, _)| stale(path) && !files.contains_key(*path)) {
            changes.push(Change { path: path.clone(), was: Some(Mark::of(bytes)), now: None });
        }
        let removed = changes.len().saturating_sub(written);
        left.retain(|path, _| !stale(path) && !files.contains_key(path));
        Ok(Plan { root: root.to_path_buf(), changes, new, created, written, removed, left })
    }

    /// The same folder under another name: the plan before this one does the work.
    pub fn done_already(&mut self) {
        self.changes.clear();
        (self.written, self.removed) = (0, 0);
    }
}

/// The document of a designspace save.
#[derive(Clone, Copy)]
struct Document<'a> {
    path: &'a Path,
    was: Option<Mark>,
    bytes: &'a [u8],
}

impl Document<'_> {
    fn changes(&self) -> bool {
        self.was != Some(Mark::of(self.bytes))
    }
}

/// Does what `plans` say, and writes the designspace document they belong to, where its text differs. Tells whether it
/// did. What was in place when it fails is taken back by the run around it; what stays off the disk, here.
pub fn write(plans: &mut [Plan<'_>], document: Option<(&Path, &[u8])>) -> Result<bool> {
    let document = document.map(|(path, bytes)| Document { path, was: std::fs::read(path).ok().map(|bytes| Mark::of(&bytes)), bytes });
    let done = write_all(plans, document);
    if done.is_err() {
        for plan in plans.iter_mut().filter(|plan| plan.new) {
            std::mem::take(&mut plan.created).remove();
        }
    }
    done
}

fn write_all(plans: &mut [Plan<'_>], document: Option<Document<'_>>) -> Result<bool> {
    let changed = document.filter(Document::changes);
    let count = plans.iter().map(|plan| plan.changes.len()).sum::<usize>().saturating_add(usize::from(changed.is_some()));
    let diverted = plans.iter().any(|plan| output::diverted(&plan.root)) || document.is_some_and(|document| output::diverted(document.path));
    // One file is whole by itself.
    let recorded = count > 1 && !diverted;
    let records = if recorded { write_records(plans, document)? } else { Vec::new() };
    let mut files = Vec::new();
    // First once the records are in place, so that whoever opens the document finds them; else after the UFOs it names.
    if recorded && let Some(document) = changed {
        step();
        glyphcraft_format::write_unflushed(document.path, document.bytes)?;
        files.push(document.path.to_path_buf());
    }
    for plan in plans.iter_mut() {
        files.extend(apply(&plan.root, &plan.changes, recorded, &mut plan.created)?);
        plan.new = false;
    }
    if recorded {
        glyphcraft_format::flush(&files)?;
    } else if let Some(document) = changed {
        glyphcraft_format::write_atomic(document.path, document.bytes)?;
    }
    // The one the others count with goes last.
    records.iter().try_for_each(|record| remove(record))?;
    Ok(changed.is_some())
}

/// Writes the records of a save, the one that makes it count last. Gives where they are, in that order.
fn write_records(plans: &[Plan<'_>], document: Option<Document<'_>>) -> Result<Vec<PathBuf>> {
    let plans: Vec<&Plan<'_>> = plans.iter().filter(|plan| !plan.changes.is_empty()).collect();
    // One UFO alone counts by itself.
    let document = document.filter(|document| plans.len() > 1 || document.changes());
    let main = document.map(|document| beside(document.path));
    let mut out = Vec::new();
    let mut folders = Vec::new();
    for plan in plans {
        let root = resolved(&plan.root);
        let place = plan.root.join(NAME);
        let id = write_record(&place, main.as_ref().map(|main| from_folder(&root, &resolved(main))), Vec::new(), &plan.changes)?;
        out.push(place);
        folders.push((root, id));
    }
    if let (Some(document), Some(main)) = (document, main) {
        let dir = resolved(&main).parent().map(Path::to_path_buf).unwrap_or_default();
        let folders = folders.into_iter().map(|(root, id)| (from_folder(&dir, &root), id)).collect();
        let name = document.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let own = document.changes().then(|| Change { path: name, was: document.was, now: Some(Cow::Borrowed(document.bytes)) });
        write_record(&main, None, folders, own.as_slice())?;
        out.push(main);
    }
    Ok(out)
}

fn write_record(place: &Path, with: Option<String>, folders: Vec<(String, u64)>, changes: &[Change<'_>]) -> Result<u64> {
    step();
    let files = changes.iter().map(|change| Entry { path: change.path.clone(), was: change.was, now: change.now.as_deref().map(Mark::of) });
    let head = Head { process: std::process::id(), with, folders, files: files.collect() };
    let head = serde_json::to_vec(&head).map_err(|e| EngineError::Internal(e.to_string()))?;
    let id = checksum(&head);
    glyphcraft_format::write_record(place, |out| {
        writeln!(out, "{MAGIC}{id:016x}")?;
        out.write_all(&head)?;
        out.write_all(b"\n")?;
        for bytes in changes.iter().filter_map(|change| change.now.as_deref()) {
            out.write_all(bytes)?;
        }
        Ok(0)
    })?;
    Ok(id)
}

/// `to` as it is reached from the folder `from`, with `/`; both without links.
fn from_folder(from: &Path, to: &Path) -> String {
    let (from, to): (Vec<Component<'_>>, Vec<Component<'_>>) = (from.components().collect(), to.components().collect());
    let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..".to_string(), from.len().saturating_sub(same));
    up.chain(to.iter().skip(same).map(|part| part.as_os_str().to_string_lossy().into_owned())).collect::<Vec<_>>().join("/")
}

/// Makes the `changes` under `root` and gives the files they are about. `recorded`: without waiting for the disk.
fn apply(root: &Path, changes: &[Change<'_>], recorded: bool, created: &mut Created) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for change in changes {
        step();
        let target = safe_join(root, &change.path)?;
        let folder = target.parent().filter(|folder| *folder != root);
        match &change.now {
            Some(bytes) => {
                if let Some(folder) = folder {
                    created.folder(folder)?;
                }
                if recorded { glyphcraft_format::write_unflushed(&target, bytes)? } else { created.file(&target, bytes)? }
            }
            // The stopped save had removed it.
            None if recorded && std::fs::symlink_metadata(&target).is_err() => {}
            None => {
                output::remove_file(&target).map_err(|e| crate::io::io_err("remove", &target, e))?;
                if !output::dry_run() {
                    glyphcraft_format::written::record(root);
                }
                // A layer folder left empty goes too.
                if let Some(folder) = folder
                    && std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none())
                {
                    output::remove_dir(folder).map_err(|e| crate::io::io_err("remove", folder, e))?;
                }
            }
        }
        files.push(target);
    }
    Ok(files)
}

/// Comes before each change of the disk, where a test ends the process.
fn step() {
    #[cfg(test)]
    tests::step();
}

#[cfg(test)]
#[path = "folder_save_tests.rs"]
mod tests;
