//! Takes back what a run did to files, for a batch that fails or is cancelled.
//!
//! Every change of the disk goes through [`crate::write_atomic`] or a function of [`crate::output`]
//! ([`put`](crate::output::put) for what was staged). Each tells the journal here about its one path, right before the
//! change and right after it ([`changing`]). [`collect`] keeps the journal of a run, [`atomic`] undoes it when the run
//! fails, and dropping it keeps what the run did. The rules of [`Journal::undo`]:
//!
//! - Only paths the run itself wrote, created or removed are touched. Whatever else is in the same folders stays, also
//!   what another program added there meanwhile.
//! - No original is destroyed before the run around it has succeeded. A file and a folder that was replaced as a whole
//!   are kept under a second name on the disk. A file that can get none is kept in memory, a large one as a copy. A
//!   change whose original cannot be kept is refused.
//! - A path is put back only while it holds what the run left there, or nothing. Any other path stays as it is, and so
//!   does one that cannot be written. [`Left`] names it, and where its original is.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

/// Most bytes of earlier files kept in memory by one journal, on a disk without second names; further ones are copied.
pub const MAX_BACKUP_BYTES: usize = 256 << 20;
/// Most files and folders looked at in one folder put in place.
const MAX_TREE: usize = 1 << 20;
/// Most links followed from one path.
const MAX_LINKS: usize = 40;
/// Most names tried for an original kept on the disk.
const MAX_TRIES: usize = 1_000;
/// Most characters of a file's name in the name its original is kept under.
const MAX_NAME: usize = 50;
/// Most paths [`names`] names.
const MAX_NAMED: usize = 20;

/// What is at a path, as far as it shows whether something changed.
#[derive(Clone, Debug, PartialEq)]
enum Stamp {
    Nothing,
    File {
        size: u64,
        modified: SystemTime,
        inode: u64,
    },
    /// A folder without what is in it, by its inode.
    Folder(u64),
    Link(PathBuf),
    /// A folder with everything in it, by path relative to it (itself under the empty path).
    Tree(BTreeMap<PathBuf, Stamp>),
}

/// What a change found at its path.
enum Was {
    Nothing,
    File {
        bytes: Vec<u8>,
        mode: std::fs::Permissions,
    },
    Folder(std::fs::Permissions),
    Link(PathBuf),
    /// A file or folder that is kept under this name.
    Aside(PathBuf),
}

/// The changes of one path, from the first to the last.
struct Entry {
    /// The path as the run named it.
    shown: PathBuf,
    /// Where it is, with the links on the way followed.
    place: PathBuf,
    was: Was,
    before: Stamp,
    /// What the run left there; `None` when that is not known.
    after: Option<Stamp>,
}

/// By place, what a change found there and what stands for it since its undo: the same content in a new file.
type Restored = HashMap<PathBuf, (Stamp, Stamp)>;

struct State {
    entries: Vec<Entry>,
    /// The last entry of each place.
    last: HashMap<PathBuf, usize>,
    /// What runs inside this one put back.
    restored: Restored,
    /// Bytes kept in memory.
    bytes: usize,
    /// Most bytes kept there.
    limit: usize,
}

impl Default for State {
    fn default() -> Self {
        State { entries: Vec::new(), last: HashMap::new(), restored: Restored::new(), bytes: 0, limit: MAX_BACKUP_BYTES }
    }
}

thread_local! {
    static JOURNAL: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// A path that [`Journal::undo`] did not put back.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Left {
    pub path: PathBuf,
    /// Where its original is; `None` when there was none, or it is lost.
    pub kept: Option<PathBuf>,
}

impl fmt::Display for Left {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.path.display())?;
        match &self.kept {
            Some(kept) => write!(f, " (the original is {})", kept.display()),
            None => Ok(()),
        }
    }
}

/// Says which paths were left, for an error message.
pub fn names(left: &[Left]) -> String {
    let named: Vec<String> = left.iter().take(MAX_NAMED).map(Left::to_string).collect();
    let more = match left.len().saturating_sub(named.len()) {
        0 => String::new(),
        more => format!(", {more} more"),
    };
    format!("these files could not be put back and may have changed: {}{more}", named.join(", "))
}

/// What [`collect`] kept; [`Journal::undo`] takes the changes back.
pub struct Journal(State);

impl Journal {
    /// Whether nothing was changed.
    pub fn is_empty(&self) -> bool {
        self.0.entries.is_empty()
    }

