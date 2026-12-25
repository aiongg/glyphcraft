//! The files the feature code includes, and the texts of them changed here (rows `features.includedFiles.*`).
//!
//! A document keeps a changed text beside its font ([`IncludeState`]), by the file's path with links followed. Every
//! compile reads it in place of the file ([`DocState::changed_includes`]), so previews, checks and exports follow it
//! before anything is written. A change is one undo step ([`crate::HistoryEntry::includes`]) and unsaved work
//! ([`DocState::modified`]). [`write_command`] writes the files; a save of the font writes them only when told to
//! ([`with_save`]).
//!
//! [`files`] lists what the code includes, within the compiler's limits and the folders that may be read
//! ([`crate::file_access`]). A file that changed on disk since its text was read here is written only when the caller
//! names it. Recovery copies hold the font alone: a crash loses texts that were not written.
//!
//! A changed text can wait for a file that whoever asks may not read ([`Place::Hidden`]). A reply then has the name the
//! code gives it and one fixed sentence, whatever is at its place and wherever a link leads.
//!
//! [`bring_along`] writes the files into another folder the font goes to; a save there uses it ([`with_save`]).
//!
//! # What is remembered of a file
//!
//! Two facts of every file whose text was changed here:
//!
//! - The **text** the document has for it. It belongs to the font's history: undo, redo and a command that fails take it
//!   back with the font.
//! - The **state on disk** the document last read or wrote. It is a fact about the disk, so undo and redo leave it alone,
//!   and a command that fails and leaves the file written keeps the new state ([`IncludeState::keep_writes`]).
//!
//! The rules, whatever the order of edits, writes, undo steps, changes by other programs and saves elsewhere:
//!
//! 1. The file is *changed* while the text differs from the state on disk. Only then the text stands for the file;
//!    otherwise the document reads what the file holds now, also what another program wrote into it.
//! 2. It is in *conflict* while it is changed and the file holds neither the state on disk nor the text, or holds a state
//!    the change did not begin from ([`OnDisk::unseen`]). Then it is written only when the caller names it.
//! 3. A change of an unchanged file makes what the file holds the state on disk, also when it began from an older text, so
//!    undo comes back to an unchanged file. A change of a changed file, undo and redo leave the state as it is. A write
//!    makes the text the state.
//! 4. When the font goes to another folder, both facts go along to the file's new place. A changed text that was written
//!    there is the state there. An unchanged file keeps both facts, so a text that comes back by undo or redo is in
//!    conflict with what another program had written before.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use glyphcraft_compile::live::feature_code;
pub use glyphcraft_fea::IncludeTexts;
use glyphcraft_fea::{IncludedFile, Limits, VirtualFiles, included_files};
use glyphcraft_model::Font;
use serde_json::{Map, Value, json};

use crate::cmd::features_compile::positions;
use crate::feature_state::SessionFeaturesExt as _;
use crate::file_access::{Access, AutomationRoots};
use crate::io::{self, SaveFormat};
use crate::params::Params;
use crate::{DocState, EngineError, Result, Session, file_access, push_undo};

/// The label of the undo step a change makes.
const LABEL: &str = "Edit Included File";
/// What the root of the code is called; no file on disk is looked for under it.
const ROOT: &str = "features.fea";

/// The included files a document changed.
#[derive(Clone, Debug, Default)]
pub struct IncludeState {
    /// The text of every file changed here, also of one written or put back since.
    texts: IncludeTexts,
    /// What each of these files was when its text was read or written here.
    disk: Arc<BTreeMap<PathBuf, OnDisk>>,
    /// Those of `texts` that differ from it.
    changed: IncludeTexts,
    /// What each file of `texts` was called when its text was changed: its path from the folder includes are read from.
    names: Arc<BTreeMap<PathBuf, String>>,
    /// The files the running command wrote ([`IncludeState::begin_command`]).
    writes: Vec<Write>,
}

/// The state of a file on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OnDisk {
    /// Its [`version`].
    version: u64,
    /// The changes of its text began from another state: writing them would replace what nobody saw here.
    unseen: bool,
}

impl OnDisk {
    /// The state of a file that was read or written here.
    fn known(version: u64) -> Self {
        Self { version, unseen: false }
    }
}

/// A file a command wrote its changed text into.
#[derive(Clone, Debug)]
struct Write {
    path: PathBuf,
    /// Its [`version`] now.
    now: u64,
    /// What it held before, when that was text.
    before: Option<Arc<str>>,
}

