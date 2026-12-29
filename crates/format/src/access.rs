//! The folders automation may read and write, and for whom a thread works.
//!
//! [`AutomationRoots`] holds the two folders and [`Scope`] says for whom the calling thread works: for the person, or for
//! a request of an agent, which the roots confine. Whatever opens a file asks here, at the place where it opens it:
//! every write goes through [`crate::output`], and reads through [`open`], [`read`], [`read_to_string`] and [`read_dir`].
//! Work that goes on later, or on another thread, takes along the scope it was asked for under ([`scope`],
//! [`Scope::run`]), and what is kept for a later look knows for whom it was made ([`Reader`]).
//!
//! The app's own folders (settings, modules, macros, recovery copies, kept versions) are outside of this: a request
//! changes them only through commands that say what goes there. [`unguarded`] marks where the app does so.
//!
//! Paths are compared as the file system sees them: made absolute against the working directory,
//! links followed (for a file that doesn't exist yet, the links of its nearest existing folder,
//! the rest of the path being plain names, so `..` below a missing folder is refused, and so is a
//! link that leads nowhere), then compared with the root by whole folder names (`/work2` is not
//! inside `/work`), ignoring case on Windows. Read and write access are separate: a root left out
//! grants none of its access. Without roots nothing is checked.
//!
//! A refusal doesn't say what stands at the path: one that leads outside and one that can't be
//! followed get the same sentence, whatever is there. For the same reason a path that comes back
//! into the root through `..` from a folder outside is refused also when that folder exists
//! ([`AutomationRoots::climbs_from_known`]).
//!
//! A path is checked, then opened: another program that swaps in a link between the two can still
//! win that race. The roots keep an agent to the files it was given; they don't guard against other
//! programs on the computer.

mod reader;
#[cfg(test)]
mod tests;

pub use reader::{PerReader, Reader};

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// Read access or write access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

impl Access {
    fn word(self) -> &'static str {
        match self {
            Access::Read => "read",
            Access::Write => "write",
        }
    }
}

/// The folders automation may read and write; a kind without a root grants no access of its kind.
#[derive(Debug, PartialEq, Eq)]
pub struct AutomationRoots {
    /// Folders files may be read from; the first is the one people chose for it.
    read: Vec<Root>,
    write: Option<Root>,
    /// A folder nothing may be written in, also inside the write root (links followed).
    kept: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
struct Root {
    /// The folder made absolute, links followed: what paths are compared with.
    resolved: PathBuf,
    /// The same without Windows' `\\?\` prefix, for people.
    shown: PathBuf,
}

impl Root {
    /// The folder at `path`, which must exist.
    fn open(path: &Path, access: Access) -> Result<Self, String> {
        let kind = access.word();
        let resolved = std::fs::canonicalize(path)
            .and_then(|p| if p.is_dir() { Ok(p) } else { Err(std::io::ErrorKind::NotADirectory.into()) })
            .map_err(|e| format!("cannot open the automation {kind} root `{}`: {e}", path.display()))?;
        Ok(Self { shown: plain(&resolved), resolved })
    }
}

impl AutomationRoots {
    /// The roots `read` and `write`, which must be existing folders; `None` when neither is given
    /// (nothing is confined then).
    pub fn new(read: Option<&Path>, write: Option<&Path>) -> Result<Option<Arc<Self>>, String> {
        if read.is_none() && write.is_none() {
            return Ok(None);
        }
        let read = read.map(|p| Root::open(p, Access::Read)).transpose()?.into_iter().collect();
        let write = write.map(|p| Root::open(p, Access::Write)).transpose()?;
        Ok(Some(Arc::new(Self { read, write, kept: None })))
    }

    /// The roots of agents a person let in: `read` for reading, `write` for writing and for reading what was written
    /// there. Without a folder they grant nothing, never everything. Nothing may be written in `kept`, the app's settings
    /// folder, also when `write` holds it: what agents may do is saved there.
    pub fn for_agents(read: Option<&Path>, write: Option<&Path>, kept: Option<&Path>) -> Result<Arc<Self>, String> {
        let mut folders = read.map(|p| Root::open(p, Access::Read)).transpose()?.into_iter().collect::<Vec<_>>();
        let write = write.map(|p| Root::open(p, Access::Write)).transpose()?;
        if let Some(root) = &write
            && !folders.iter().any(|folder| inside(&root.resolved, &folder.resolved))
        {
            folders.push(Root { resolved: root.resolved.clone(), shown: root.shown.clone() });
        }
        let kept = match kept {
            // A folder that doesn't exist yet counts as it will once it is made.
            Some(dir) => {
                let unsure = || format!("the settings folder {} cannot be kept from agents", dir.display());
                Some(dir.to_str().and_then(|text| resolve(text).ok().flatten()).ok_or_else(unsure)?)
            }
            None => None,
        };
        Ok(Arc::new(Self { read: folders, write, kept }))
    }