    /// Puts back every path the run changed, the last change first. Returns those that it left.
    pub fn undo(mut self) -> Vec<Left> {
        std::mem::take(&mut self.0).undo().0
    }
}

impl Drop for Journal {
    /// The run is done: its originals are not needed any more.
    fn drop(&mut self) {
        for entry in &self.0.entries {
            if let Was::Aside(aside) = &entry.was {
                discard(aside);
            }
        }
    }
}

/// Puts back what collected before. A journal nobody took is that of a run that panicked: it is undone.
struct Restore(Option<State>);

impl Drop for Restore {
    fn drop(&mut self) {
        let before = self.0.take();
        let stopped = JOURNAL.with(|j| j.try_borrow_mut().ok().and_then(|mut j| std::mem::replace(&mut *j, before)));
        if let Some(state) = stopped {
            let _ = state.undo();
        }
    }
}

/// Runs `f` and keeps the journal of what it changes. Nothing is put back until [`Journal::undo`].
pub fn collect<T>(f: impl FnOnce() -> T) -> (T, Journal) {
    collect_within(MAX_BACKUP_BYTES, f)
}

fn collect_within<T>(limit: usize, f: impl FnOnce() -> T) -> (T, Journal) {
    let _restore = Restore(JOURNAL.with(|j| j.replace(Some(State { limit, ..State::default() }))));
    let out = f();
    let state = JOURNAL.with(|j| j.take()).unwrap_or_default();
    (out, Journal(state))
}

/// Runs `f`, which changes several files that belong together. When it fails, every path it changed is put
/// back; the error then comes with those that were left. When it succeeds, a [`collect`] around this call
/// can still take the changes back.
pub fn atomic<T, E>(f: impl FnOnce() -> Result<T, E>) -> Result<T, (E, Vec<Left>)> {
    atomic_within(MAX_BACKUP_BYTES, f)
}

fn atomic_within<T, E>(limit: usize, f: impl FnOnce() -> Result<T, E>) -> Result<T, (E, Vec<Left>)> {
    let (out, mut journal) = collect_within(limit, f);
    match out {
        Ok(v) => {
            JOURNAL.with(|j| {
                if let Ok(mut j) = j.try_borrow_mut()
                    && let Some(outer) = j.as_mut()
                {
                    outer.append(std::mem::take(&mut journal.0));
                }
            });
            Ok(v)
        }
        Err(e) => {
            let (left, restored) = std::mem::take(&mut journal.0).undo();
            JOURNAL.with(|j| {
                if let Ok(mut j) = j.try_borrow_mut()
                    && let Some(outer) = j.as_mut()
                {
                    outer.note_restored(restored);
                }
            });
            Err((e, left))
        }
    }
}

/// Whether a journal is kept: a change made now is taken back when the run around it fails.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn is_kept() -> bool {
    with_state(|_| ()).is_some()
}

/// Runs `change`, which writes, creates or removes what is at `path`, and nothing else. `through`: it follows a link at
/// `path`, as a write does. Refused, before `change` runs, when what is there cannot be kept.
pub(crate) fn changing<T>(path: &Path, through: bool, change: impl FnOnce() -> T) -> io::Result<T> {
    let at = begin(path, through)?;
    let out = change();
    if at.is_some() {
        settle(at, left_at(path, through));
    }
    Ok(out)
}

/// Creates the folder `path`. One that another program made meanwhile is not the run's.
pub(crate) fn create_dir(path: &Path) -> io::Result<()> {
    let at = begin(path, false)?;
    let made = std::fs::create_dir(path);
    if made.is_ok() {
        settle(at, left_at(path, false));
    } else if let Some(at) = at {
        with_state(|state| state.forget(at));
    }
    made
}

/// [`changing`] for a file that `make` creates. One that another program made meanwhile is not the run's.
pub(crate) fn creating(path: &Path, make: impl FnOnce() -> io::Result<()>) -> io::Result<io::Result<()>> {
    let at = begin(path, true)?;
    let made = make();
    match at {
        Some(at) if made.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::AlreadyExists) => {
            with_state(|state| state.forget(at));
        }
        at if at.is_some() => settle(at, left_at(path, true)),
        _ => {}
    }
    Ok(made)
}

/// What is at `path` right after a change; `None` when that cannot be told.
fn left_at(path: &Path, through: bool) -> Option<Stamp> {
    std::path::absolute(path).and_then(|path| place(&path, through)).and_then(|place| stamp(&place)).ok()
}

