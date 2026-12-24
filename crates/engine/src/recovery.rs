//! Copies of unsaved work, kept beside the user's own files until the work is saved or closed.
//!
//! The session decides what is copied and when; a host ([`RecoveryHost`]) keeps the copies. [`encode`] says what a copy
//! holds (the document in the native format, whatever it was opened from) and `file.openRecovered` opens one. A
//! recovered document carries the file it came from; saving over that file asks first, as it does for a file something
//! else changed. The copy says which format that file has, since the font's own is another after an undo past a Save As.
//! The copy of a document a format module opened names the module and its parameters ([`OpenedThrough`]), so
//! the file is read the same way again. No copy is ever written into the user's own file.
//!
//! Open projects with unsaved changes are copied the same way, in the project format with the extension
//! [`PROJECT_EXTENSION`]; `project.openRecovered` opens one. A project's id is offset by [`PROJECT_BASE`] in the host's
//! calls, so a project and a font document never share one.
//!
//! [`Session::recovery_tick`] hands the host a snapshot of every document with unsaved changes that changed since its
//! last copy, at most every [`INTERVAL`] and when the host says the window lost the focus, and takes away the copies of
//! documents that were saved or closed. Time comes in as seconds from any steady clock the host chooses, so tests
//! inject theirs. After a run that ended without closing its documents, [`Session::recovery_start`] lists the copies it
//! left, and `app.recoverDocuments` (`cmd/recovery.rs`) reports and answers for them.
//!
//! [`Copies`] is the host over a folder (native builds); the folder is [`folder`].

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use glyphcraft_model::{Font, SourceFormat};

use crate::project::ProjectData;

use crate::{OpenedThrough, Session};

#[cfg(not(target_arch = "wasm32"))]
mod copies;
#[cfg(not(target_arch = "wasm32"))]
mod store;

#[cfg(not(target_arch = "wasm32"))]
pub use copies::{Copies, MAX_AGE, MAX_BYTES, folder, settings_dir_is_own};

/// The extension of a copy of a font, without the dot.
pub const EXTENSION: &str = "glyphcraft";
/// The extension of a copy of a project, without the dot.
pub const PROJECT_EXTENSION: &str = glyphcraft_format::project::PROJECT_EXTENSION;
/// Added to a project's id to make the id the host sees; no font document has one this large.
pub const PROJECT_BASE: u64 = 1 << 62;
/// The shortest time between two copies of one document.
pub const INTERVAL: Duration = Duration::from_secs(30);
/// Most documents copied, and most copies offered.
pub const MAX_DOCUMENTS: usize = 32;

/// The revision of a copy that has to be written again; no document has it.
const NONE: u64 = u64::MAX;

/// The bytes of a copy of `font`. The format in them is the one the font was read from; [`Snapshot::format`] is the one
/// a recovered document is saved in.
pub fn encode(font: &Font) -> Result<Vec<u8>, String> {
    glyphcraft_format::save(font).map_err(|e| e.to_string())
}

/// What a copy holds.
#[derive(Clone, Debug)]
pub enum Content {
    Font(Arc<Font>),
    /// A project's contents, with absolute paths.
    Project(Arc<ProjectData>),
}

impl Content {
    /// The extension of the file a copy of this is written to.
    pub fn extension(&self) -> &'static str {
        match self {
            Content::Font(_) => EXTENSION,
            Content::Project(_) => PROJECT_EXTENSION,
        }
    }

    /// The bytes of the copy.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        match self {
            Content::Font(font) => encode(font),
            Content::Project(data) => encode_project(data),
        }
    }
}

/// The bytes of a copy of a project. Its paths are absolute in memory and stay so.
pub fn encode_project(data: &ProjectData) -> Result<Vec<u8>, String> {
    glyphcraft_format::project::save_project(&crate::project::to_stored(data, None)).map_err(|e| e.to_string())
}

/// A snapshot of a document or project for the host to write.
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// The document's id in this session; a project's is offset by [`PROJECT_BASE`].
    pub document: u64,
    pub title: String,
    /// The file it was opened from or last saved to.
    pub original: Option<PathBuf>,
    /// The format of the document's file, which Save writes; `None` for a project.
    pub format: Option<SourceFormat>,
    /// The format module `original` was opened through.
    pub through: Option<OpenedThrough>,
    pub revision: u64,
    pub content: Content,
}