    /// The first read root, absolute with its links followed.
    pub fn read_root(&self) -> Option<&Path> {
        self.read.first().map(|r| r.shown.as_path())
    }

    /// The write root, absolute with its links followed.
    pub fn write_root(&self) -> Option<&Path> {
        self.write.as_ref().map(|r| r.shown.as_path())
    }

    /// One sentence for people and agents: which folders may be read and written.
    pub fn describe(&self) -> String {
        let show = |root: Option<&Path>| root.map_or_else(|| "none".to_string(), |r| r.display().to_string());
        format!("files are confined: read root {}, write root {}", show(self.read_root()), show(self.write_root()))
    }

    /// May the file or folder at `path` be read (or written)? `Err` says why not, in the same words whatever is there.
    pub fn check(&self, path: &str, access: Access) -> Result<(), String> {
        self.resolved(path, access).map(|_| ())
    }

    /// `path` absolute with its links followed, when it lies inside the root of `access`.
    pub fn resolved(&self, path: &str, access: Access) -> Result<PathBuf, String> {
        let roots = match access {
            Access::Read => self.read.as_slice(),
            Access::Write => self.write.as_slice(),
        };
        let Some(first) = roots.first() else {
            return Err(format!("automation filesystem access is not granted: {} authority is absent: {path}", access.word()));
        };
        let kept =
            |resolved: &Path| access == Access::Write && self.kept.as_ref().is_some_and(|kept| inside(resolved, kept) || within(resolved, kept));
        match resolve(path)? {
            Some(resolved) if roots.iter().any(|root| inside(&resolved, &root.resolved)) && !kept(&resolved) && self.climbs_from_known(path) => {
                Ok(resolved)
            }
            _ => {
                let shown = first.shown.display();
                Err(format!("automation path rejected: outside the {} root {shown}, or it cannot be followed: {path}", access.word()))
            }
        }
    }

    /// Whether every `..` of `path` is applied to a folder inside one of the roots, links followed, or to one that is there
    /// for certain: a folder above a root or the working directory, or that directory, named without links. Any other would
    /// tell by the answer whether it exists.
    fn climbs_from_known(&self, path: &str) -> bool {
        let Ok(absolute) = std::path::absolute(path) else { return false };
        if !absolute.components().any(|c| c == Component::ParentDir) {
            return true;
        }
        let roots = || self.read.iter().chain(&self.write).map(|root| root.resolved.as_path());
        let here = std::env::current_dir().ok();
        let certain = |folder: &Path| roots().chain(here.as_deref()).any(|known| known.starts_with(folder));
        let mut at = PathBuf::new();
        for part in absolute.components() {
            if part != Component::ParentDir {
                at.push(part);
                continue;
            }
            let Ok(folder) = std::fs::canonicalize(&at) else { return false };
            // A link outside is news too, wherever it leads.
            if !roots().any(|root| inside(&folder, root)) && !(folder == at && certain(&folder)) {
                return false;
            }
            at = folder;
            at.pop();
        }
        true
    }
}

/// For whom a thread works.
#[derive(Clone, Debug, Default)]
pub struct Scope {
    roots: Option<Arc<AutomationRoots>>,
    request: bool,
}

impl PartialEq for Scope {
    fn eq(&self, other: &Self) -> bool {
        let same = match (&self.roots, &other.roots) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same && self.request == other.request
    }
}

impl Eq for Scope {}

impl Scope {
    /// The person at the computer: nothing is confined. A thread works for the person until told otherwise.
    pub const PERSON: Scope = Scope { roots: None, request: false };

    /// A request of an agent, inside `roots` when there are any. Its exports stay inside the destination they name.
    pub fn request(roots: Option<Arc<AutomationRoots>>) -> Scope {
        Scope { roots, request: true }
    }

    pub fn is_request(&self) -> bool {
        self.request
    }