/// Tells two states of a file apart.
fn version(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

impl IncludeState {
    pub fn changed(&self) -> &IncludeTexts {
        &self.changed
    }

    fn compare(&mut self) {
        let differs = |path: &Path, text: &str| self.disk.get(path).map(|disk| disk.version) != Some(version(text.as_bytes()));
        self.changed = self.texts.iter().filter(|(path, text)| differs(path, text)).map(|(path, text)| (path.clone(), Arc::clone(text))).collect();
    }

    /// Puts the texts of an undo or redo step back; returns those they replace.
    pub(crate) fn swap(&mut self, step: &IncludeTexts) -> IncludeTexts {
        if step.is_empty() {
            return IncludeTexts::default();
        }
        let mut before = IncludeTexts::default();
        for (path, text) in step.iter() {
            if let Some(was) = self.texts.insert(path.clone(), Arc::clone(text)) {
                before.insert(path.clone(), was);
            }
        }
        self.compare();
        before
    }

    fn set(&mut self, path: PathBuf, name: String, text: Arc<str>, disk: OnDisk) {
        Arc::make_mut(&mut self.disk).insert(path.clone(), disk);
        Arc::make_mut(&mut self.names).insert(path.clone(), name);
        self.texts.insert(path, text);
        self.compare();
    }

    /// The text of the file at `path` was written into it; it held `before`.
    fn written(&mut self, path: PathBuf, text: &str, before: Option<Arc<str>>) {
        let now = version(text.as_bytes());
        Arc::make_mut(&mut self.disk).insert(path.clone(), OnDisk::known(now));
        self.writes.push(Write { path, now, before });
        self.compare();
    }

    /// A command starts: what it writes is kept track of from here.
    pub(crate) fn begin_command(&mut self) {
        self.writes.clear();
    }

    /// Takes over what the document `failed`, which a failed command left, knows of the files that command wrote and that
    /// still hold what it wrote: a batch puts its files back. The texts are those from before the command, so a file that
    /// holds another text now is changed. `here`: the document had the same path then; the files of another folder are
    /// none of this document's.
    pub(crate) fn keep_writes(&mut self, failed: &IncludeState, here: bool) {
        for (i, write) in failed.writes.iter().enumerate() {
            let last = !failed.writes.iter().skip(i.saturating_add(1)).any(|w| w.path == write.path);
            if !last || !file_access::read(&write.path).is_ok_and(|bytes| version(&bytes) == write.now) {
                continue;
            }
            // The document read an unchanged file from the disk, so its text was the one the first write replaced.
            let before = failed.writes.iter().find(|w| w.path == write.path).and_then(|w| w.before.clone());
            if let Some(before) = before.filter(|_| here && self.changed.get(&write.path).is_none()) {
                self.texts.insert(write.path.clone(), before);
            }
            if let Some(name) = failed.names.get(&write.path).filter(|_| here && self.names.get(&write.path).is_none()) {
                Arc::make_mut(&mut self.names).insert(write.path.clone(), name.clone());
            }
            Arc::make_mut(&mut self.disk).insert(write.path.clone(), OnDisk::known(write.now));
        }
        self.compare();
    }

    /// Goes on with the files of `moves` at their new paths (rule 4 of the module).
    fn relocate(&mut self, moves: &[Move]) {
        let was = Arc::clone(&self.disk);
        let disk = Arc::make_mut(&mut self.disk);
        for m in moves {
            disk.remove(&m.from);
        }
        for m in moves {
            let known = self.texts.get(&m.from).is_some();
            let state = match m.written {
                Some(there) if self.changed.get(&m.from).is_some() => Some(OnDisk::known(there)),
                // A file this document knew already gave its place to one it never changed: it reads the one there.
                Some(_) if !known => self.texts.get(&m.to).map(|text| OnDisk::known(version(text.as_bytes()))),
                _ => was.get(&m.from).copied(),
            };
            if let Some(state) = state {
                disk.insert(m.to.clone(), state);
            }
        }
        // A file keeps its name in the new folder.
        let names = Arc::clone(&self.names);
        for m in moves {
            if let Some(name) = names.get(&m.from) {
                Arc::make_mut(&mut self.names).insert(m.to.clone(), name.clone());
            }
        }
        self.texts = relocated(&self.texts, moves);
        self.compare();
    }
}

/// `texts` with those of the files of `moves` at their new paths.
fn relocated(texts: &IncludeTexts, moves: &[Move]) -> IncludeTexts {
    let mut out = IncludeTexts::default();
    for (path, text) in texts.iter() {
        let mut stays = true;
        for m in moves.iter().filter(|m| m.from == *path) {
            out.insert(m.to.clone(), Arc::clone(text));
            stays = false;
        }
        if stays && out.get(path).is_none() {
            out.insert(path.clone(), Arc::clone(text));
        }
    }
    out
}

/// The path `name`, as an include statement writes it, has from `dir`, a folder with its links followed. A `..` takes the
/// name before it off, as in the compiler: the disk is not asked, which would tell whether a folder of that name is there.
pub(crate) fn beside(dir: &Path, name: &str) -> PathBuf {
    let mut out = dir.to_path_buf();
    for part in Path::new(name).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

/// The bytes `texts` hold.
pub(crate) fn bytes(texts: &IncludeTexts) -> usize {
    texts.iter().fold(0, |sum, (_, text)| sum.saturating_add(text.len()))
}

/// Adds the texts of `more` for files `into` has none of.
pub(crate) fn keep_first(into: &mut IncludeTexts, more: &IncludeTexts) {
    for (path, text) in more.iter() {
        if into.get(path).is_none() {
            into.insert(path.clone(), Arc::clone(text));
        }
    }
}

/// Gives the newest undo step the texts it puts back.
pub(crate) fn note(doc: &mut DocState, before: IncludeTexts) {
    if let Some(step) = doc.history.undo.last_mut() {
        step.approx_bytes = step.approx_bytes.saturating_add(bytes(&before));
        step.includes = before;
    }
}

/// A message of the last compile about an included file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub error: bool,
    pub message: String,
    /// From 1.
    pub line: usize,
    /// Bytes of [`File::code`].
    pub range: (usize, usize),
}

/// A file the feature code includes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// Its path from the folder includes are read from.
    pub name: String,
    /// Its path with links followed; `None` when it was not read.
    pub path: Option<PathBuf>,
    /// Its text as an editor shows it: every line ends in `\n`, without a byte order mark.
    pub code: Arc<str>,
    /// The text as the file holds it.
    stored: Arc<str>,
    /// Changed here and not written.
    pub changed: bool,
    /// Changed here, and by something else on disk since: writing it would replace that.
    pub conflict: bool,
    /// Why it cannot be changed.
    pub locked: Option<String>,
    /// Why it was not read.
    pub unread: Option<String>,
}

impl File {
    /// Stands for the file `name`, which the code included when a text was typed in it, and does not any more.
    pub fn gone(name: String) -> File {
        let why = || Some("the feature code does not include it any more".to_string());
        File { name, path: None, code: Arc::from(""), stored: Arc::from(""), changed: false, conflict: false, locked: why(), unread: why() }
    }

    /// Why its text can't be changed.
    pub fn refusal(&self) -> Option<&str> {
        self.unread.as_deref().or(self.locked.as_deref())
    }

    /// Tells this text from a later one, for `version` of `font.features.setIncluded`.
    pub fn version(&self) -> String {
        format!("{:016x}", version(self.stored.as_bytes()))
    }
}

