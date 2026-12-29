//! Part of `include_files`: what more than one area uses of it.

pub use glyphcraft_fea::IncludeTexts;

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use glyphcraft_compile::live::feature_code;
use glyphcraft_fea::{IncludedFile, Limits, VirtualFiles, included_files};
use glyphcraft_model::Font;

use crate::{DocState, Result, Session, file_access};

/// What the root of the code is called; no file on disk is looked for under it.
const ROOT: &str = "features.fea";

/// The included files a document changed.
#[derive(Clone, Debug, Default)]
pub struct IncludeState {
    /// The text of every file changed here, also of one written or put back since.
    texts: IncludeTexts,
    /// What each of these files was when its text was read or written here.
    pub disk: Arc<BTreeMap<PathBuf, OnDisk>>,
    /// Those of `texts` that differ from it.
    pub changed: IncludeTexts,
    /// What each file of `texts` was called when its text was changed: its path from the folder includes are read from.
    pub names: Arc<BTreeMap<PathBuf, String>>,
    /// The files the running command wrote ([`IncludeState::begin_command`]).
    writes: Vec<Write>,
}

/// The state of a file on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnDisk {
    /// Its [`version`].
    pub version: u64,
    /// The changes of its text began from another state: writing them would replace what nobody saw here.
    pub unseen: bool,
}

impl OnDisk {
    /// The state of a file that was read or written here.
    pub fn known(version: u64) -> Self {
        Self { version, unseen: false }
    }
}

/// A file a command wrote its changed text into.
#[derive(Clone, Debug)]
pub struct Write {
    path: PathBuf,
    /// Its [`version`] now.
    now: u64,
    /// What it held before, when that was text.
    before: Option<Arc<str>>,
}

/// Tells two states of a file apart.
pub fn version(bytes: &[u8]) -> u64 {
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
    pub fn swap(&mut self, step: &IncludeTexts) -> IncludeTexts {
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

    pub fn set(&mut self, path: PathBuf, name: String, text: Arc<str>, disk: OnDisk) {
        Arc::make_mut(&mut self.disk).insert(path.clone(), disk);
        Arc::make_mut(&mut self.names).insert(path.clone(), name);
        self.texts.insert(path, text);
        self.compare();
    }

    /// The text of the file at `path` was written into it; it held `before`.
    pub fn written(&mut self, path: PathBuf, text: &str, before: Option<Arc<str>>) {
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
    pub fn relocate(&mut self, moves: &[Move]) {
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
pub fn relocated(texts: &IncludeTexts, moves: &[Move]) -> IncludeTexts {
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
pub fn beside(dir: &Path, name: &str) -> PathBuf {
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
pub fn bytes(texts: &IncludeTexts) -> usize {
    texts.iter().fold(0, |sum, (_, text)| sum.saturating_add(text.len()))
}

/// Adds the texts of `more` for files `into` has none of.
pub fn keep_first(into: &mut IncludeTexts, more: &IncludeTexts) {
    for (path, text) in more.iter() {
        if into.get(path).is_none() {
            into.insert(path.clone(), Arc::clone(text));
        }
    }
}

/// Gives the newest undo step the texts it puts back.
pub fn note(doc: &mut DocState, before: IncludeTexts) {
    if let Some(step) = doc.history.undo.last_mut() {
        step.approx_bytes = step.approx_bytes.saturating_add(bytes(&before));
        step.includes = before;
    }
}

/// The names and texts of the files the code of `font` includes, `path` being the font's file and `changed` the texts that
/// stand for files changed here. They are read now, as a compile reads them; without an include nothing is. A file that
/// cannot be read is left out.
pub fn texts(font: &Font, path: Option<&Path>, changed: &IncludeTexts) -> Vec<(String, Arc<str>)> {
    let files = included_by(font, path.and_then(crate::cmd::source_feature_dir), changed);
    files.into_iter().filter_map(|file| Some((file.name, file.text.ok()?))).collect()
}

/// [`texts`] of the active document's code.
pub fn active_texts(s: &Session) -> Result<Vec<(String, Arc<str>)>> {
    let doc = s.doc()?;
    Ok(texts(&doc.font, doc.path.as_deref(), doc.changed_includes()))
}

/// [`included`] for the code of `font`, with the texts `changed` in place of their files.
pub fn included_by(font: &Font, dir: Option<PathBuf>, changed: &IncludeTexts) -> Vec<IncludedFile> {
    included_from(feature_code(font), dir, changed)
}

/// [`included_by`] for any pieces of code.
pub(crate) fn included_from<'a>(pieces: impl Iterator<Item = &'a str>, dir: Option<PathBuf>, changed: &IncludeTexts) -> Vec<IncludedFile> {
    let code: Vec<&str> = pieces.filter(|code| code.contains("include")).collect();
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

/// A file that has another path in the new folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
    /// The [`version`] of the file there when it holds the text of this one; `None`: a different file has its place.
    pub written: Option<u64>,
}