    /// The folders it is confined to; `None` when files are not confined.
    pub fn roots(&self) -> Option<&Arc<AutomationRoots>> {
        self.roots.as_ref()
    }

    /// Runs `f` in this scope and no other, also inside another one.
    pub fn run<T>(&self, f: impl FnOnce() -> T) -> T {
        let _restore = Restore(SCOPE.with(|s| s.replace(self.clone())));
        f()
    }
}

thread_local! {
    /// The scope this thread works in ([`Scope::run`]).
    static SCOPE: RefCell<Scope> = const { RefCell::new(Scope::PERSON) };
}

/// Puts the scope it replaced back when dropped, also when the work panics.
struct Restore(Scope);

impl Drop for Restore {
    fn drop(&mut self) {
        let previous = std::mem::take(&mut self.0);
        SCOPE.with(|s| *s.borrow_mut() = previous);
    }
}

/// Whether `error` says that automation roots kept something from a file, or from a command that reaches files past them.
pub fn is_refusal(error: &str) -> bool {
    ["automation path rejected", "automation filesystem access", "automation file access", "automation roots"].iter().any(|part| error.contains(part))
}

/// The scope this thread works in.
pub fn scope() -> Scope {
    SCOPE.with(|s| s.borrow().clone())
}

/// Runs `f` with `roots` in force on this thread; `None` runs it as things stand.
pub fn confine<T>(roots: Option<&Arc<AutomationRoots>>, f: impl FnOnce() -> T) -> T {
    match roots {
        Some(_) => Scope { roots: roots.cloned(), ..scope() }.run(f),
        None => f(),
    }
}

/// The roots in force on this thread, if any.
pub fn current() -> Option<Arc<AutomationRoots>> {
    SCOPE.with(|s| s.borrow().roots.clone())
}

/// Runs `f` without the roots: for one of the app's own folders, at a place no parameter names, and to read what stands
/// where a write that was allowed goes.
pub fn unguarded<T>(f: impl FnOnce() -> T) -> T {
    Scope { roots: None, ..scope() }.run(f)
}

/// The links agents brought into fonts, with the folders each is read inside, for as long as the app runs.
static KEPT: std::sync::RwLock<BTreeMap<PathBuf, Arc<AutomationRoots>>> = std::sync::RwLock::new(BTreeMap::new());

/// `path` absolute with `.` dropped and `..` applied to the text.
fn lexical(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in std::path::absolute(path).ok()?.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    Some(out)
}

/// From now on the link `path` is read only inside `roots`, links followed when it is read.
pub fn keep_link(path: &Path, roots: &Arc<AutomationRoots>) {
    let names = [lexical(path), std::fs::canonicalize(path).ok()];
    let mut kept = KEPT.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    for name in names.into_iter().flatten() {
        kept.insert(name, Arc::clone(roots));
    }
}

/// The folders the link `path` is read inside, when an agent brought it.
pub fn kept_link(path: &Path) -> Option<Arc<AutomationRoots>> {
    let kept = KEPT.read().unwrap_or_else(std::sync::PoisonError::into_inner);
    if kept.is_empty() {
        return None;
    }
    lexical(path).and_then(|name| kept.get(&name).cloned())
}

/// Whether any agent brought a link.
pub fn keeps_links() -> bool {
    !KEPT.read().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
}

/// May `path` be read here? Always, without roots in force.
pub fn check_read(path: &Path) -> Result<(), String> {
    check(path, Access::Read)
}

/// May `path` be written here? Always, without roots in force.
pub fn check_write(path: &Path) -> Result<(), String> {
    check(path, Access::Write)
}

/// May a reply name `path`, which had its links followed when it was noted down? Always, without roots in force; with
/// them when it is a place inside the read root still, not one a link there leads away from.
pub fn may_name(path: &Path) -> bool {
    let Some(roots) = current() else { return true };
    path.to_str().is_some_and(|text| roots.resolved(text, Access::Read).is_ok_and(|now| now == path))
}

fn check(path: &Path, access: Access) -> Result<(), String> {
    // A link an agent brought into a font is read inside its folders, also by the person's window.
    let roots = current().or_else(|| (access == Access::Read).then(|| kept_link(path)).flatten());
    let Some(roots) = roots else { return Ok(()) };
    let text = path.to_str().ok_or_else(|| format!("automation path rejected: not a UTF-8 path: {}", path.display()))?;
    roots.check(text, access)
}

fn refused(why: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::PermissionDenied, why)
}

