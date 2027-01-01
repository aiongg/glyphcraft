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
//! documents that were saved or closed. A copy that takes long is made less often, so that a very large font is not
//! copied all the time, and one that failed is tried again after longer and longer. The document goes on while its copy
//! is written: the copy holds the state it was asked for in. Time comes in as seconds from any steady clock the host chooses, so tests
//! inject theirs. After a run that ended without closing its documents, [`Session::recovery_start`] lists the copies it
//! left, and `app.recoverDocuments` (`cmd/recovery.rs`) reports and answers for them.
//!
//! A save of a font that is a folder of files asks for a copy too, and waits for it ([`Session::recovery_before_save`]): a
//! process that is killed during the save leaves a mix of old and new files ([`crate::folder_save`]).
//!
//! [`Copies`] is the host over a folder (native builds); the folder is [`folder`].

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;

use glyphcraft_format::FormatError;
use glyphcraft_model::{Font, SourceFormat};

use crate::project::ProjectData;
use crate::{OpenedThrough, Session};

/// The extension of a copy of a font, without the dot.
pub const EXTENSION: &str = "glyphcraft";
/// The extension of a copy of a project, without the dot.
pub const PROJECT_EXTENSION: &str = glyphcraft_format::project::PROJECT_EXTENSION;
/// Added to a project's id to make the id the host sees; no font document has one this large.
pub const PROJECT_BASE: u64 = 1 << 62;
/// The shortest time between two copies of one document.
pub const INTERVAL: Duration = Duration::from_secs(30);
/// A document's next copy waits this many times as long as its last one took, and [`PAUSE_UNFOCUSED`] times when the
/// window loses the focus.
const PAUSE: f64 = 10.0;
const PAUSE_UNFOCUSED: f64 = 2.0;
/// Longest wait after a copy that failed. The first wait is [`INTERVAL`], and each is twice the one before.
const MAX_WAIT: Duration = Duration::from_secs(600);
/// How soon to ask again while a copy is written.
const WATCH: Duration = Duration::from_secs(1);
/// Most documents copied, and most copies offered.
pub const MAX_DOCUMENTS: usize = 32;