/// The files on disk the active document's feature code includes, in the order it reads them. They are read now.
pub fn files(s: &Session) -> Result<Vec<File>> {
    let doc = s.doc()?;
    Ok(included(doc, folder(doc)).into_iter().map(|file| describe(doc, file)).collect())
}

/// The folder the code of `doc` reads its includes from.
fn folder(doc: &DocState) -> Option<PathBuf> {
    doc.path.as_deref().and_then(crate::cmd::source_feature_dir)
}

/// The names and texts of the files the code of `font` includes, `path` being the font's file and `changed` the texts that
/// stand for files changed here. They are read now, as a compile reads them; without an include nothing is. A file that
/// cannot be read is left out.
pub(crate) fn texts(font: &Font, path: Option<&Path>, changed: &IncludeTexts) -> Vec<(String, Arc<str>)> {
    let files = included_by(font, path.and_then(crate::cmd::source_feature_dir), changed);
    files.into_iter().filter_map(|file| Some((file.name, file.text.ok()?))).collect()
}

/// [`texts`] of the active document's code.
pub(crate) fn active_texts(s: &Session) -> Result<Vec<(String, Arc<str>)>> {
    let doc = s.doc()?;
    Ok(texts(&doc.font, doc.path.as_deref(), doc.changed_includes()))
}

/// The files the code of `doc` includes, read from the folder `dir`.
fn included(doc: &DocState, dir: Option<PathBuf>) -> Vec<IncludedFile> {
    included_by(&doc.font, dir, doc.changed_includes())
}

/// [`included`] for the code of `font`, with the texts `changed` in place of their files.
fn included_by(font: &Font, dir: Option<PathBuf>, changed: &IncludeTexts) -> Vec<IncludedFile> {
    let code: Vec<&str> = feature_code(font).filter(|code| code.contains("include")).collect();
    if code.is_empty() {
        return Vec::new();
    }
    let Ok(mut code) = VirtualFiles::new(ROOT, &code.join("\n")) else { return Vec::new() };
    if let Some(dir) = dir {
        code = code.with_include_dir(dir);
    }
    if let Some(check) = file_access::include_check() {
        code = code.with_include_check(check);
    }
    code = code.with_include_texts(changed.clone());
    included_files(&code, &Limits::default())
}

fn describe(doc: &DocState, file: IncludedFile) -> File {
    let IncludedFile { name, path, text, lossy, .. } = file;
    let (stored, unread) = match text {
        Ok(text) => (text, None),
        Err(why) => (Arc::from(""), Some(why)),
    };
    let changed = path.as_ref().is_some_and(|p| doc.changed_includes().get(p).is_some());
    let conflict = changed && path.as_ref().is_some_and(|p| moved_on(doc, p, &stored).unwrap_or(true));
    let locked = match &path {
        None => Some("it was not read".to_string()),
        Some(_) if lossy => Some("it is not UTF-8 text".to_string()),
        Some(path) => write_refused(path),
    };
    File { name, path, code: Arc::from(shown(&stored)), stored, changed, conflict, locked, unread }
}

/// Why the file at `path` cannot be written, as far as that can be told before it is.
fn write_refused(path: &Path) -> Option<String> {
    if cfg!(target_arch = "wasm32") {
        return Some("the browser has no file system".into());
    }
    if let Err(why) = file_access::check_write(path) {
        return Some(why);
    }
    if !writable(path, false) {
        return Some("the file is read-only".into());
    }
    path.parent().is_some_and(|folder| !writable(folder, true)).then(|| "its folder is read-only".into())
}

/// Whether the system lets this process write the file, or make files in the `folder`, at `path`. That depends on the
/// user, the rights and the volume, so the system is asked; neither the file nor its time changes. A path where nothing
/// is counts as writable: the write says what is wrong.
#[cfg(unix)]
fn writable(path: &Path, folder: bool) -> bool {
    use rustix::fs::{Access as Right, access};
    let right = if folder { Right::WRITE_OK | Right::EXEC_OK } else { Right::WRITE_OK };
    access(path, right).map_or_else(|e| e == rustix::io::Errno::NOENT, |()| true)
}

/// As on Unix, for files alone: Windows marks usual folders as read-only, which says nothing about writing in them. The
/// file is opened for writing and closed. One another program holds open counts as writable.
#[cfg(not(unix))]
fn writable(path: &Path, folder: bool) -> bool {
    folder || !std::fs::OpenOptions::new().write(true).open(path).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
}

/// Whether writing `text` into the file at `path` would replace what was not read here (rule 2 of the module). A file that
/// is gone counts as such; `Err` says why it cannot be read. A text can wait for a file that may not be read any more, so
/// that is asked before anything is told of the file.
fn moved_on(doc: &DocState, path: &Path, text: &str) -> std::result::Result<bool, String> {
    file_access::check_read(path)?;
    if !path.exists() {
        return Ok(true);
    }
    let now = version(&io::read_file(path).map_err(|e| e.to_string())?);
    let seen = doc.includes.disk.get(path) == Some(&OnDisk::known(now));
    Ok(!seen && now != version(text.as_bytes()))
}

// ── Line ends ───────────────────────────────────────────────────────────────────────────────────

/// The lines of `text`, each with the line end it has.
fn lines(text: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['\n', '\r']) {
        let (line, tail) = rest.split_at(at);
        let end = tail.split_at(if tail.starts_with("\r\n") { 2 } else { 1 });
        out.push((line, end.0));
        rest = end.1;
    }
    out.push((rest, ""));
    out
}

/// `stored` as an editor shows it.
fn shown(stored: &str) -> String {
    let text = stored.strip_prefix('\u{feff}').unwrap_or(stored);
    if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.to_string() }
}

/// Where the byte `at` of `stored` is in [`shown`].
fn shown_at(stored: &str, at: usize) -> usize {
    let mark = stored.len() - stored.strip_prefix('\u{feff}').unwrap_or(stored).len();
    let pairs = stored.as_bytes().iter().zip(stored.as_bytes().iter().skip(1)).take(at).filter(|pair| *pair == (&b'\r', &b'\n')).count();
    at.saturating_sub(mark).saturating_sub(pairs)
}