/// A copy an earlier run left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leftover {
    /// Names the copy to the host.
    pub key: String,
    pub title: String,
    pub original: Option<PathBuf>,
    /// The format of the document's file; `None` for a project and a copy that does not say.
    pub format: Option<SourceFormat>,
    /// The format module `original` was opened through; `None` too for a copy that does not say.
    pub through: Option<OpenedThrough>,
    /// The copy.
    pub path: PathBuf,
    /// How long before the list was made it was written.
    pub age: Duration,
}

/// What went wrong with the copies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The first failure.
    pub text: String,
    /// The documents whose copy was not written.
    pub documents: Vec<u64>,
}

/// Where the copies are kept. Every call returns at once but [`finish`](Self::finish); the writing may happen on
/// another thread, in the order of the calls.
pub trait RecoveryHost: Send {
    /// The copies of runs that are gone, newest first.
    fn leftovers(&mut self) -> Vec<Leftover>;
    /// The leftover `key` is being asked about.
    fn offered(&mut self, key: &str);
    /// Writes a copy of a document, in place of its last one.
    fn write(&mut self, snapshot: Snapshot);
    /// Removes a document's copy: it was saved or closed.
    fn discard(&mut self, document: u64);
    /// The document was recovered from the leftover `key`: its copies replace that one, unless another run took it
    /// meanwhile.
    fn adopt(&mut self, document: u64, key: &str);
    /// Removes a leftover.
    fn remove(&mut self, key: &str);
    /// What went wrong since the last call.
    fn problem(&mut self) -> Option<Problem>;
    /// The run ends and the user has answered for every document: waits until what was asked is done.
    fn finish(&mut self);
}

/// A document's last copy.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Copied {
    revision: u64,
    /// The time of the copy, in seconds.
    at: f64,
}

/// What the session keeps of the recovery.
#[derive(Default)]
pub struct State {
    host: Option<Box<dyn RecoveryHost>>,
    /// The documents with a copy, by id. A recovered document has one from the start.
    copied: BTreeMap<u64, Copied>,
    /// When each changed document without a copy was first seen changed, in seconds.
    changed: BTreeMap<u64, f64>,
    /// The time of the last failure, in seconds. While failures follow one another only the first is reported.
    failed: Option<f64>,
    /// The copies still to ask about.
    pending: Vec<Leftover>,
}

/// What [`Session::recovery_tick`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tick {
    /// How long until a document is due for its next copy.
    pub next: Option<Duration>,
    /// A failure to tell the user about: the first of a run of them.
    pub failure: Option<String>,
}

impl Session {
    /// Gives the session a host and lists what an earlier run left. Without a host nothing is copied (tests, the
    /// browser).
    pub fn recovery_start(&mut self, host: Option<Box<dyn RecoveryHost>>) {
        self.recovery.host = host;
        if let Some(host) = self.recovery.host.as_mut() {
            let mut found = host.leftovers();
            found.truncate(MAX_DOCUMENTS);
            self.recovery.pending = found;
        }
    }

    /// The copies an earlier run left that were not answered for yet.
    pub fn recovery_pending(&self) -> &[Leftover] {
        &self.recovery.pending
    }

    /// The pending copy `key` is being asked about.
    pub fn recovery_offered(&mut self, key: &str) {
        if let Some(host) = self.recovery.host.as_mut() {
            host.offered(key);
        }
    }