/// The revision of a copy that has to be written again; no document has it.
const NONE: u64 = u64::MAX;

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

    /// Writes the copy to `out` piece by piece and gives its size.
    pub fn write_to(&self, out: &mut dyn Write) -> Result<u64, FormatError> {
        match self {
            Content::Font(font) => glyphcraft_format::write_to(font, out),
            Content::Project(data) => {
                let bytes = encode_project(data).map_err(FormatError::Encode)?;
                out.write_all(&bytes)?;
                Ok(bytes.len() as u64)
            }
        }
    }

    /// Fewest bytes the copy has, as far as that is known without making it.
    pub fn least_size(&self) -> u64 {
        match self {
            Content::Font(font) if !font.source.compressed => glyphcraft_format::least_size(font) as u64,
            Content::Font(_) | Content::Project(_) => 0,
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

/// Another file than the document's own that a save writes ([`Session::recovery_before_save`]).
pub struct SaveTo {
    pub path: PathBuf,
    pub format: SourceFormat,
    /// The font as the document has it after the save: its images are named from `path`.
    pub font: Arc<Font>,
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

impl Leftover {
    /// Whether this thread may know of the copy: of a file outside a request's folders, not even that it was open. Work
    /// that was in no file yet names none.
    pub fn told(&self) -> bool {
        self.original.as_deref().is_none_or(crate::file_access::may_tell)
    }
}

/// Copies that were not written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The documents, and why the copy of each was not.
    pub documents: Vec<(u64, String)>,
    /// Those of `documents` no copy can be made of until they change.
    pub lasting: Vec<u64>,
}

/// [`RecoveryHost::write_now`] for a thread of its own.
pub type WriteNow = Box<dyn FnMut(Snapshot) -> Result<(), String> + Send>;

/// Where the copies are kept. Every call returns at once but [`write_now`](Self::write_now) and [`finish`](Self::finish); the writing may happen on
/// another thread, in the order of the calls.
pub trait RecoveryHost: Send {
    /// The copies of runs that are gone, newest first.
    fn leftovers(&mut self) -> Vec<Leftover>;
    /// The leftover `key` is being asked about.
    fn offered(&mut self, key: &str);
    /// Writes a copy of a document, in place of its last one.
    fn write(&mut self, snapshot: Snapshot);
    /// [`write`](Self::write), which waits until the copy is whole on the disk; else why it is not. A copy of the same state
    /// that is there already will do.
    fn write_now(&mut self, snapshot: Snapshot) -> Result<(), String> {
        self.write(snapshot);
        Ok(())
    }
    /// [`write_now`](Self::write_now) for a save on another thread. Once the host is gone, it says that there is no copy.
    fn write_now_beside(&self) -> Option<WriteNow> {
        None
    }
    /// Removes a document's copy: it was saved or closed.
    fn discard(&mut self, document: u64);
    /// The document was recovered from the leftover `key`: its copies replace that one, unless another run took it
    /// meanwhile.
    fn adopt(&mut self, document: u64, key: &str);
    /// Removes a leftover.
    fn remove(&mut self, key: &str);
    /// The copies that failed since the last call.
    fn problem(&mut self) -> Option<Problem>;
    /// What else went wrong since the last call: a copy nobody needs any more could not be removed, for one.
    fn trouble(&mut self) -> Option<String> {
        None
    }
    /// Whether a copy is being written or waits for it. Once it is not, [`written`](Self::written) and
    /// [`problem`](Self::problem) tell of every copy asked for.
    fn busy(&mut self) -> bool {
        false
    }
    /// The documents whose copies were written whole since the last call, and how long each took.
    fn written(&mut self) -> Vec<(u64, Duration)> {
        Vec::new()
    }
    /// The run ends and the user has answered for every document: waits until what was asked is done.
    fn finish(&mut self);
}

/// A document's last copy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Copied {
    revision: u64,
    /// The time of the copy, in seconds.
    at: f64,
    /// How long the last whole copy took, in seconds.
    took: f64,
    /// The copies that failed since a whole one.
    failures: u32,
}

impl Copied {
    /// How long after this copy the next one is due, in seconds.
    fn wait(&self, hurried: bool) -> f64 {
        let least = INTERVAL.as_secs_f64();
        match self.failures {
            0 if hurried => PAUSE_UNFOCUSED * self.took,
            0 => least.max(PAUSE * self.took),
            n => (least * f64::from(n - 1).exp2()).min(MAX_WAIT.as_secs_f64()),
        }
    }
}

/// What the session keeps of the recovery.
#[derive(Default)]
pub struct State {
    host: Option<Box<dyn RecoveryHost>>,
    /// The documents with a copy, by id. A recovered document has one from the start.
    copied: BTreeMap<u64, Copied>,
    /// When each changed document without a copy was first seen changed, in seconds.
    changed: BTreeMap<u64, f64>,
    /// The documents that had changes without a copy as the window lost the focus, until a copy is asked for or none is needed.
    hurried: BTreeSet<u64>,
    /// The copies still to ask about.
    pending: Vec<Leftover>,
    /// Of a session that only saves a copy of a document ([`Session::begin_save`]): how it writes, without a host.
    beside: Option<WriteNow>,
    /// What such a session was told of the copy there was.
    lent: Option<Copied>,
    /// The documents that are being saved beside the session, each until its save is gone.
    saving: BTreeMap<u64, Weak<()>>,
}

/// Held by a save beside the session: until it is gone, the copy it made stays as it is.
pub(crate) type Saving = Arc<()>;

/// What [`Session::recovery_tick`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tick {
    /// How long until a document is due for its next copy.
    pub next: Option<Duration>,
    /// Why there is no copy of unsaved work, to tell the user: told once until a copy of the document works again.
    pub failure: Option<String>,
    /// Every document [`failure`](Self::failure) was told for has a copy again, or needs none.
    pub works_again: bool,
    /// Something else went wrong with the copies; no work is without one for it.
    pub trouble: Option<String>,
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

    /// Every document and project with unsaved changes, as a copy of it would hold it now.
    fn unsaved(&self) -> Vec<Snapshot> {
        let documents = self.docs.iter().filter(|d| d.font_modified()).map(|d| Snapshot {
            document: d.id,
            title: d.title.clone(),
            original: d.path.clone(),
            format: Some(d.file_format()),
            through: d.ext::<OpenedThrough>().cloned(),
            revision: d.revision,
            content: Content::Font(Arc::clone(&d.font)),
        });
        let projects = self.projects.docs.iter().filter(|d| d.modified()).map(|d| Snapshot {
            document: PROJECT_BASE + d.id,
            title: d.title.clone(),
            original: d.path.clone(),
            format: None,
            through: None,
            revision: d.revision,
            content: Content::Project(Arc::clone(&d.data)),
        });
        documents.chain(projects).take(MAX_DOCUMENTS).collect()
    }

    /// The app is about to end by a fault of its own: asks for a copy of all unsaved work that has none as it is now, and
    /// waits until they are written, `most` at the longest. `true` when nothing is left to write.
    pub fn recovery_now(&mut self, most: Duration) -> bool {
        let changed = self.unsaved();
        let state = &mut self.recovery;
        let Some(host) = state.host.as_mut() else { return changed.is_empty() };
        for snapshot in changed {
            if state.copied.get(&snapshot.document).is_none_or(|copied| copied.failures > 0 || copied.revision != snapshot.revision) {
                host.write(snapshot);
            }
        }
        let start = std::time::Instant::now();
        while host.busy() {
            if start.elapsed() >= most {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// Hands the host what changed. `now` is in seconds on a steady clock; `focus_lost` asks for a
    /// copy of every changed document sooner: at once for the first, and else [`PAUSE_UNFOCUSED`] times as long after the
    /// last one as that took. One whose copy failed keeps its wait.
    pub fn recovery_tick(&mut self, now: f64, focus_lost: bool) -> Tick {
        let changed = if self.recovery.host.is_some() { self.unsaved() } else { Vec::new() };
        let state = &mut self.recovery;
        let Some(host) = state.host.as_mut() else { return Tick::default() };
        let documents = &self.docs;
        let projects = &self.projects.docs;
        let unsaved = |id: u64| match id.checked_sub(PROJECT_BASE) {
            Some(project) => projects.iter().any(|d| d.id == project && d.modified()),
            None => documents.iter().any(|d| d.id == id && d.font_modified()),
        };
        // Asked before the results are taken: when nothing is busy they are complete.
        let busy = host.busy();
        // A newer copy would not say what a Save As replaces, and a font back at its saved state may have half of it replaced.
        state.saving.retain(|_, saving| saving.strong_count() > 0);
        let failing = |state: &BTreeMap<u64, Copied>| state.values().any(|c| c.failures > 0);
        let failed_before = failing(&state.copied);
        for (id, took) in host.written() {
            if let Some(copied) = state.copied.get_mut(&id) {
                (copied.took, copied.failures) = (took.as_secs_f64(), 0);
            }
        }
        let mut failure = None;
        if let Some(problem) = host.problem() {
            // A document saved or closed while its copy was written needs none.
            for (id, why) in problem.documents.into_iter().filter(|(id, _)| unsaved(*id)) {
                if let Some(copied) = state.copied.get_mut(&id) {
                    if copied.failures == 0 {
                        failure.get_or_insert(why);
                    }
                    let revision = if problem.lasting.contains(&id) { copied.revision } else { NONE };
                    *copied = Copied { revision, at: now, failures: copied.failures.saturating_add(1), ..*copied };
                }
            }
        }
        let trouble = host.trouble();
        let mut asked = false;
        let done: Vec<u64> = state.copied.keys().copied().filter(|id| !unsaved(*id) && !state.saving.contains_key(id)).collect();
        for id in done {
            state.copied.remove(&id);
            host.discard(id);
            // What goes wrong with it is asked for.
            asked = true;
        }
        state.changed.retain(|id, _| unsaved(*id));
        state.hurried.retain(|id| unsaved(*id));

        let mut next: Option<Duration> = None;
        for snapshot in changed {
            let (id, revision) = (snapshot.document, snapshot.revision);
            if state.saving.contains_key(&id) {
                next = Some(next.map_or(WATCH, |n| n.min(WATCH)));
                continue;
            }
            let last = state.copied.get(&id).copied();
            if focus_lost {
                state.hurried.insert(id);
            }
            let hurried = state.hurried.contains(&id);
            let (since, wait) = match last {
                Some(copied) if copied.revision == revision => {
                    state.hurried.remove(&id);
                    continue;
                }
                Some(copied) => (copied.at, copied.wait(hurried)),
                None => (*state.changed.entry(id).or_insert(now), if hurried { 0.0 } else { INTERVAL.as_secs_f64() }),
            };
            // One after another: the thread that writes them has one going.
            if busy {
                continue;
            }
            let left = wait - (now - since);
            // A clock that went back counts as due.
            if left > 0.0 && left <= wait {
                let left = Duration::from_secs_f64(left);
                next = Some(next.map_or(left, |n| n.min(left)));
                continue;
            }
            asked = true;
            state.hurried.remove(&id);
            host.write(snapshot);
            let (took, failures) = last.map_or((0.0, 0), |c| (c.took, c.failures));
            state.copied.insert(id, Copied { revision, at: now, took, failures });
            state.changed.remove(&id);
        }
        // The window may be at rest: how a copy ended is asked for, also of one that ended since `busy` was asked.
        if busy || asked {
            next = Some(next.map_or(WATCH, |n| n.min(WATCH)));
        }
        Tick { next, failure, works_again: failed_before && !failing(&state.copied), trouble }
    }

    /// Before a save changes the files of the active document's font, which is a folder: has the host keep a whole copy of
    /// the document, saved or not, that names the file whose files change: `to` when that is another than the document's
    /// own. Once the document is saved, the next [`Session::recovery_tick`] takes the copy away; when the save fails, call
    /// [`Session::recovery_save_failed`]. Without a copy the save goes on all the same, since a full disk must not keep
    /// anybody from saving: the answer is why there is none. A session that keeps no copies answers nothing.
    pub fn recovery_before_save(&mut self, to: Option<SaveTo>) -> Option<String> {
        let doc = self.active()?;
        let (id, revision) = (doc.id, doc.revision);
        let snapshot = match to {
            Some(SaveTo { path, format, font }) => Snapshot {
                document: id,
                title: path.file_stem().map_or_else(|| doc.title.clone(), |n| n.to_string_lossy().into_owned()),
                original: Some(path),
                format: Some(format),
                through: None,
                revision,
                content: Content::Font(font),
            },
            None => Snapshot {
                document: id,
                title: doc.title.clone(),
                original: doc.path.clone(),
                format: Some(doc.file_format()),
                through: doc.ext::<OpenedThrough>().cloned(),
                revision,
                content: Content::Font(Arc::clone(&doc.font)),
            },
        };
        let state = &mut self.recovery;
        let wrote = match (state.host.as_mut(), state.beside.as_mut()) {
            (Some(host), _) => host.write_now(snapshot),
            (None, Some(write)) => write(snapshot),
            (None, None) => return None,
        };
        match wrote {
            Ok(()) => {
                let (at, took) = state.copied.get(&id).map_or((f64::NEG_INFINITY, 0.0), |c| (c.at, c.took));
                state.copied.insert(id, Copied { revision, at, took, failures: 0 });
                state.changed.remove(&id);
                state.hurried.remove(&id);
                None
            }
            Err(why) => {
                // One that came too late is taken away with the others.
                state.copied.entry(id).or_insert(Copied { revision: NONE, at: f64::NEG_INFINITY, took: 0.0, failures: 0 });
                Some(why)
            }
        }
    }

    /// The save of [`Session::recovery_before_save`] failed: the document stays with its own file, so the copy, which may
    /// name another, is written again at the next [`Session::recovery_tick`].
    pub fn recovery_save_failed(&mut self) {
        let Some(id) = self.active().map(|doc| doc.id) else { return };
        if let Some(copied) = self.recovery.copied.get_mut(&id) {
            (copied.revision, copied.at) = (NONE, f64::NEG_INFINITY);
        }
    }

    /// Lets `saver`, which saves the document `id` on another thread, keep a copy before it changes files. This session keeps
    /// that copy until the save is gone, and answers for it from then on.
    pub(crate) fn recovery_lend(&mut self, saver: &mut Session, id: u64) -> Saving {
        let saving = Saving::default();
        let state = &mut self.recovery;
        saver.recovery.beside = state.host.as_ref().and_then(|host| host.write_now_beside());
        if saver.recovery.beside.is_some() {
            // Also when the save ends by a fault and tells nothing.
            let copied = *state.copied.entry(id).or_insert(Copied { revision: NONE, at: f64::NEG_INFINITY, took: 0.0, failures: 0 });
            saver.recovery.copied.insert(id, copied);
            saver.recovery.lent = Some(copied);
            state.saving.insert(id, Arc::downgrade(&saving));
        }
        saving
    }

    /// What the save in this session made of the copy of the document `id`; `None` when it did nothing to it.
    pub(crate) fn recovery_lent(&self, id: u64) -> Option<Copied> {
        self.recovery.copied.get(&id).copied().filter(|copied| Some(*copied) != self.recovery.lent)
    }

    /// Takes over from [`Session::recovery_lent`] which state of the document `id` its copy holds.
    pub(crate) fn recovery_returned(&mut self, id: u64, lent: Option<Copied>) {
        if let Some((copied, lent)) = self.recovery.copied.get_mut(&id).zip(lent) {
            (copied.revision, copied.at) = (lent.revision, lent.at);
        }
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
    pub fn recovery_answer(&mut self, key: Option<&str>, answer: &str) -> crate::Result<Option<serde_json::Value>> {
        let at = match key {
            None => self.recovery.pending.iter().position(Leftover::told),
            Some(key) => self.recovery.pending.iter().position(|l| l.key == key && l.told()),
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
                    // Written at once: it is another run's copy no more, or a new one.
                    self.recovery.copied.insert(id, Copied { revision: NONE, at: f64::NEG_INFINITY, took: 0.0, failures: 0 });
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