/// [`check_read`] as an I/O error.
fn may_read(path: &Path) -> std::io::Result<()> {
    check_read(path).map_err(refused)
}

/// [`check_write`] as an I/O error.
pub(crate) fn may_write(path: &Path) -> std::io::Result<()> {
    check_write(path).map_err(refused)
}

/// [`std::fs::File::open`], inside the read root.
pub fn open(path: &Path) -> std::io::Result<std::fs::File> {
    may_read(path)?;
    std::fs::File::open(path)
}

/// [`std::fs::read`], inside the read root.
pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    may_read(path)?;
    std::fs::read(path)
}

/// [`std::fs::read_to_string`], inside the read root.
pub fn read_to_string(path: &Path) -> std::io::Result<String> {
    may_read(path)?;
    std::fs::read_to_string(path)
}

/// [`std::fs::read_dir`], inside the read root.
pub fn read_dir(path: &Path) -> std::io::Result<std::fs::ReadDir> {
    may_read(path)?;
    std::fs::read_dir(path)
}

/// `path` made absolute with its links followed; for a path that doesn't exist (yet), its nearest
/// existing folder's links followed and the rest appended. `None` when what stands on the way can't
/// be followed: a link that leads nowhere, `..` below a folder that doesn't exist, a file in the
/// place of a folder, a folder that may not be entered. `Err` is about the text of the path alone.
fn resolve(path: &str) -> Result<Option<PathBuf>, String> {
    if path.is_empty() {
        return Err("automation path rejected: path is empty".into());
    }
    if path.contains('\0') {
        return Err(format!("automation path rejected: a path cannot contain a NUL character: {}", path.replace('\0', "\\0")));
    }
    // Checked as given: making `…\NUL` absolute gives the device path `\\.\NUL` on Windows.
    if cfg!(windows) && Path::new(path).components().any(|c| matches!(c, Component::Normal(n) if is_device_name(&n.to_string_lossy()))) {
        return Err(format!("automation path rejected: reserved device names are not allowed: {path}"));
    }
    let absolute = std::path::absolute(path).map_err(|e| format!("automation path rejected: cannot resolve {path}: {e}"))?;
    // The names below the nearest existing folder, last first.
    let mut missing: Vec<OsString> = vec![];
    let mut at = absolute.as_path();
    loop {
        match std::fs::canonicalize(at) {
            Ok(mut found) => {
                found.extend(missing.iter().rev());
                return Ok(Some(found));
            }
            // Something is there, or can't be asked about.
            Err(_) if !std::fs::symlink_metadata(at).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) => return Ok(None),
            Err(_) => {}
        }
        match (at.components().next_back(), at.parent()) {
            (Some(Component::Normal(name)), Some(parent)) => {
                missing.push(name.to_os_string());
                at = parent;
            }
            // `..`, or down to the root (or drive) and it doesn't exist either.
            _ => return Ok(None),
        }
    }
}

/// Is `path` (resolved) `root` or inside it, component by component (without regard to case on
/// Windows, whose file systems ignore it)?
fn inside(path: &Path, root: &Path) -> bool {
    let mut path = path.components();
    root.components().all(|r| path.next().is_some_and(|p| same_component(p, r)))
}

/// Whether `path`, or a folder above it, is the folder `dir` under another name, as a second mount gives it.
#[cfg(unix)]
fn within(path: &Path, dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let of = |path: &Path| std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()));
    of(dir).is_some_and(|dir| path.ancestors().any(|above| of(above) == Some(dir)))
}

/// Following links gives a folder one name here.
#[cfg(not(unix))]
fn within(_: &Path, _: &Path) -> bool {
    false
}

fn same_component(a: Component, b: Component) -> bool {
    if a == b {
        return true;
    }
    if !cfg!(windows) {
        return false;
    }
    match (a.as_os_str().to_str(), b.as_os_str().to_str()) {
        (Some(a), Some(b)) => a.to_lowercase() == b.to_lowercase(),
        _ => false,
    }
}

/// A Windows device name (`CON`, `NUL`, `COM1`… also with an extension), which names no file.
fn is_device_name(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or(component).trim_end_matches(' ').to_ascii_uppercase();
    let numbered = |prefix: &str| stem.strip_prefix(prefix).is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"));
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT")
}

/// `path` without Windows' verbatim prefix: `\\?\C:\x` is `C:\x`, `\\?\UNC\server\share` is
/// `\\server\share`.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}