/// Notes what the run left at the path of entry `at`.
fn settle(at: Option<usize>, now: Option<Stamp>) {
    with_state(|state| {
        if let Some(entry) = at.and_then(|at| state.entries.get_mut(at)) {
            entry.after = now;
        }
    });
}

/// Moves the staged file or folder `temp` to `target`, in the place of what is there. A folder it replaces is kept beside
/// it until the run is done. Only for a run that keeps a journal.
pub(crate) fn move_in(temp: &Path, target: &Path) -> io::Result<()> {
    // Moving it changes none of this, and nobody else's change of the target gets into it.
    let new = tree(temp)?;
    if !matches!(new, Stamp::Tree(_)) {
        let at = begin(target, false)?;
        std::fs::rename(temp, target)?;
        settle(at, Some(new));
        return Ok(());
    }
    let shown = std::path::absolute(target)?;
    let place = place(&shown, false)?;
    let before = stamp(&place)?;
    let was = if before == Stamp::Nothing {
        Was::Nothing
    } else {
        let aside = free_name(&place)?;
        if swap(temp, &place) {
            // What was there has the name of the new one now, which is the caller's to use again.
            if let Err(e) = std::fs::rename(temp, &aside) {
                swap(temp, &place);
                return Err(e);
            }
            let entry = Entry { shown, place, was: Was::Aside(aside), before, after: Some(new) };
            with_state(|state| state.push(entry));
            return Ok(());
        }
        std::fs::rename(&place, &aside)?;
        Was::Aside(aside)
    };
    // From here on the undo puts the original back, also when the move fails.
    let entry = Entry { shown, place: place.clone(), was, before, after: Some(Stamp::Nothing) };
    let at = with_state(|state| state.push(entry));
    std::fs::rename(temp, &place)?;
    settle(at, Some(new));
    Ok(())
}

/// Lets `one` and `two` change places in one step, so that a process killed at any time leaves one of them at each. False
/// where the system or the disk cannot; nothing has changed then.
#[cfg(any(target_os = "linux", target_vendor = "apple"))]
fn swap(one: &Path, two: &Path) -> bool {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, one, CWD, two, RenameFlags::EXCHANGE).is_ok()
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn swap(_: &Path, _: &Path) -> bool {
    false
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    JOURNAL.with(|j| j.try_borrow_mut().ok().and_then(|mut j| j.as_mut().map(f)))
}

/// Keeps what is at `path` before it is changed, unless it is what the run left there itself. Answers the entry of the
/// path, or `None` when no journal is kept.
fn begin(path: &Path, through: bool) -> io::Result<Option<usize>> {
    let kept = with_state(|state| -> io::Result<usize> {
        let shown = std::path::absolute(path)?;
        let place = place(&shown, through)?;
        let before = stamp(&place)?;
        if let Some(&at) = state.last.get(&place)
            && let Some(Entry { after: Some(after), .. }) = state.entries.get(at)
            && same(after, &before, &place, &state.restored)
        {
            return Ok(at);
        }
        let was = state.keep(&place, &before)?;
        Ok(state.push(Entry { shown, place, was, after: Some(before.clone()), before }))
    });
    kept.transpose().map_err(|e| io::Error::new(e.kind(), format!("cannot keep what is at {} while it is changed: {e}", path.display())))
}

impl State {
    fn push(&mut self, entry: Entry) -> usize {
        let at = self.entries.len();
        self.last.insert(entry.place.clone(), at);
        self.entries.push(entry);
        at
    }

    /// Drops entry `at`, the last one, if the run changed nothing there.
    fn forget(&mut self, at: usize) {
        let unchanged = |entry: &Entry| entry.after.as_ref() == Some(&entry.before);
        if at.saturating_add(1) == self.entries.len()
            && self.entries.last().is_some_and(unchanged)
            && let Some(entry) = self.entries.pop()
        {
            if let Was::Aside(aside) = &entry.was {
                discard(aside);
            }
            self.last.remove(&entry.place);
        }
    }