/// `code`, an edit of [`shown`], as the file holds it: the lines at the start and at the end that stayed keep the ends
/// they had, those between get the end most lines have. A byte order mark stays.
fn stored_as(stored: &str, code: &str) -> String {
    let (mark, text) = match stored.strip_prefix('\u{feff}') {
        Some(text) => ("\u{feff}", text),
        None => ("", stored),
    };
    let (before, now) = (lines(text), lines(code.strip_prefix('\u{feff}').unwrap_or(code)));
    let count = |end: &str| before.iter().filter(|line| line.1 == end).count();
    let usual = ["\n", "\r\n", "\r"].into_iter().rev().max_by_key(|end| count(end)).unwrap_or("\n");
    let head = before.iter().zip(now.iter()).take_while(|(a, b)| a.0 == b.0).count();
    let tail = before.iter().rev().zip(now.iter().rev()).take_while(|(a, b)| a.0 == b.0).count().min(before.len().min(now.len()) - head);
    let mut out = String::with_capacity(stored.len().max(code.len()));
    out.push_str(mark);
    for (i, (line, end)) in now.iter().enumerate() {
        let left = now.len() - i;
        let was = if i < head {
            before.get(i)
        } else if left <= tail {
            before.get(before.len() - left)
        } else {
            None
        };
        out.push_str(line);
        // The last line has no end, and a line that was the last had none.
        out.push_str(match was {
            _ if end.is_empty() => "",
            Some((_, end)) if !end.is_empty() => end,
            _ => usual,
        });
    }
    out
}

// ── Changing and writing ────────────────────────────────────────────────────────────────────────

/// The included file called `name`.
fn named(s: &Session, p: &Params, name: &str) -> Result<File> {
    let found = files(s)?.into_iter().find(|f| f.name == name);
    found.ok_or_else(|| p.bad(format!("the feature code includes no file `{name}` (font.features.includedFiles lists them)")))
}

/// `font.features.setIncluded`, on the document it names, which need not be the active one.
pub(crate) fn set(s: &mut Session, p: &Params) -> Result<Value> {
    crate::cmd::in_document(s, p, |s| set_active(s, p))
}

fn set_active(s: &mut Session, p: &Params) -> Result<Value> {
    let code = p.str("code")?;
    let most = Limits::default().text_bytes;
    if code.len() > most {
        return Err(p.bad(format!("`code` holds more than the {most} bytes feature code may have")));
    }
    let read = match p.opt_str("version")? {
        Some(v) => Some(u64::from_str_radix(v, 16).map_err(|_| p.bad("`version` is one font.features.includedFiles gave"))?),
        None => None,
    };
    // A drag starts over from the font it began with, which holds no texts of files.
    if s.interaction().is_some() {
        return Err(EngineError::Interaction("an included file cannot be changed during a drag or a preview".into()));
    }
    let file = named(s, p, p.str("include")?)?;
    let refuse = |why: &str| p.bad(format!("`{}` cannot be changed: {why}", file.name));
    if let Some(why) = file.refusal() {
        return Err(refuse(why));
    }
    let Some(path) = file.path.clone() else { return Err(refuse("it was not read")) };
    let text: Arc<str> = Arc::from(stored_as(&file.stored, code));
    if text == file.stored {
        return Ok(json!({ "include": file.name, "changed": file.changed }));
    }
    let i = s.active.filter(|i| *i < s.docs.len()).ok_or(EngineError::NoDocument)?;
    let budget = s.undo_budget();
    let doc = s.docs.get_mut(i).ok_or(EngineError::NoDocument)?;
    let there = version(file.stored.as_bytes());
    let disk = match doc.includes.disk.get(&path) {
        Some(disk) if file.changed => *disk,
        _ => OnDisk { version: there, unseen: read.is_some_and(|read| read != there) },
    };
    let before: IncludeTexts = std::iter::once((path.clone(), Arc::clone(&file.stored))).collect();
    let (font, revision) = (Arc::clone(&doc.font), doc.revision);
    let mut dropped = None;
    match &mut s.batch {
        Some(batch) => {
            batch.changed(doc.id, font, revision, &[]);
            if let Some(of) = batch.before.iter_mut().find(|b| b.doc == doc.id) {
                keep_first(&mut of.includes, &before);
            }
        }
        None => {
            dropped = push_undo(doc, LABEL.into(), font, revision, Arc::default(), budget);
            note(doc, before);
        }
    }
    doc.includes.set(path.clone(), file.name.clone(), text, disk);
    doc.bump_revision();
    let changed = doc.includes.changed.get(&path).is_some();
    if let Some(dropped) = dropped {
        s.note_dropped(dropped);
    }
    Ok(json!({ "include": file.name, "changed": changed }))
}

/// A changed text not written yet.
struct Unwritten {
    /// What replies call its file.
    name: String,
    path: PathBuf,
    text: Arc<str>,
    place: Place,
}

/// Where the file of a changed text is, to whoever asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// The code reads it.
    Read,
    /// The code does not read it: it stopped including the file, or was saved into another folder. Its name is the whole
    /// path.
    Elsewhere,
    /// It may not be read, so nothing is told of it: neither where it is, nor whether it is there or changed.
    Hidden,
}

/// What a hidden file is called when the code that may be read does not name it.
const UNNAMED: &str = "an included file that may not be read";
/// Why a hidden file is not written.
const HIDDEN: &str = "it may not be read here, so it is not written either";

