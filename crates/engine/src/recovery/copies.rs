//! The folder of copies and the host over it: [`Copies`].
//!
//! | Platform | Folder |
//! |---|---|
//! | Linux and others | `$XDG_STATE_HOME/glyphcraft/Recovery`, else `~/.local/state/glyphcraft/Recovery` |
//! | macOS | `Recovery` in the settings folder |
//! | Windows | `%LOCALAPPDATA%\GlyphCraft\Recovery` |
//!
//! With `GLYPHCRAFT_SETTINGS_DIR` or `--settings-dir` the folder is `Recovery` in the settings folder; set but empty,
//! nothing is copied.
//!
//! A copy is the document in the native format with a small file beside it that says what it is; both are written
//! atomically, by one thread that takes the requests in their order. Each run holds a lock in the folder, so a run
//! never offers or removes the copies of another that is still open. Only plain files this app names are offered,
//! removed or written: never a link, nor anything else in the folder. A copy that was asked about more than [`MAX_AGE`]
//! ago and is still there is removed when the next run starts; one that was never asked about is kept whatever its age.
//!
//! A copy is written piece by piece on few threads, so that the window has the others, and takes the place of the last
//! one when it is whole; it stops when its document is saved or closed. None is written that would bring the folder
//! past [`MAX_BYTES`] or leave the disk less than [`KEEP_FREE`]. No copy is removed to make room. The images a font holds
//! itself are written once, beside the copies ([`pictures`]).

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, channel, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use glyphcraft_format::FormatError;
use glyphcraft_geom::{parallel, stop};

use super::pictures::{self, Known};
use super::store::{Entry, FOLDER, Meta, Store};
use super::{Content, EXTENSION, Leftover, MAX_DOCUMENTS, PROJECT_EXTENSION, Problem, RecoveryHost, Snapshot, WriteNow};
use crate::guard::catch_panic;
use crate::settings_file::DIR_VARIABLE;

/// Copies first asked about longer ago than this, and not written since, are removed.
pub const MAX_AGE: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// The extension of the file beside a copy that says it was asked about.
const OFFERED: &str = "offered";
/// Most bytes the folder may hold: some copies of the largest fonts, which take a gigabyte each. The copy a new one is to
/// replace is not counted.
pub const MAX_BYTES: u64 = 8 << 30;
/// What a copy leaves free on the disk, unless it is a [`SMALL`] one.
pub const KEEP_FREE: u64 = 2 << 30;
/// A copy of this size or less is written however little is free.
const SMALL: u64 = 16 << 20;
/// Most threads that make a copy.
const MAX_THREADS: usize = 4;
/// Most files of the folder counted.
const MAX_FILES: usize = 100_000;
/// Most requests waiting for the thread. A copy that does not fit is written with the document's next change.
const MAX_WAITING: usize = 4 * MAX_DOCUMENTS;
/// Longest a save waits for the copy before it: the largest fonts take about half of it.
const BEFORE_SAVE: Duration = Duration::from_secs(60);
/// How often a save that waits for its copy looks whether it was cancelled.
const ASK_AGAIN: Duration = Duration::from_millis(50);
/// Longest wait for the thread as the run ends.
const FINISH: Duration = Duration::from_secs(10);

/// Whether the settings folder was chosen by the user (`given`, the command line's, or [`DIR_VARIABLE`]) rather than by
/// the platform: the copies then stay in it.
pub fn settings_dir_is_own(given: Option<&OsStr>) -> bool {
    given.is_some_and(|d| !d.is_empty()) || std::env::var_os(DIR_VARIABLE).is_some_and(|v| !v.is_empty())
}