    /// Keeps what is at `place`, whose stamp is `now`.
    fn keep(&mut self, place: &Path, now: &Stamp) -> io::Result<Was> {
        let size = match now {
            Stamp::Nothing => return Ok(Was::Nothing),
            Stamp::Link(target) => return Ok(Was::Link(target.clone())),
            Stamp::Folder(_) | Stamp::Tree(_) => return Ok(Was::Folder(std::fs::symlink_metadata(place)?.permissions())),
            Stamp::File { size, .. } => usize::try_from(*size).unwrap_or(usize::MAX),
        };
        let meta = std::fs::symlink_metadata(place)?;
        if !meta.is_file() {
            return Err(io::Error::other("it is no plain file"));
        }
        // Every writer puts a new file in the place of the old one, so a second name keeps the old one as it is. It is on
        // the same disk: what takes the disk away or fills it takes no original with it.
        if let Ok(aside) = free_name(place)
            && second_name(place, &aside)
        {
            return Ok(Was::Aside(aside));
        }
        if self.bytes.saturating_add(size) <= self.limit
            && let Ok(bytes) = std::fs::read(place)
        {
            self.bytes = self.bytes.saturating_add(bytes.len());
            return Ok(Was::File { bytes, mode: meta.permissions() });
        }
        let aside = free_name(place)?;
        if let Err(e) = std::fs::copy(place, &aside) {
            let _ = std::fs::remove_file(&aside);
            return Err(e);
        }
        if let Ok(date) = meta.modified() {
            set_date(&aside, date);
        }
        Ok(Was::Aside(aside))
    }

    /// Takes over the changes of a finished run inside this one.
    fn append(&mut self, inner: State) {
        self.note_restored(inner.restored);
        self.bytes = self.bytes.saturating_add(inner.bytes);
        for entry in inner.entries {
            self.push(entry);
        }
    }

    fn note_restored(&mut self, restored: Restored) {
        for (place, (was, is)) in restored {
            note_restored(&mut self.restored, place, was, is);
        }
    }

    /// Puts every path back. Answers those that it left, and what it put back.
    fn undo(self) -> (Vec<Left>, Restored) {
        if !self.entries.is_empty() {
            crate::written::touched();
        }
        let mut left = Vec::new();
        let mut restored = self.restored;
        for entry in self.entries.into_iter().rev() {
            match entry.undo(&restored) {
                Ok(()) => {
                    if let Ok(now) = stamp(&entry.place) {
                        note_restored(&mut restored, entry.place, entry.before, now);
                    }
                }
                Err(e) => left.push(e),
            }
        }
        left.sort();
        left.dedup();
        (left, restored)
    }
}

fn note_restored(all: &mut Restored, place: PathBuf, was: Stamp, is: Stamp) {
    // Put back again: it still stands for what it stood for.
    let was = match all.get(&place) {
        Some((first, then)) if *then == was => first.clone(),
        _ => was,
    };
    all.insert(place, (was, is));
}

/// Whether `now`, at `place`, is the `expected` one or what was put back for it.
fn same(expected: &Stamp, now: &Stamp, place: &Path, restored: &Restored) -> bool {
    if let (Stamp::Tree(expected), Stamp::Tree(now)) = (expected, now) {
        let paths: BTreeSet<&PathBuf> = expected.keys().chain(now.keys()).collect();
        return paths.into_iter().all(|rel| {
            let at = if rel.as_os_str().is_empty() { place.to_path_buf() } else { place.join(rel) };
            same(expected.get(rel).unwrap_or(&Stamp::Nothing), now.get(rel).unwrap_or(&Stamp::Nothing), &at, restored)
        });
    }
    expected == now || restored.get(place).is_some_and(|(was, is)| was == expected && is == now)
}

impl Entry {
    /// Puts the path back as the first change found it.
    fn undo(&self, restored: &Restored) -> Result<(), Left> {
        let whole = matches!(self.after, Some(Stamp::Tree(_)));
        let Ok(now) = (if whole { tree(&self.place) } else { stamp(&self.place) }) else { return Err(self.left()) };
        // A folder that was moved aside is not there any more, whatever has its name.
        let moved = matches!((&self.was, &self.before), (Was::Aside(_), Stamp::Folder(_)));
        if (now == self.before && !moved) || self.stands(&now) {
            match &self.was {
                Was::Aside(aside) => discard(aside),
                Was::File { .. } => self.date_back(),
                _ => {}
            }
            return Ok(());
        }
        let own = self.after.as_ref().is_some_and(|after| same(after, &now, &self.place, restored));
        if (own || now == Stamp::Nothing) && self.put_back(&now).is_ok() { Ok(()) } else { Err(self.left()) }
    }