/// The texts not written yet, by name: the order of their paths would tell something of a hidden one.
fn unwritten(s: &Session) -> Result<Vec<Unwritten>> {
    let doc = s.doc()?;
    if doc.changed_includes().is_empty() {
        return Ok(Vec::new());
    }
    let known = included(doc, folder(doc));
    let called = |path: &Path| {
        if !file_access::may_name(path) {
            // Only what the code says and what the file was called when its text was changed: the disk is not asked.
            let was = doc.includes.names.get(path);
            let says = was.and_then(|was| known.iter().find(|f| f.tried.contains(was)));
            return (says.map_or_else(|| UNNAMED.to_string(), |f| f.name.clone()), Place::Hidden);
        }
        let read = known.iter().find(|f| f.path.as_deref() == Some(path));
        read.map_or_else(|| (path.display().to_string(), Place::Elsewhere), |f| (f.name.clone(), Place::Read))
    };
    let mut out: Vec<Unwritten> = Vec::new();
    for (path, text) in doc.changed_includes().iter() {
        let (name, place) = called(path);
        out.push(Unwritten { name, path: path.clone(), text: Arc::clone(text), place });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// An included file a save asks about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub name: String,
    /// Its text was changed here, and the file by something else on disk since: writing it would replace that. Also said
    /// of every file that may not be read.
    pub conflict: bool,
    /// It goes along into the folder the font is saved into, and a different file has its place there.
    pub taken: bool,
    /// The code does not read it from where the font is now: a changed text that could not go along into the folder the
    /// font was saved into, or one the code stopped including. The name is the whole path, and Write changes that file.
    pub elsewhere: bool,
}

impl Waiting {
    /// As `file.questions` and `ui.inspect` list it.
    pub fn json(&self) -> Value {
        let mut out = json!({ "include": self.name, "conflict": self.conflict });
        if let Some(map) = out.as_object_mut() {
            for (key, _) in [("taken", self.taken), ("elsewhere", self.elsewhere)].into_iter().filter(|(_, is)| *is) {
                map.insert(key.into(), json!(true));
            }
        }
        out
    }
}

/// The included files the save with the parameters `given` asks about: those changed here that it would leave unwritten
/// where they are, and those whose place in the folder it goes to another file has.
pub fn waiting(s: &Session, given: &Value) -> Result<Vec<Waiting>> {
    let doc = s.doc()?;
    let going = going(s, &Params::new("file.saveAs", given)?);
    let mut out = Vec::new();
    for Unwritten { name, path, text, place } in unwritten(s)? {
        if !goes(&going, &path) {
            let conflict = place == Place::Hidden || moved_on(doc, &path, &text).unwrap_or(true);
            out.push(Waiting { name, conflict, taken: false, elsewhere: place == Place::Elsewhere });
        }
    }
    let taken = going.into_iter().filter(|a| matches!(a.fate, Fate::Goes { there: There::Another, .. }));
    out.extend(taken.map(|a| Waiting { name: a.name, conflict: false, taken: true, elsewhere: false }));
    Ok(out)
}

/// The parameters `given` of a save that writes `includes` too, also over what it would replace.
pub fn write_with(given: &Map<String, Value>, includes: &[Waiting]) -> Map<String, Value> {
    let mut out = given.clone();
    out.insert("includedFiles".into(), json!("write"));
    let replace: Vec<&str> = includes.iter().filter(|w| w.conflict || w.taken).map(|w| w.name.as_str()).collect();
    if !replace.is_empty() {
        out.insert("replaceIncluded".into(), json!(replace));
    }
    out
}

/// Refuses to write `texts` when one of the files cannot be written, or changed on disk since it was read here and
/// `replace` does not say yes to its name. `key` is the parameter that names those.
fn check(s: &Session, p: &Params, texts: &[Unwritten], key: &str, replace: &dyn Fn(&str) -> bool) -> Result<()> {
    let doc = s.doc()?;
    for Unwritten { name, path, text, place } in texts {
        if *place == Place::Hidden {
            return Err(p.bad(format!("`{name}` cannot be written: {HIDDEN}")));
        }
        if let Some(why) = write_refused(path) {
            return Err(p.bad(format!("`{name}` cannot be written: {why}")));
        }
        if moved_on(doc, path, text).map_err(|why| p.bad(why))? && !replace(name) {
            return Err(p.bad(format!("`{name}` changed on disk since it was read; name it in `{key}` to replace it")));
        }
    }
    Ok(())
}

/// Writes `texts` into their files, which [`check`] let pass. One that cannot be written does not keep the others from
/// it. Returns the names of those written, and a sentence for each of the others.
fn put(s: &mut Session, texts: Vec<Unwritten>) -> Result<(Vec<String>, Vec<String>)> {
    let doc = s.doc_mut()?;
    let (mut written, mut failed) = (Vec::new(), Vec::new());
    for Unwritten { name, path, text, .. } in texts {
        let before = io::read_file(&path).ok().and_then(|bytes| String::from_utf8(bytes).ok()).map(Arc::from);
        match glyphcraft_format::write_atomic(&path, text.as_bytes()) {
            Ok(()) => {
                doc.includes.written(path, &text, before);
                doc.bump_revision();
                written.push(name);
            }
            Err(e) => failed.push(format!("`{name}` was not written: {e}")),
        }
    }
    Ok((written, failed))
}

/// `font.features.writeIncluded`.
pub(crate) fn write_command(s: &mut Session, p: &Params) -> Result<Value> {
    let only = p.opt_strings("includes")?;
    let forced: Vec<&str> = match p.get("force") {
        Some(Value::Bool(_)) | None => Vec::new(),
        Some(_) => p.opt_strings("force")?.unwrap_or_default(),
    };
    let every = p.get("force") == Some(&Value::Bool(true));
    let mut texts = unwritten(s)?;
    if let Some(only) = &only {
        if let Some(unknown) = only.iter().find(|name| !texts.iter().any(|t| t.name == **name)) {
            return Err(p.bad(format!("`{unknown}` is no included file with changes that are not written")));
        }
        texts.retain(|t| only.contains(&t.name.as_str()));
    }
    check(s, p, &texts, "force", &|name| every || forced.contains(&name))?;
    let (written, failed) = put(s, texts)?;
    if !failed.is_empty() {
        let mut why = failed.join("; ");
        if !written.is_empty() {
            let names: Vec<String> = written.iter().map(|name| format!("`{name}`")).collect();
            why.push_str(&format!("; written all the same: {}", names.join(", ")));
        }
        return Err(p.bad(why));
    }
    let left: Vec<String> = unwritten(s)?.into_iter().map(|t| t.name).collect();
    Ok(json!({ "written": written, "unwritten": left }))
}

/// Saves the font with `save`; `includedFiles` of `p` says what becomes of the included files changed here. When the save
/// makes the code read its includes from another folder, they go along ([`bring_along`]), as they were changed here. The
/// reply names what was written and what was not.
///
/// The files are checked before the font is saved and written after it, so a refusal, of a file or of the font, leaves
/// everything as it was. A write that fails after the font was saved is a warning: the text stays unsaved.
pub(crate) fn with_save(s: &mut Session, p: &Params, save: impl FnOnce(&mut Session) -> Result<Value>) -> Result<Value> {
    // What follows is about the active document.
    crate::cmd::of_active(s, p)?;
    let replace = p.opt_strings("replaceIncluded")?.unwrap_or_default();
    let replaced = |name: &str| replace.contains(&name);
    let writes = match p.opt_str("includedFiles")? {
        Some("write") => s.active().is_some(),
        None | Some("leave") => false,
        Some(other) => return Err(p.bad(format!("`includedFiles` is \"write\" or \"leave\", got \"{other}\""))),
    };
    let places = next_folder(s, p);
    let mut texts = Vec::new();
    if writes {
        // One that goes along is written there alone.
        let going = going(s, p);
        texts = unwritten(s)?;
        texts.retain(|t| !goes(&going, &t.path));
        check(s, p, &texts, "replaceIncluded", &replaced)?;
    }
    let mut reply = save(s)?;
    let (written, mut warnings) = if texts.is_empty() { Default::default() } else { put(s, texts)? };
    let brought = places.map(|(from, to)| follow_font(s, &from, to, &replaced)).unwrap_or_default();
    let unsaved: Vec<String> = unwritten(s).unwrap_or_default().into_iter().map(|t| t.name).collect();
    if let Some(map) = reply.as_object_mut() {
        for (key, names) in [("includedFilesWritten", written), ("includedFilesBrought", brought.names), ("includedFilesUnsaved", unsaved)] {
            if !names.is_empty() {
                map.insert(key.into(), json!(names));
            }
        }
        if !brought.left.is_empty() {
            let left: Vec<Value> = brought.left.iter().map(|(name, why)| json!({ "include": name, "why": why })).collect();
            map.insert("includedFilesLeft".into(), json!(left));
        }
        warnings.extend(brought.left.into_iter().map(|(_, why)| why));
        if !warnings.is_empty() {
            map.insert("warnings".into(), json!([warnings.join("; ")]));
        }
    }
    Ok(reply)
}

/// After a save that took the font from the folder `from` to `to`: the included files go along, and the document and its
/// undo steps go on with them there.
fn follow_font(s: &mut Session, from: &IncludeFolder, to: IncludeFolder, replace: &dyn Fn(&str) -> bool) -> Brought {
    let Ok(doc) = s.doc_mut() else { return Brought::default() };
    // The file says it better than the forecast; a dry run wrote none.
    let to = doc.path.as_deref().and_then(|path| IncludeFolder::at(path, io::feature_dir)).unwrap_or(to);
    if from.same(&to) {
        return Brought::default();
    }
    let brought = bring_along(doc, from, &to, replace);
    let id = doc.id;
    doc.includes.relocate(&brought.moves);
    for step in doc.history.undo.iter_mut().chain(doc.history.redo.iter_mut()).filter(|step| !step.includes.is_empty()) {
        step.includes = relocated(&step.includes, &brought.moves);
    }
    if !brought.moves.is_empty() || !brought.left.is_empty() {
        doc.bump_revision();
    }
    if let Some(batch) = s.batch.as_mut() {
        for b in batch.before.iter_mut().filter(|b| b.doc == id) {
            b.includes = relocated(&b.includes, &brought.moves);
        }
    }
    brought
}

/// Refuses to close a document with changed texts, which a save of the font does not write.
pub(crate) fn refuse_loss(s: &Session, p: &Params) -> Result<()> {
    let names: Vec<String> = unwritten(s)?.into_iter().map(|t| format!("`{}`", t.name)).collect();
    if names.is_empty() {
        return Ok(());
    }
    Err(p.bad(format!(
        "included files have unsaved changes ({}): write them with `font.features.writeIncluded`, or pass discard: true",
        names.join(", ")
    )))
}

// ── Into another folder ─────────────────────────────────────────────────────────────────────────

/// The folder a font's includes are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IncludeFolder {
    dir: PathBuf,
    /// The folder of the font's file when `dir` lies in it (a designspace with its UFOs in a folder), else `dir`. Nothing
    /// is brought along from outside of it, or written there.
    root: PathBuf,
}