    /// Hands the host what changed. `now` is in seconds on a steady clock; `focus_lost` asks for every changed document
    /// to be copied now.
    pub fn recovery_tick(&mut self, now: f64, focus_lost: bool) -> Tick {
        let state = &mut self.recovery;
        let Some(host) = state.host.as_mut() else { return Tick::default() };
        let documents = &self.docs;
        let projects = &self.projects.docs;
        let unsaved = |id: u64| match id.checked_sub(PROJECT_BASE) {
            Some(project) => projects.iter().any(|d| d.id == project && d.modified()),
            None => documents.iter().any(|d| d.id == id && d.font_modified()),
        };
        let done: Vec<u64> = state.copied.keys().copied().filter(|id| !unsaved(*id)).collect();
        for id in done {
            state.copied.remove(&id);
            host.discard(id);
        }
        state.changed.retain(|id, _| unsaved(*id));

        let mut next: Option<Duration> = None;
        let changed = documents
            .iter()
            .filter(|d| d.font_modified())
            .map(|d| {
                let read_as = (Some(d.file_format()), d.ext::<OpenedThrough>());
                (d.id, &d.title, &d.path, read_as, d.revision, Content::Font(Arc::clone(&d.font)))
            })
            .chain(
                projects
                    .iter()
                    .filter(|d| d.modified())
                    .map(|d| (PROJECT_BASE + d.id, &d.title, &d.path, (None, None), d.revision, Content::Project(Arc::clone(&d.data)))),
            );
        for (id, title, path, (format, through), revision, content) in changed.take(MAX_DOCUMENTS) {
            let since = match state.copied.get(&id) {
                Some(copied) if copied.revision == revision => continue,
                Some(copied) => copied.at,
                None => *state.changed.entry(id).or_insert(now),
            };
            let left = INTERVAL.as_secs_f64() - (now - since);
            // A clock that went back counts as due.
            if left > 0.0 && left <= INTERVAL.as_secs_f64() && !focus_lost {
                let left = Duration::from_secs_f64(left);
                next = Some(next.map_or(left, |n| n.min(left)));
                continue;
            }
            host.write(Snapshot { document: id, title: title.clone(), original: path.clone(), format, through: through.cloned(), revision, content });
            state.copied.insert(id, Copied { revision, at: now });
            state.changed.remove(&id);
        }
        let mut failure = None;
        if let Some(problem) = host.problem() {
            // Written again after the interval.
            for id in problem.documents {
                if let Some(copied) = state.copied.get_mut(&id) {
                    *copied = Copied { revision: NONE, at: now };
                    next = Some(next.map_or(INTERVAL, |n| n.min(INTERVAL)));
                }
            }
            let quiet = 3.0 * INTERVAL.as_secs_f64();
            if state.failed.replace(now).is_none_or(|at| !(0.0..=quiet).contains(&(now - at))) {
                failure = Some(problem.text);
            }
        }
        Tick { next, failure }
    }

    /// The run ends and every document was saved or left unsaved on purpose: no copy of this run stays.
    pub fn recovery_finish(&mut self) {
        let state = &mut self.recovery;
        // Taken: a tick after this one copies nothing.
        let Some(mut host) = state.host.take() else { return };
        for id in std::mem::take(&mut state.copied).into_keys() {
            host.discard(id);
        }
        host.finish();
    }

    /// Answers for the pending copy `key` (the first when `None`). Recover opens it as a document with unsaved changes
    /// and returns the reply of `file.openRecovered`; discard removes it; later keeps it for the next start. A copy
    /// that cannot be opened stays on disk and is not asked about again in this run.
    pub(crate) fn recovery_answer(&mut self, key: Option<&str>, answer: &str) -> crate::Result<Option<serde_json::Value>> {
        let at = match key {
            None => (!self.recovery.pending.is_empty()).then_some(0),
            Some(key) => self.recovery.pending.iter().position(|l| l.key == key),
        };
        let leftover = at.map(|at| self.recovery.pending.remove(at)).ok_or_else(|| crate::EngineError::BadParams {
            command: "app.recoverDocuments".into(),
            message: "there is no such copy of unsaved work".into(),
        })?;
        match answer {
            "recover" => {
                let mut given = serde_json::json!({"path": leftover.path.to_string_lossy(), "title": leftover.title});
                if let (Some(original), Some(map)) = (&leftover.original, given.as_object_mut()) {
                    // A name that is not text would name another file.
                    if let Some(original) = original.to_str() {
                        map.insert("original".into(), original.into());
                    }
                }
                let project = leftover.path.extension().is_some_and(|e| e == PROJECT_EXTENSION);
                if let (false, Some(format), Some(map)) = (project, leftover.format, given.as_object_mut()) {
                    map.insert("format".into(), crate::format_name(format).into());
                }
                if let (false, Some(through), Some(map)) = (project, leftover.through, given.as_object_mut()) {
                    map.insert("module".into(), through.module.into());
                    map.insert("params".into(), through.params.into());
                    map.insert("moduleSha256".into(), through.sha256.into());
                }
                let reply = self.execute(if project { "project.openRecovered" } else { "file.openRecovered" }, &given)?;
                let id = if project {
                    reply.get("project").and_then(|p| p.get("id")).and_then(serde_json::Value::as_u64).map(|id| PROJECT_BASE + id)
                } else {
                    reply.get("document").and_then(serde_json::Value::as_u64)
                };
                if let (Some(id), Some(host)) = (id, self.recovery.host.as_mut()) {
                    host.adopt(id, &leftover.key);
                    // Written at once, so the copy names this run and no other run offers it.
                    self.recovery.copied.insert(id, Copied { revision: NONE, at: f64::NEG_INFINITY });
                }
                Ok(Some(reply))
            }
            "discard" => {
                if let Some(host) = self.recovery.host.as_mut() {
                    host.remove(&leftover.key);
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }
}