    /// Whether `now`, which is at the path, is as good as what was there.
    fn stands(&self, now: &Stamp) -> bool {
        match (&self.was, now) {
            (Was::File { bytes, mode }, Stamp::File { size, .. }) => {
                usize::try_from(*size).is_ok_and(|size| size == bytes.len())
                    && std::fs::symlink_metadata(&self.place).is_ok_and(|m| m.permissions() == *mode)
                    && std::fs::read(&self.place).is_ok_and(|now| now == *bytes)
            }
            (Was::Folder(_), Stamp::Folder(_)) => true,
            _ => false,
        }
    }

    /// Replaces `now`, what the run left there, by what was there.
    fn put_back(&self, now: &Stamp) -> io::Result<()> {
        let place = &self.place;
        match now {
            Stamp::Nothing => {}
            // Replaced in one step.
            Stamp::File { .. } if matches!((&self.was, &self.before), (Was::File { .. }, _) | (Was::Aside(_), Stamp::File { .. })) => {}
            Stamp::File { .. } | Stamp::Link(_) => std::fs::remove_file(place)?,
            // Fails when something is in it that the run did not make.
            Stamp::Folder(_) => std::fs::remove_dir(place)?,
            Stamp::Tree(_) => std::fs::remove_dir_all(place)?,
        }
        if let (false, Some(folder)) = (matches!(self.was, Was::Nothing), place.parent()) {
            std::fs::create_dir_all(folder)?;
        }
        match &self.was {
            Was::Nothing => Ok(()),
            Was::File { bytes, mode } => {
                replace(place, bytes)?;
                set_mode(place, mode)?;
                self.date_back();
                Ok(())
            }
            Was::Folder(mode) => {
                std::fs::create_dir(place)?;
                set_mode(place, mode)
            }
            Was::Link(target) => link(target, place),
            Was::Aside(aside) => std::fs::rename(aside, place),
        }
    }

    /// Gives the file at the place, written anew, the date of the original: what knows a file by its date takes it for
    /// changed otherwise.
    fn date_back(&self) {
        if let Stamp::File { modified, .. } = self.before {
            set_date(&self.place, modified);
        }
    }

    /// The path as one that was left, its original on the disk. A second name is given also when it cannot be looked at:
    /// a disk that is away comes back with it.
    fn left(&self) -> Left {
        let kept = match &self.was {
            Was::Aside(aside) => Some(aside.clone()),
            Was::File { bytes, mode } => write_original(&self.place, bytes, mode).or_else(|| write_in_temp(&self.place, bytes, mode)),
            Was::Nothing | Was::Folder(_) | Was::Link(_) => None,
        };
        Left { path: self.shown.clone(), kept }
    }
}

/// Writes an original that was in memory only under a free name for `place`, and answers that name.
fn write_original(place: &Path, bytes: &[u8], mode: &std::fs::Permissions) -> Option<PathBuf> {
    let name = free_name(place).ok()?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&name).ok()?;
    if file.write_all(bytes).and_then(|()| file.sync_all()).is_err() {
        discard(&name);
        return None;
    }
    // The content is safe, whatever becomes of its mode.
    let _ = set_mode(&name, mode);
    Some(name)
}

/// [`write_original`] in the folder for temporary files, for when the folder of `place` takes nothing.
#[cfg(not(target_arch = "wasm32"))]
fn write_in_temp(place: &Path, bytes: &[u8], mode: &std::fs::Permissions) -> Option<PathBuf> {
    write_original(&std::env::temp_dir().join(place.file_name()?), bytes, mode)
}

/// The browser has no such folder.
#[cfg(target_arch = "wasm32")]
fn write_in_temp(_: &Path, _: &[u8], _: &std::fs::Permissions) -> Option<PathBuf> {
    None
}

/// Gives the file at `place` the second name `aside`; `false` where the disk has no such thing.
fn second_name(place: &Path, aside: &Path) -> bool {
    #[cfg(test)]
    if tests::NO_SECOND_NAMES.get() {
        return false;
    }
    std::fs::hard_link(place, aside).is_ok()
}

fn set_mode(place: &Path, mode: &std::fs::Permissions) -> io::Result<()> {
    if std::fs::symlink_metadata(place)?.permissions() == *mode { Ok(()) } else { std::fs::set_permissions(place, mode.clone()) }
}

/// Dates the file at `path`. Where that cannot be done its content is right all the same.
fn set_date(path: &Path, date: SystemTime) {
    // One that is read-only can still get a date on some systems.
    let open = std::fs::File::options().write(true).open(path).or_else(|_| std::fs::File::open(path));
    let _ = open.and_then(|file| file.set_modified(date));
}