impl IncludeFolder {
    /// That of the source at `path`, which `dir` gives for its absolute path.
    pub(crate) fn at(path: &Path, dir: impl FnOnce(&Path) -> Option<PathBuf>) -> Option<Self> {
        let path = glyphcraft_format::output::absolute(path).ok()?;
        let dir = dir(path.as_path())?;
        let holds = |root: &&Path| dir.strip_prefix(root).is_ok_and(|rest| rest.components().all(|c| matches!(c, Component::Normal(_))));
        let root = path.parent().filter(holds).map_or_else(|| dir.clone(), Path::to_path_buf);
        Some(Self { dir, root })
    }

    /// How many folders `dir` lies below `root`.
    fn depth(&self) -> usize {
        self.dir.strip_prefix(&self.root).map_or(0, |rest| rest.components().count())
    }

    /// Whether the two are one folder. Where a link leads counts only when both may be read.
    fn same(&self, other: &Self) -> bool {
        if [self, other].iter().any(|folder| file_access::check_read(&folder.dir).is_err()) {
            return self.dir == other.dir;
        }
        crate::cmd::file_io::resolved(&self.dir) == crate::cmd::file_io::resolved(&other.dir)
    }

    /// `path` with links followed; `Err` when one leads out of the folder.
    fn inside(&self, path: &Path) -> std::result::Result<PathBuf, String> {
        // A folder still to be made holds no links.
        if !self.root.exists() {
            return Ok(path.to_path_buf());
        }
        let text = path.to_str().ok_or("its path is not UTF-8 text")?;
        let root = AutomationRoots::new(None, Some(&self.root))?.ok_or("the folder cannot be read")?;
        root.resolved(text, Access::Write).map_err(|_| "a link there leads out of the font's folder".to_string())
    }
}