/// The folder of the copies. `settings_dir` is the settings folder (`None` when settings are kept in memory: no folder);
/// `own` is [`settings_dir_is_own`]; `env` reads the environment.
pub fn folder(settings_dir: Option<&Path>, own: bool, env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let settings_dir = settings_dir?;
    if !own {
        if cfg!(windows) {
            if let Some(local) = env("LOCALAPPDATA").filter(|l| !l.is_empty()) {
                return Some(PathBuf::from(local).join("GlyphCraft").join(FOLDER));
            }
        } else if !cfg!(target_os = "macos") {
            let state = env("XDG_STATE_HOME")
                .map(PathBuf::from)
                .filter(|s| s.is_absolute())
                .or_else(|| env("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".local").join("state")));
            if let Some(state) = state {
                return Some(state.join("glyphcraft").join(FOLDER));
            }
        }
    }
    Some(settings_dir.join(FOLDER))
}

/// A copy to write.
struct Request {
    snapshot: Snapshot,
    /// Set when the document was saved or closed: the copy is not wanted any more.
    stop: Arc<AtomicBool>,
    /// Who waits for the copy ([`RecoveryHost::write_now`]).
    answer: Option<std::sync::mpsc::Sender<Result<(), String>>>,
    /// Counted in [`Shared::open`] as long as it lives.
    _open: Open,
}

/// What the thread tells.
#[derive(Default)]
struct Shared {
    problem: Mutex<Option<Problem>>,
    /// The first failure at something else than writing a copy.
    trouble: Mutex<Option<String>>,
    /// The copies written whole and how long each took.
    written: Mutex<Vec<(u64, Duration)>>,
    /// The copies asked for whose end was not told yet.
    open: AtomicUsize,
}

struct Open(Arc<Shared>);

impl Open {
    fn new(shared: &Arc<Shared>) -> Open {
        shared.open.fetch_add(1, Ordering::SeqCst);
        Open(Arc::clone(shared))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::SeqCst);
    }
}

enum Job {
    Write(Box<Request>),
    Discard(u64),
    Remove(Box<Entry>),
    /// The copy of this key was asked about.
    Offered(String),
    /// Answers once everything before it is done.
    Done(std::sync::mpsc::Sender<()>),
}

/// What asks the thread for copies, also for a save on a thread of its own.
struct Asker {
    /// `None` once the run ends.
    jobs: Mutex<Option<SyncSender<Job>>>,
    shared: Arc<Shared>,
    /// The revision of the last copy asked for of each document, and what stops it.
    stops: Mutex<HashMap<u64, (u64, Arc<AtomicBool>)>>,
}

/// The copies of one run, in a folder.
pub struct Copies {
    store: Arc<Store>,
    asker: Arc<Asker>,
    thread: Option<JoinHandle<()>>,
    /// What the last [`RecoveryHost::leftovers`] listed.
    listed: Vec<Entry>,
    /// The thread did not finish in [`FINISH`]: the run ends without it.
    stuck: bool,
}

impl Copies {
    /// The copies in the folder that goes with the settings folder ([`folder`]); `None` when everything is kept in
    /// memory. The error says that no copies are kept, and why.
    pub fn open(settings_dir: Option<&Path>, own: bool) -> Result<Option<Copies>, String> {
        let Some(dir) = folder(settings_dir, own, |name| std::env::var_os(name)) else { return Ok(None) };
        Copies::at(&dir).map(Some).map_err(|e| format!("no copies of unsaved work are kept: {}: {e}", dir.display()))
    }

    /// The copies in `dir`.
    pub fn at(dir: &Path) -> std::io::Result<Copies> {
        let store = Arc::new(Store::open(dir)?);
        let shared = Arc::new(Shared::default());
        let (jobs, waiting) = sync_channel(MAX_WAITING);
        let thread = {
            let (store, shared) = (Arc::clone(&store), Arc::clone(&shared));
            std::thread::Builder::new().name("recovery copies".into()).spawn(move || work(&store, &waiting, &shared))?
        };
        let asker = Arc::new(Asker { jobs: Mutex::new(Some(jobs)), shared, stops: Mutex::default() });
        Ok(Copies { store, asker, thread: Some(thread), listed: Vec::new(), stuck: false })
    }

    /// The listed copy `key`, if it is still one to answer for: another run may have recovered it, or something put
    /// another file in its place.
    fn entry(&self, key: &str) -> Option<Entry> {
        let listed = self.listed.iter().find(|e| e.key == key)?;
        self.store.leftovers().into_iter().find(|e| e.key == key && e.path == listed.path && ours(self.store.dir(), e))
    }
}

impl Asker {
    /// Asks the thread for `job`. One that is not a copy waits for room; a copy is refused when there is none.
    fn ask(&self, job: Job) {
        // Nobody waits for the lock while this waits for room.
        let Some(jobs) = locked(&self.jobs).clone() else { return };
        let lost = match jobs.try_send(job) {
            Ok(()) => false,
            Err(TrySendError::Full(Job::Write(request))) => {
                report(&self.shared, request.snapshot.document, Failed::again("too many copies are waiting to be written"));
                false
            }
            Err(TrySendError::Disconnected(Job::Write(request))) => {
                report(&self.shared, request.snapshot.document, Failed::again("the thread that writes them ended"));
                false
            }
            Err(TrySendError::Full(job)) => jobs.send(job).is_err(),
            Err(TrySendError::Disconnected(_)) => true,
        };
        if lost {
            tell(&self.shared, "the thread that writes them ended".into());
        }
    }

    fn ask_copy(&self, snapshot: Snapshot, answer: Option<std::sync::mpsc::Sender<Result<(), String>>>) {
        let stop = Arc::new(AtomicBool::new(false));
        locked(&self.stops).insert(snapshot.document, (snapshot.revision, Arc::clone(&stop)));
        self.ask(Job::Write(Box::new(Request { snapshot, stop, answer, _open: Open::new(&self.shared) })));
    }

    /// [`RecoveryHost::write_now`].
    fn write_now(&self, snapshot: Snapshot) -> Result<(), String> {
        // One of an older state that is under way would only take time; the last whole one stays until this one is there.
        if let Some((_, stop)) = locked(&self.stops).get(&snapshot.document).filter(|(revision, _)| *revision != snapshot.revision) {
            stop.store(true, Ordering::Relaxed);
        }
        let (answer, done) = channel();
        let document = snapshot.document;
        self.ask_copy(snapshot, Some(answer));
        let give_up = || {
            if let Some((_, stop)) = locked(&self.stops).get(&document) {
                stop.store(true, Ordering::Relaxed);
            }
        };
        let asked = Instant::now();
        loop {
            match done.recv_timeout(ASK_AGAIN) {
                Ok(written) => return written,
                // The thread drops the question without an answer when it cannot take it.
                Err(RecvTimeoutError::Disconnected) => return Err("it could not be written".into()),
                Err(RecvTimeoutError::Timeout) if stop::requested() => {
                    give_up();
                    return Err("the save was cancelled".into());
                }
                Err(RecvTimeoutError::Timeout) if asked.elapsed() >= BEFORE_SAVE => {
                    give_up();
                    return Err(format!("it was not written within {} seconds", BEFORE_SAVE.as_secs()));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

fn locked<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Copies {
    fn drop(&mut self) {
        // A save that still holds the asker finds no thread any more.
        *locked(&self.asker.jobs) = None;
        if self.stuck {
            return;
        }
        if let Some(thread) = self.thread.take() {
            // The thread ends once it has done what was asked; its result says nothing more.
            let _ = thread.join();
        }
    }
}

/// Why a copy was not written.
#[derive(Debug, PartialEq)]
struct Failed {
    why: String,
    /// It fails until the document changes.
    lasting: bool,
}

impl Failed {
    fn again(why: impl Into<String>) -> Failed {
        Failed { why: why.into(), lasting: false }
    }
}

/// Keeps every document without its copy, with its last failure, until they are read.
fn report(shared: &Shared, document: u64, failed: Failed) {
    let mut kept = shared.problem.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = kept.get_or_insert_with(|| Problem { documents: Vec::new(), lasting: Vec::new() });
    kept.documents.retain(|(id, _)| *id != document);
    kept.documents.push((document, failed.why));
    kept.lasting.retain(|id| *id != document);
    if failed.lasting {
        kept.lasting.push(document);
    }
}

/// Keeps the first failure at something else until it is read.
fn tell(shared: &Shared, text: String) {
    shared.trouble.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(text);
}

/// Whether `key` is a name this app gives its copies: `doc-<run>-<document>`.
fn our_key(key: &str) -> bool {
    key.strip_prefix("doc-").and_then(|rest| rest.rsplit_once('-')).is_some_and(|(run, id)| {
        !run.is_empty() && run.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !id.is_empty() && id.chars().all(|c| c.is_ascii_digit())
    })
}

fn plain_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

/// Whether nothing is at `path`, or a plain file is: what may be written.
fn writable(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(m) => m.is_file(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Whether `entry` is a copy this app wrote: its name, its extension, and plain files.
fn ours(dir: &Path, entry: &Entry) -> bool {
    our_key(&entry.key)
        && entry.path.extension().is_some_and(|x| x == EXTENSION || x == PROJECT_EXTENSION)
        && plain_file(&entry.path)
        && writable(&dir.join(format!("{}.json", entry.key)))
}

/// How long ago the copy was first asked about, if it was and has not been written since. A copy without its mark was
/// never asked about.
fn offered(dir: &Path, entry: &Entry) -> Option<Duration> {
    let mark = std::fs::symlink_metadata(dir.join(format!("{}.{OFFERED}", entry.key))).ok()?;
    let at = mark.modified().ok().filter(|at| mark.is_file() && *at >= entry.saved)?;
    at.elapsed().ok()
}

/// Records that the copy `key` was asked about, unless a mark since its last writing says so already.
fn mark_offered(store: &Store, key: &str) -> std::io::Result<()> {
    let Some(entry) = store.leftovers().into_iter().find(|e| e.key == key && ours(store.dir(), e)) else { return Ok(()) };
    let sidecar = store.dir().join(format!("{key}.json"));
    let mark = store.dir().join(format!("{key}.{OFFERED}"));
    if !plain_file(&sidecar) || !writable(&mark) || offered(store.dir(), &entry).is_some() {
        return Ok(());
    }
    std::fs::write(mark, b"asked")
}

fn work(store: &Store, jobs: &Receiver<Job>, shared: &Shared) {
    // The state each document's copy holds: its revision and the file the copy names.
    let mut whole: HashMap<u64, (u64, Option<PathBuf>)> = HashMap::new();
    let mut known = Known::default();
    // What a run that broke off left without a copy.
    pictures::sweep(store, &mut known);
    while let Ok(job) = jobs.recv() {
        let done = match job {
            Job::Offered(key) => mark_offered(store, &key).map_err(|e| e.to_string()),
            Job::Write(request) => {
                let document = request.snapshot.document;
                let state = (request.snapshot.revision, request.snapshot.original.clone());
                let answer = |outcome: Result<(), String>| {
                    if let Some(answer) = &request.answer {
                        let _ = answer.send(outcome);
                    }
                };
                if request.answer.is_some()
                    && whole.get(&document) == Some(&state)
                    && plain_file(&store.dir().join(format!("{}.{}", store.key(document), request.snapshot.content.extension())))
                {
                    answer(Ok(()));
                    continue;
                }
                let start = Instant::now();
                // Told before `request` goes and with it the count of open ones.
                match write(store, &request, &mut known) {
                    Ok(true) => {
                        whole.insert(document, state);
                        shared.written.lock().unwrap_or_else(PoisonError::into_inner).push((document, start.elapsed()));
                        answer(Ok(()));
                    }
                    Ok(false) => {}
                    Err(failed) => {
                        answer(Err(failed.why.clone()));
                        report(shared, document, failed);
                    }
                }
                Ok(())
            }
            Job::Discard(document) => {
                whole.remove(&document);
                let gone = store.discard(document).map_err(|e| e.to_string());
                pictures::sweep(store, &mut known);
                gone
            }
            Job::Remove(entry) => {
                let gone = store.remove(&entry).map_err(|e| e.to_string());
                pictures::sweep(store, &mut known);
                gone
            }
            Job::Done(answer) => {
                let _ = answer.send(());
                Ok(())
            }
        };
        if let Err(e) = done {
            tell(shared, e);
        }
    }
    pictures::sweep(store, &mut Known::default());
}

/// The most bytes a copy may have, and why it is no more.
#[derive(Debug, PartialEq)]
struct Room {
    bytes: u64,
    why: String,
}

/// The room for a copy in a folder whose other files take `others`, on a disk with `free` bytes left; `None` when the
/// system does not say.
fn room(others: u64, free: Option<u64>) -> Room {
    let gb = |bytes: u64| bytes >> 30;
    let ceiling = MAX_BYTES.saturating_sub(others);
    match free.map(|free| free.saturating_sub(KEEP_FREE).max(SMALL)) {
        Some(bytes) if bytes < ceiling => {
            Room { bytes, why: format!("the disk is nearly full, and a copy this large would leave less than {} GB free", gb(KEEP_FREE)) }
        }
        _ => Room { bytes: ceiling, why: format!("all copies of unsaved work together would take more than {} GB", gb(MAX_BYTES)) },
    }
}

/// Takes at most `left` bytes.
struct Capped<'a> {
    out: &'a mut dyn Write,
    left: u64,
    past: bool,
}

impl Write for Capped<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let Some(left) = self.left.checked_sub(data.len() as u64) else {
            self.past = true;
            return Err(std::io::ErrorKind::StorageFull.into());
        };
        let n = self.out.write(data)?;
        // What was not taken is offered again.
        self.left = left.saturating_add((data.len() - n) as u64);
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

/// Writes a copy; false when it was stopped.
fn write(store: &Store, request: &Request, known: &mut Known) -> Result<bool, Failed> {
    let snapshot = &request.snapshot;
    let stopped = || request.stop.load(Ordering::Relaxed);
    if stopped() {
        return Ok(false);
    }
    let extension = snapshot.content.extension();
    let key = store.key(snapshot.document);
    for extension in [extension, "json"] {
        // Writing follows a link, which could lead to a file of the user's.
        let path = store.dir().join(format!("{key}.{extension}"));
        if !writable(&path) {
            return Err(Failed::again(format!("{} is not a plain file", path.display())));
        }
    }
    // The document's last copy goes when this one is there.
    let last = std::fs::symlink_metadata(store.dir().join(format!("{key}.{extension}"))).map_or(0, |m| m.len());
    let others = folder_size(store.dir()).saturating_sub(last).saturating_add(pictures::size(store.dir()));
    let mut room = room(others, fs4::available_space(store.dir()).ok());
    let (content, new, pictures) = match &snapshot.content {
        Content::Font(font) => {
            let (font, new, sums) = pictures::set_apart(store, font, known);
            (Content::Font(font), new, sums)
        }
        Content::Project(_) => (snapshot.content.clone(), Vec::new(), Vec::new()),
    };
    let added = new.iter().map(|picture| picture.size()).fold(0, u64::saturating_add);
    if content.least_size().saturating_add(added) > room.bytes {
        return Err(Failed::again(room.why));
    }
    for picture in &new {
        if stopped() {
            return Ok(false);
        }
        picture.write().map_err(|e| failed(store, e))?;
    }
    room.bytes -= added;
    let meta = Meta {
        name: snapshot.title.clone(),
        // The file beside the copy is text.
        original: snapshot.original.clone().filter(|p| p.to_str().is_some()),
        format: snapshot.format,
        through: snapshot.through.clone(),
        extension: extension.into(),
        revision: snapshot.revision,
        // The copies open without a password.
        protected: false,
        pictures,
    };
    let ask: stop::Ask = {
        let stop = Arc::clone(&request.stop);
        Rc::new(move || stop.load(Ordering::Relaxed))
    };
    // Nothing else goes on while somebody waits.
    let threads = if request.answer.is_some() { parallel::threads() } else { (parallel::threads() / 4).clamp(1, MAX_THREADS) };
    let mut past = false;
    let written = stop::with(Some(ask), || {
        parallel::with(threads, || {
            store.write(snapshot.document, &meta, |out| {
                let mut out = Capped { out, left: room.bytes, past: false };
                let written = catch_panic(|| content.write_to(&mut out)).unwrap_or_else(|e| Err(FormatError::Encode(e)));
                past = out.past;
                written
            })
        })
    });
    match written {
        Ok(()) => Ok(true),
        Err(_) if stopped() => Ok(false),
        Err(_) if past => Err(Failed::again(room.why)),
        Err(e) => Err(failed(store, e)),
    }
}

fn failed(store: &Store, e: FormatError) -> Failed {
    match e {
        FormatError::Write(e) => Failed::again(match e.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "the disk is full".into(),
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => format!("nothing can be written to the folder {}", store.dir().display()),
            _ => e.to_string(),
        }),
        // The font itself is why: the same one fails again.
        e => Failed { why: e.to_string(), lasting: true },
    }
}

/// The bytes of the files in `dir`, without those of the folders in it; one past the limit of files counts as full.
pub(super) fn folder_size(dir: &Path) -> u64 {
    let Ok(read) = std::fs::read_dir(dir) else { return 0 };
    let mut size = 0u64;
    for (at, file) in read.flatten().enumerate() {
        if at >= MAX_FILES {
            return u64::MAX;
        }
        size = size.saturating_add(file.metadata().ok().filter(|m| m.is_file()).map_or(0, |m| m.len()));
    }
    size
}

impl RecoveryHost for Copies {
    fn leftovers(&mut self) -> Vec<Leftover> {
        let mut kept = Vec::new();
        for entry in self.store.leftovers() {
            if !ours(self.store.dir(), &entry) {
                continue;
            }
            if offered(self.store.dir(), &entry).is_some_and(|ago| ago > MAX_AGE) {
                self.asker.ask(Job::Remove(Box::new(entry)));
            } else if kept.len() < MAX_DOCUMENTS {
                // Past the count it stays for the next start.
                let age = entry.saved.elapsed().unwrap_or_default();
                kept.push((entry, age));
            }
        }
        self.listed = kept.iter().map(|(entry, _)| entry.clone()).collect();
        kept.into_iter()
            .map(|(entry, age)| Leftover {
                key: entry.key,
                title: entry.meta.name,
                original: entry.meta.original,
                format: entry.meta.format,
                through: entry.meta.through,
                path: entry.path,
                age,
            })
            .collect()
    }

    fn offered(&mut self, key: &str) {
        self.asker.ask(Job::Offered(key.to_string()));
    }

    fn write(&mut self, snapshot: Snapshot) {
        self.asker.ask_copy(snapshot, None);
    }

    fn write_now(&mut self, snapshot: Snapshot) -> Result<(), String> {
        self.asker.write_now(snapshot)
    }

    fn write_now_beside(&self) -> Option<WriteNow> {
        let asker = Arc::clone(&self.asker);
        Some(Box::new(move |snapshot| asker.write_now(snapshot)))
    }

    fn busy(&mut self) -> bool {
        self.asker.shared.open.load(Ordering::SeqCst) > 0
    }

    fn written(&mut self) -> Vec<(u64, Duration)> {
        std::mem::take(&mut *self.asker.shared.written.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn discard(&mut self, document: u64) {
        if let Some((_, stop)) = locked(&self.asker.stops).remove(&document) {
            stop.store(true, Ordering::Relaxed);
        }
        self.asker.ask(Job::Discard(document));
    }

    fn adopt(&mut self, document: u64, key: &str) {
        if let Some(entry) = self.entry(key) {
            // Where another run has it, the document gets a copy of its own.
            let _ = self.store.adopt(document, &entry);
        }
    }

    fn remove(&mut self, key: &str) {
        if let Some(entry) = self.entry(key) {
            self.asker.ask(Job::Remove(Box::new(entry)));
        }
    }

    fn problem(&mut self) -> Option<Problem> {
        self.asker.shared.problem.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    fn trouble(&mut self) -> Option<String> {
        self.asker.shared.trouble.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    fn finish(&mut self) {
        let (answer, done) = channel();
        self.asker.ask(Job::Done(answer));
        self.stuck = done.recv_timeout(FINISH).is_err();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_leaves_room_on_the_disk_and_in_the_folder() {
        const GB: u64 = 1 << 30;
        assert_eq!(room(GB, Some(100 * GB)).bytes, 7 * GB, "the ceiling of the folder");
        assert_eq!(room(GB, None).bytes, 7 * GB);
        assert_eq!(room(9 * GB, Some(100 * GB)).bytes, 0);
        let tight = room(0, Some(3 * GB));
        assert_eq!((tight.bytes, tight.why.contains("nearly full")), (GB, true));
        assert_eq!(room(0, Some(GB)).bytes, SMALL, "a small copy is always written");
    }

    /// A copy that fails halfway, for whatever reason, leaves the last whole one and nothing beside it.
    #[test]
    fn the_last_copy_stays_until_the_next_is_whole() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-copies-last-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let meta = Meta {
            name: "a".into(),
            original: None,
            format: None,
            through: None,
            extension: EXTENSION.into(),
            revision: 1,
            protected: false,
            pictures: Vec::new(),
        };
        store.write(1, &meta, |out| Ok(out.write_all(b"whole").map(|()| 5)?)).unwrap();
        let files = || {
            let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
            names.sort();
            names
        };
        let before = files();
        let half = store.write(1, &meta, |out| {
            let mut out = Capped { out, left: 4 << 20, past: false };
            out.write_all(&vec![0; 3 << 20])?;
            out.write_all(&vec![0; 3 << 20])?;
            Ok(6 << 20)
        });
        assert!(matches!(half, Err(FormatError::Write(e)) if e.kind() == ErrorKind::StorageFull));
        assert_eq!(files(), before);
        assert_eq!(std::fs::read(dir.join(format!("{}.{EXTENSION}", store.key(1)))).unwrap(), b"whole");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