/// Not [`crate::write_atomic`], which asks whether it may.
#[cfg(not(target_arch = "wasm32"))]
fn replace(place: &Path, bytes: &[u8]) -> io::Result<()> {
    match craft_atomic::atomic_write(place, bytes) {
        Err(e) if !craft_atomic::written_but_not_flushed(&e) => Err(e),
        _ => Ok(()),
    }
}

/// The browser writes only to held paths, which have no journal.
#[cfg(target_arch = "wasm32")]
fn replace(_: &Path, _: &[u8]) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(unix)]
fn link(target: &Path, place: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, place)
}

#[cfg(not(unix))]
fn link(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Removes an original that is not needed. One that cannot be removed stays.
fn discard(aside: &Path) {
    let folder = std::fs::symlink_metadata(aside).is_ok_and(|m| m.is_dir());
    let _ = if folder { std::fs::remove_dir_all(aside) } else { std::fs::remove_file(aside) };
}

/// A free name to keep the original of `place` under: beside it, but never inside a font that is a folder, whose files
/// are all read.
fn free_name(place: &Path) -> io::Result<PathBuf> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    // A UFO need not be named as one.
    let font = |a: &&Path| {
        a.extension().is_some_and(|e| ["ufo", "glyphspackage", crate::EXTENSION].iter().any(|own| e.eq_ignore_ascii_case(own)))
            || a.join("metainfo.plist").is_file()
    };
    let beside = place.ancestors().skip(1).filter(font).last().unwrap_or(place);
    let name: String = place.file_name().unwrap_or_default().to_string_lossy().chars().take(MAX_NAME).collect();
    for _ in 0..MAX_TRIES {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let free = beside.with_file_name(format!(".{name}.{}-{n}.old", std::process::id()));
        if stamp(&free)? == Stamp::Nothing {
            return Ok(free);
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Where `path` is, one spelling per place: the links on the way followed, and with `through` one at its end.
fn place(path: &Path, through: bool) -> io::Result<PathBuf> {
    let mut path = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        let at = match (path.parent(), path.file_name()) {
            (Some(folder), Some(name)) => real(folder).join(name),
            _ => real(&path),
        };
        match std::fs::read_link(&at) {
            Ok(target) if through => path = at.parent().map_or_else(|| target.clone(), |folder| folder.join(&target)),
            _ => return Ok(at),
        }
    }
    Err(io::Error::other("too many links"))
}

/// The folder `path` without links; what is not there yet is taken as it is spelled.
fn real(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    for above in path.ancestors() {
        if let Ok(there) = std::fs::canonicalize(above) {
            return missing.into_iter().rev().fold(there, |mut at, part| {
                match part {
                    Component::Normal(name) => at.push(name),
                    Component::ParentDir => {
                        at.pop();
                    }
                    _ => {}
                }
                at
            });
        }
        missing.extend(above.components().next_back());
    }
    path.to_path_buf()
}

fn stamp(place: &Path) -> io::Result<Stamp> {
    match std::fs::symlink_metadata(place) {
        Ok(meta) if meta.is_symlink() => Ok(Stamp::Link(std::fs::read_link(place)?)),
        Ok(meta) if meta.is_dir() => Ok(Stamp::Folder(inode(&meta))),
        Ok(meta) => Ok(Stamp::File { size: meta.len(), modified: meta.modified()?, inode: inode(&meta) }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Stamp::Nothing),
        Err(e) => Err(e),
    }
}

/// The stamp of `place` with everything in it, if it is a folder.
fn tree(place: &Path) -> io::Result<Stamp> {
    let top = stamp(place)?;
    if !matches!(top, Stamp::Folder(_)) {
        return Ok(top);
    }
    let mut all = BTreeMap::from([(PathBuf::new(), top)]);
    let mut open = vec![PathBuf::new()];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(place.join(&folder))? {
            let rel = folder.join(entry?.file_name());
            let at = stamp(&place.join(&rel))?;
            if matches!(at, Stamp::Folder(_)) {
                open.push(rel.clone());
            }
            all.insert(rel, at);
            if all.len() > MAX_TREE {
                return Err(io::Error::other(format!("{} holds more than {MAX_TREE} files", place.display())));
            }
        }
    }
    Ok(Stamp::Tree(all))
}

#[cfg(unix)]
fn inode(meta: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(meta)
}

#[cfg(not(unix))]
fn inode(_: &std::fs::Metadata) -> u64 {
    0
}

#[cfg(test)]
#[path = "rollback_tests.rs"]
mod tests;