/// What stands at the place a file goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum There {
    Nothing,
    /// A file with the same content.
    Same,
    Another,
}

/// What becomes of an included file when the font goes to another folder.
enum Fate {
    /// The code finds it from there too.
    Found,
    /// It is not written, for the reason this sentence gives.
    Stays(String),
    /// Both paths have links followed.
    Goes { from: PathBuf, to: PathBuf, bytes: Vec<u8>, there: There },
}

struct Along {
    name: String,
    fate: Fate,
}

/// A file that has another path in the new folder.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Move {
    from: PathBuf,
    to: PathBuf,
    /// The [`version`] of the file there when it holds the text of this one; `None`: a different file has its place.
    written: Option<u64>,
}

/// What [`bring_along`] did.
#[derive(Debug, Default)]
pub(crate) struct Brought {
    /// The files that are in the new folder now, and read there.
    pub(crate) names: Vec<String>,
    /// Those that are not and that the code does not find from there, each with a sentence that says why.
    pub(crate) left: Vec<(String, String)>,
    moves: Vec<Move>,
}

/// The folders the code reads its includes from now and after the save `p` describes, when they are two.
fn next_folder(s: &Session, p: &Params) -> Option<(IncludeFolder, IncludeFolder)> {
    // The browser reads no includes.
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    let text = |key: &str| p.opt_str(key).ok().flatten();
    let doc = s.active()?;
    let (path, target) = (doc.path.as_deref()?, Path::new(text("path")?));
    // In place, and the disk may not be asked for the folder. `masterDir` and `normalize` can move the sources all the same.
    let moves = text("masterDir").is_some() || p.get("normalize") == Some(&Value::Bool(true));
    if !moves && file_access::check_read(path).is_err() && glyphcraft_format::output::absolute(target).is_ok_and(|target| target == path) {
        return None;
    }
    // Also a folder that may not be read: the code included files from there, and each says that it was not read. The source
    // that lies there is not asked for the folder.
    let now =
        IncludeFolder::at(
            path,
            |path| {
                if file_access::check_read(path).is_ok() { io::feature_dir(path) } else { path.parent().map(Path::to_path_buf) }
            },
        )?;
    let next = IncludeFolder::at(target, |path| {
        let folder = path.parent()?;
        if text("format").map_or_else(|| SaveFormat::of_path(path), SaveFormat::parse) != Some(SaveFormat::Designspace) {
            return Some(folder.to_path_buf());
        }
        let first = match text("masterDir") {
            Some(masters) => return Some(folder.join(masters)),
            None if p.get("normalize") == Some(&Value::Bool(true)) => None,
            None => glyphcraft_io_ufo::designspace::master_files(&doc.font).into_iter().next(),
        };
        first.and_then(|ufo| folder.join(ufo).parent().map(Path::to_path_buf)).or_else(|| Some(folder.to_path_buf()))
    })?;
    (!now.same(&next)).then_some((now, next))
}

/// What becomes of the included files with the save `p` describes; none when they stay where they are.
fn going(s: &Session, p: &Params) -> Vec<Along> {
    match (s.active(), next_folder(s, p)) {
        (Some(doc), Some((from, to))) => along(doc, &from, &to),
        _ => Vec::new(),
    }
}

/// Whether the file at `path` is one of `going` that goes to the new folder.
fn goes(going: &[Along], path: &Path) -> bool {
    going.iter().any(|a| matches!(&a.fate, Fate::Goes { from, .. } if from == path))
}

/// What becomes of each file the code of `doc` includes when the font goes from the folder `from` to `to`.
fn along(doc: &DocState, from: &IncludeFolder, to: &IncludeFolder) -> Vec<Along> {
    let up = from.depth().min(to.depth());
    let decide = |file: IncludedFile| {
        let fate = fate(&file, to, up).unwrap_or_else(Fate::Stays);
        Along { name: file.name, fate }
    };
    // A name with `..` finds a file inside through a folder outside only if that is there.
    let dir = Some(from.dir.clone()).filter(|dir| file_access::check_read(dir).is_ok());
    included(doc, dir).into_iter().map(decide).collect()
}

/// What becomes of `file`, whose name may climb `up` folders above the one includes are read from.
fn fate(file: &IncludedFile, to: &IncludeFolder, up: usize) -> std::result::Result<Fate, String> {
    let name = &file.name;
    if name.starts_with(['/', '\\']) || Path::new(name).is_absolute() {
        return Err(format!("`{name}` is an absolute path, which feature code cannot include"));
    }
    let (Some(from), Ok(text)) = (&file.path, &file.text) else {
        let place = beside(&crate::cmd::file_io::resolved(&to.dir), name);
        let why = file.text.as_ref().err().cloned().unwrap_or_else(|| format!("`{name}` was not read"));
        return if file_access::check_read(&place).is_ok() && place.is_file() { Ok(Fate::Found) } else { Err(why) };
    };
    let place = to.dir.join(name);
    if place.canonicalize().is_ok_and(|there| there == *from) {
        return Ok(Fate::Found);
    }
    if name.split('/').take_while(|part| *part == "..").count() > up {
        return Err(format!("`{name}` lies outside the font's folder and stays where it is"));
    }
    let refused = |why: String| format!("`{name}` was not brought along: {why}");
    let path = to.inside(&place).map_err(refused)?;
    file_access::check_write(&path).map_err(refused)?;
    // The text of one that is not UTF-8 is not what stands in it.
    let bytes = if file.lossy { io::read_file(from).map_err(|e| refused(e.to_string()))? } else { text.as_bytes().to_vec() };
    let there = there(&path, &bytes).map_err(refused)?;
    Ok(Fate::Goes { from: from.clone(), to: path, bytes, there })
}

/// What stands at `path`, where a file with `bytes` goes. Whether a file has these bytes is told only to who may read it.
fn there(path: &Path, bytes: &[u8]) -> std::result::Result<There, String> {
    if !glyphcraft_format::output::exists(path) {
        return Ok(There::Nothing);
    }
    let same = file_access::check_read(path).is_ok() && io::read_file(path).map_err(|e| e.to_string())? == bytes;
    Ok(if same { There::Same } else { There::Another })
}

/// The last part of a file's name.
fn base(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// Writes the files the code of `doc` includes, also those a file includes, into the folder `to`, where the font went from
/// the folder `from`: each at the place it has beside the font, with its text as changed here. The limits are those of the
/// compiler, and a file that includes itself is written once. The document itself stays as it is.
///
/// Not written, and named in [`Brought::left`]: a file outside the font's folder, one that cannot be read or written, and
/// one whose place a different file has, unless `replace` says yes to its name. A place another included file went to in
/// this run is never replaced: a link, or a file system that ignores case, can give two of them one place. A file the code
/// finds from the new folder too is neither written nor named. One that went along although the code reads another file
/// in its stead there is named too.
pub(crate) fn bring_along(doc: &DocState, from: &IncludeFolder, to: &IncludeFolder, replace: &dyn Fn(&str) -> bool) -> Brought {
    let mut out = Brought::default();
    let mut created = io::Created::default();
    // Where the files of this run are now.
    let mut places: Vec<PathBuf> = Vec::new();
    let place = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let folder = to;
    let all = along(doc, from, to);
    let names: Vec<String> = all.iter().map(|a| a.name.clone()).collect();
    for Along { name, fate } in all {
        let (from, to, bytes, mut there) = match fate {
            Fate::Found => continue,
            Fate::Stays(why) => {
                out.left.push((name, why));
                continue;
            }
            Fate::Goes { from, to, bytes, there } => (from, to, bytes, there),
        };
        let shared = places.contains(&place(&to));
        if shared {
            there = self::there(&to, &bytes).unwrap_or(There::Another);
        }
        if there == There::Another && (shared || !replace(&name)) {
            let what = if shared { "another included file went to its place" } else { "a different file is there" };
            let why = format!("`{name}` was not brought along: {what}");
            out.left.push((name, why));
            // Two files at one place would be one text: the second keeps its own, with its old path.
            if !shared {
                out.moves.push(Move { from, to, written: None });
            }
            continue;
        }
        if there != There::Same {
            let folder = to.parent().map_or(Ok(()), |folder| created.folder(folder));
            if let Err(e) = folder.and_then(|()| created.file(&to, &bytes)) {
                let why = format!("`{name}` was not brought along: {e}");
                out.left.push((name, why));
                continue;
            }
        }
        places.push(place(&to));
        out.moves.push(Move { from, to, written: Some(version(&bytes)) });
        out.names.push(name);
    }
    // An include is looked for from the font's folder before the folder of the file that holds it, so a file that stood in
    // the new folder already can hide one that went along.
    let now = if out.names.is_empty() { Vec::new() } else { included(doc, Some(folder.dir.clone())) };
    let hides = |name: &str| now.iter().find(|f| f.path.is_some() && base(&f.name) == base(name) && !names.contains(&f.name));
    let (hidden, read): (Vec<String>, Vec<String>) =
        std::mem::take(&mut out.names).into_iter().partition(|name| !now.iter().any(|f| f.name == *name) && hides(name).is_some());
    out.names = read;
    for name in hidden {
        let other = hides(&name).map(|f| f.name.clone()).unwrap_or_default();
        out.left.push((name.clone(), format!("the code reads `{other}` in the new folder and not `{name}`, which went along")));
    }
    out
}

// ── Problems ────────────────────────────────────────────────────────────────────────────────────

/// What the last compile says about `file`, and whether it read the code as it is now.
pub fn problems(s: &Session, file: &File) -> (Vec<Problem>, bool) {
    let Some(doc) = s.active() else { return (Vec::new(), false) };
    let Some(state) = s.feature_state_of(doc.id) else { return (Vec::new(), false) };
    if !state.is_current(s, doc) {
        return (Vec::new(), false);
    }
    let about: Vec<_> = state.diagnostics.iter().filter(|d| d.place.is_none() && d.diagnostic.file == file.name).map(|d| &d.diagnostic).collect();
    let most = file.code.len();
    let ranges: Vec<(usize, usize)> =
        about.iter().map(|d| (shown_at(&file.stored, d.span.start).min(most), shown_at(&file.stored, d.span.end).min(most))).collect();
    let starts: Vec<usize> = ranges.iter().map(|(start, _)| *start).collect();
    let places = positions(&file.code, &starts);
    let problems = about.iter().zip(ranges).zip(places);
    let problems = problems.map(|((d, range), (line, _))| Problem { error: d.is_error(), message: d.message.clone(), line, range });
    (problems.collect(), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_keeps_the_line_ends_and_the_byte_order_mark() {
        let edit = |stored: &str, change: &dyn Fn(&str) -> String| stored_as(stored, &change(&shown(stored)));
        assert_eq!(edit("\u{feff}a\r\nb\r\n", &|t| t.replace('b', "b2\nc")), "\u{feff}a\r\nb2\r\nc\r\n");
        assert_eq!(edit("a\nb\r\nc\n", &|t| t.replace('c', "d")), "a\nb\r\nd\n");
        assert_eq!(edit("a\r\nb", &|t| format!("{t}\nc")), "a\r\nb\r\nc");
        assert_eq!(edit("", &|_| "a\n".into()), "a\n");
        for text in ["", "a", "a\r\nb\n\rc\r", "\u{feff}\r\n"] {
            assert_eq!(edit(text, &str::to_string), text);
        }
        assert_eq!(shown_at("\u{feff}a\r\nb", 6), 2);
    }
}
