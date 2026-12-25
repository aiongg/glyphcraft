//! The session's extension state: installed modules, the macro listing, the last macro run, a
//! macro being recorded, safe mode, the folders, the command log and the reporter cache. It
//! lives on the [`crate::Session`] (per process), not in documents. Plan: `docs/plans/M13.md`
//! § 3 (where installed modules live, folder watching), § 4 › M13.3, M13.5, M13.7, M13.9.
//!
//! The desktop app polls the Modules and Macros folders on focus and every 5 seconds
//! ([`poll_folders`]): only the files' names, sizes and modification times ([`FolderStamps`])
//! are read, and the files themselves only when those changed. The folder contents reach the
//! session as bytes ([`ExtensionState::sync_modules`], [`ExtensionState::sync_macros`]), so
//! tests and the web build hand them over without a folder. In safe mode (`--safe-mode`, the
//! launch keys) modules are listed but none runs until Help › Load Extensions
//! (`app.loadExtensions`) turns them on for the session.
//!
//! The module half, for the packages built on it (M13.4 to M13.6, M13.10):
//!
//! | API | What it does |
//! |---|---|
//! | [`ExtensionState::sync_modules`] | the Modules folder's files in, the registry in line with them; manual copies new and off |
//! | [`ExtensionState::runnable`] | the module `id` if it may run now: installed, turned on, of the kind asked, not in safe mode |
//! | [`ExtensionState::set_module_enabled`] | turns a module on or off and keeps the switch for its file |
//! | [`ExtensionState::forget_module`] | uninstalls a module (its file is the caller's: [`move_out_of_folder`]) |
//! | [`ExtensionState::note_module_error`] | the last error of a module, which `plugin.info` reports |
//! | [`open_folders`], [`poll_folders`] | the desktop app's launch step and its poll |
//! | `module_switches` | the switch per file name, kept in [`SWITCHES_FILE`] in the Modules folder |
//!
//! Owners: M13.3 the module half (folder sync, switches, safe mode); M13.5 the check ids
//! (`check.plugin.<module>.<name>`); M13.7 the macro listing and polling; M13.9 the log. The
//! hook [`ExtensionState::after_command`] is complete: it hands each command to the log and the
//! recorder, whose bodies those packages write.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_plugins::reporter::ReporterCache;
use glyphcraft_plugins::{FolderReport, Kind, Plugin, Registry, sha256};
use serde::Serialize;
use serde_json::{Value, json};

use crate::extension_index::{SOURCES_SETTING, redact_lines};
use crate::log::CommandLog;
use crate::macros::{
    FolderFile, MAX_MACRO_RUN_BYTES, MAX_MACRO_RUN_STEPS, MAX_MACRO_TEXT, MAX_REFERENCED_BYTES, MAX_RESOLVED_VALUES, Macro, Recording, file_stem,
    natural_cmp,
};
use crate::text_session::{names_window_tab, without_window_tabs};

/// Most files listed from one extension folder (subfolders included).
pub const MAX_FOLDER_FILES: usize = 10_000;
/// Deepest subfolder of the Macros folder shown as a submenu (`script.menu.subfolders`).
pub const MAX_MACRO_FOLDER_DEPTH: usize = 8;
/// How often the desktop app polls the extension folders while it has focus, in milliseconds.
pub const FOLDER_POLL_MS: u64 = 5_000;
/// The extension of module files.
pub const MODULE_EXTENSION: &str = "wasm";
/// The Modules folder's name in the per-user data folder (`plugin.pluginsFolder`).
pub const MODULES_FOLDER: &str = "Modules";
/// The Macros folder's name beside it.
pub const MACROS_FOLDER: &str = "Macros";
/// Where removed extensions go, beside the two folders, so a removal can be taken back by hand.
pub const REMOVED_FOLDER: &str = "Removed";
/// The file in the Modules folder that keeps the switch per module file (a hidden file, so
/// folder listings skip it).
pub const SWITCHES_FILE: &str = ".switches.json";
/// The file in the Macros folder that keeps what extension indexes installed there (hidden, so
/// folder listings skip it).
pub const MACRO_INSTALLS_FILE: &str = ".installed.json";
/// Most bytes of module files read from the Modules folder in one sync.
pub const MAX_MODULES_FOLDER_BYTES: u64 = 512 << 20;
/// Largest switches file read.
const MAX_SWITCHES_BYTES: u64 = 1 << 20;
/// Largest [`MACRO_INSTALLS_FILE`] read.
const MAX_MACRO_INSTALLS_BYTES: u64 = 4 << 20;
/// Longest version kept per installed macro, in characters.
const MAX_MACRO_VERSION_CHARS: usize = crate::extension_index::MAX_INDEX_STRING;
/// Longest error kept per module for `plugin.info`, in characters.
const MAX_MODULE_ERROR_CHARS: usize = 1_000;

/// One macro file in the Macros folder.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroEntry {
    /// Path relative to the Macros folder, `/`-separated (`Spacing/Tighten.fcmacro`); the folders
    /// become submenus of the Script menu.
    pub path: String,
    /// The menu label: the macro's title, or the file name without extension.
    pub title: String,
    /// The tooltip: the macro's description.
    pub description: String,
    /// Why the file could not be read; such entries are listed greyed out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One file's name, size and modification time, as the poll compares them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStamp {
    /// Path relative to the folder, `/`-separated.
    pub path: String,
    pub size: u64,
    /// Modification time in milliseconds since the Unix epoch (0 when unknown).
    pub modified_ms: i64,
}

/// A folder's file stamps at the last poll; the desktop app compares a new listing with it to
/// decide whether to re-read the folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderStamps(pub Vec<FileStamp>);

impl FolderStamps {
    /// Whether `now` differs from these stamps (a file added, removed, resized or touched).
    pub fn changed(&self, now: &FolderStamps) -> bool {
        self != now
    }
}

/// The budget a top-level macro run shares with every macro it runs, and the macros it has read,
/// so a macro run many times is read and parsed once. The outermost run resets it.
#[derive(Debug)]
pub struct MacroRun {
    /// Steps it may still execute.
    pub steps_left: usize,
    /// JSON values its resolved steps may still hold.
    pub values_left: usize,
    /// Bytes of macro files it may still read.
    pub bytes_left: usize,
    /// Bytes of step results it may still copy into later steps.
    pub result_bytes_left: usize,
    /// What is chosen, as the outermost run was told; a macro it runs works on the same.
    pub chosen: Option<Value>,
    /// The macros read so far: by the name a step gave (`name:` and the name) and by their path
    /// in the Macros folder (`folder:` and the path).
    pub loaded: HashMap<String, LoadedMacro>,
}

impl Default for MacroRun {
    fn default() -> Self {
        Self {
            steps_left: MAX_MACRO_RUN_STEPS,
            values_left: MAX_RESOLVED_VALUES,
            bytes_left: MAX_MACRO_RUN_BYTES,
            result_bytes_left: MAX_REFERENCED_BYTES,
            chosen: None,
            loaded: HashMap::new(),
        }
    }
}

/// A macro read during a run.
#[derive(Clone, Debug)]
pub struct LoadedMacro {
    /// What the self-reference check compares.
    pub key: String,
    /// Its path in the Macros folder, or its file as given.
    pub path: String,
    pub m: Arc<Macro>,
}

/// An extension index the session has read, and where from.
#[derive(Clone, Debug, Default)]
pub struct LoadedIndex {
    /// The index file's path or URL; an entry's relative `url` is a path beside a local index.
    pub source: String,
    pub index: crate::extension_index::Index,
    /// Its updates are only offered (its line starts with
    /// [`MANUAL_PREFIX`](crate::extension_index::MANUAL_PREFIX)).
    pub manual_updates: bool,
}

/// A macro an extension index installed, as its file was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroInstall {
    /// The index entry's version.
    pub version: String,
    /// SHA-256 of the file, lowercase hex. The file on disk has another once the user edits it.
    pub sha256: String,
}

/// Most reporter switches kept. Switches of modules removed since are dropped first when the list is full.
pub const MAX_SHOWN_REPORTERS: usize = 256;

/// The reporter switches the user's settings keep, at most [`MAX_SHOWN_REPORTERS`], each once. A stored value that is
/// not a list gives none. Modules not installed stay listed, so one installed later is shown again.
pub fn shown_reporters(settings: &crate::settings::UserSettings) -> Vec<String> {
    let stored = settings.reserved::<Vec<serde_json::Value>>(crate::settings::Reserved::ShownReporters).ok().flatten().unwrap_or_default();
    let mut list: Vec<String> = Vec::new();
    for id in stored.iter().filter_map(serde_json::Value::as_str) {
        if list.len() >= MAX_SHOWN_REPORTERS {
            break;
        }
        if !list.iter().any(|s| s == id) {
            list.push(id.to_string());
        }
    }
    list
}

/// What `script.rerunLast` runs again.
#[derive(Clone, Debug)]
pub enum LastRun {
    /// A macro: its path in the Macros folder or its file (`None` for one given inline), the
    /// arguments it ran with and what was chosen then (`chosen` of `script.run`).
    Macro { path: Option<String>, m: Box<Macro>, args: Value, chosen: Option<Value> },
    /// A script module: the parameters `script.run` took.
    Module(Value),
}

/// Everything about extensions a session keeps.
#[derive(Debug, Default)]
pub struct ExtensionState {
    /// The installed modules.
    pub registry: Registry,
    /// The macros found in the Macros folder, in menu order (`script.menu.mirrorsFolder`).
    pub macros: Vec<MacroEntry>,
    /// Bumped whenever `macros` changes; menus compare it with the registry's revision.
    pub macros_revision: u64,
    /// The macro or script module run last, for `script.rerunLast`.
    pub last_run: Option<LastRun>,
    /// The macro being recorded (`script.recordMacro`).
    pub recording: Option<Recording>,
    /// What to tell the person about a command that was not recorded, until the host takes it.
    left_out: Option<String>,
    /// What the person has chosen now, as `chosen` of `script.run` takes it. The host keeps it up to date while a macro
    /// is recorded, so that a target that is the choice is recorded as such; `None` records names.
    pub choice: Option<Value>,
    /// The macros of the Macros folder that could be read, by their path in `macros`.
    pub macro_files: BTreeMap<String, Macro>,
    /// SHA-256 of each macro file of `macro_files` read from the folder or installed, lowercase
    /// hex, by path. A macro saved from the app has none until the folder is read again.
    pub macro_sums: BTreeMap<String, String>,
    /// What extension indexes installed, by path in the Macros folder. Kept in
    /// [`MACRO_INSTALLS_FILE`].
    pub macro_installs: BTreeMap<String, MacroInstall>,
    /// Each title of `macros` that can run, with the path of the first such macro in menu order.
    macro_titles: BTreeMap<String, String>,
    /// The macros running now, outermost first: their folder path or file (empty for one given
    /// inline). `script.run` refuses a macro already on it, and more than
    /// [`MAX_MACRO_NESTING`](crate::macros::MAX_MACRO_NESTING) of them.
    pub running_macros: Vec<String>,
    /// What the running top-level macro may still do, and the macros it has read.
    pub macro_run: MacroRun,
    /// JSON values the running macros, scripts and batches keep as results of their steps
    /// ([`MAX_RESULT_VALUES`](crate::macros::MAX_RESULT_VALUES)).
    pub results_held: usize,
    /// Modules are listed but none runs (`app.launchWithoutPlugins`).
    pub safe_mode: bool,
    /// The Modules folder; `None` in the web app and in headless sessions without one.
    pub modules_dir: Option<PathBuf>,
    /// The Macros folder.
    pub macros_dir: Option<PathBuf>,
    /// The two folders' stamps at the last poll.
    pub modules_stamps: FolderStamps,
    pub macros_stamps: FolderStamps,
    /// The user's switch per module file name in the Modules folder: on, or off. A file not
    /// listed has not been seen yet, so its module is listed as new and off
    /// (`plugin.noManualMove`). Kept in [`SWITCHES_FILE`].
    pub module_switches: BTreeMap<String, bool>,
    /// The files of the Modules folder that failed to load at the last sync, with the reason.
    pub module_failures: Vec<(String, String)>,
    /// The last error of each module (a failed run or a refused output), by module id.
    pub module_errors: BTreeMap<String, String>,
    /// When the app started, in seconds since the Unix epoch (`app.info`); `None` when the
    /// shell did not say.
    pub started_at: Option<i64>,
    /// The extension indexes the session knows, first listed first: for an id in several, the
    /// first wins (`pluginManager.list`, `pluginManager.install`). The shell fills it from the
    /// user's list of indexes (M13.10).
    pub indexes: Vec<LoadedIndex>,
    /// What the shell's other surfaces are doing, by name (`control`, `mcp`), in a few words
    /// (`listening on 127.0.0.1:7985`), for `app.info`.
    pub surfaces: BTreeMap<String, String>,
    /// The commands run and module log lines.
    pub log: CommandLog,
    /// Where module lines and macro step results also go while [`crate::log::CONSOLE_SETTING`] is on.
    pub console: crate::log::Console,
    /// Reporter drawings.
    pub reporter_cache: ReporterCache,
}

/// A top-level command that ran, for [`ExtensionState::after_command`].
pub(crate) struct Ran<'a> {
    pub(crate) command: &'a str,
    pub(crate) params: &'a Value,
    /// The open documents, for the names of those that an earlier run was given.
    pub(crate) docs: &'a [crate::DocState],
    /// Its parameters with `$chosen` for what was chosen as it ran (`cmd::macro_chosen::mark`).
    pub(crate) marked: Option<Value>,
    /// It changes the font.
    pub(crate) journal: bool,
    /// It named a document or project that was not the active one as it ran, or a step of it did ([`names_another`]).
    pub(crate) elsewhere: bool,
    /// The session has a window, whose tabs have ids of their own ([`crate::text_session::WINDOW_TAB`]).
    pub(crate) window: bool,
}

impl ExtensionState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Changes whenever anything a menu lists changes (modules or macros).
    pub fn revision(&self) -> u64 {
        self.registry.revision().wrapping_mul(1_000_003).wrapping_add(self.macros_revision)
    }

    /// Whether modules may run now (not in safe mode).
    pub fn modules_run(&self) -> bool {
        !self.safe_mode
    }

    /// The hook `Session::execute` calls after every top-level command it runs (not previews):
    /// logs it, and hands a successful font-changing command (`journal`) other than undo and redo
    /// to the recording. Both get it without what means something in this session alone
    /// ([`without_session_params`]). A step without its document or project works on the active one, so a command that
    /// named another is not recorded; what to tell the person about it is returned. One on the text of a tab in the window is
    /// not recorded either, and only counted: there is one for every key.
    pub(crate) fn after_command(&mut self, run: Ran<'_>, result: &crate::Result<Value>) -> Option<String> {
        let Ran { command, params, docs, marked, journal, elsewhere, window } = run;
        let lasting = |params: &Value| crate::doc_ref::lasting(docs, "script.run", params).into_owned();
        let own = if window { without_window_tabs(params) } else { std::borrow::Cow::Borrowed(params) };
        let logged = for_log(command, own.as_ref());
        let logged = without_index_passwords(command, logged.as_ref());
        let shown = result.as_ref().map(|r| without_index_passwords(command, r));
        self.log.push_command(command, logged.as_ref(), shown.as_ref().map(|r| r.as_ref()).map_err(ToString::to_string));
        if journal
            && result.is_ok()
            && !matches!(command, "edit.undo" | "edit.redo")
            && let Some(recording) = &mut self.recording
        {
            if window && names_window_tab(params) {
                recording.left_out = recording.left_out.saturating_add(1);
                return None;
            }
            if elsewhere && crate::macros::Recording::takes(command) {
                recording.left_out = recording.left_out.saturating_add(1);
                let said = format!("`{command}` was not recorded: it was for a document or project that was not the active one");
                self.left_out = Some(said.clone());
                return Some(said);
            }
            // A re-run is recorded as the macro or module it ran, so the recording does not depend on
            // what ran last.
            if matches!(command, "script.rerunLast" | "script.repeatLastAction") {
                match &self.last_run {
                    Some(LastRun::Macro { m, args, chosen, .. }) => {
                        let mut run = serde_json::json!({ "macro": m.to_json(), "args": args });
                        // What was chosen for this run is chosen anew when the recording runs.
                        let now = marked.as_ref().and_then(|marked| marked.get("chosen")).or(chosen.as_ref());
                        if let (Some(now), Value::Object(run)) = (now, &mut run) {
                            run.insert("chosen".into(), now.clone());
                        }
                        recording.record("script.run", without_session_params("script.run", &lasting(&run)).as_ref());
                    }
                    Some(LastRun::Module(params)) => recording.record("script.run", without_session_params("script.run", &lasting(params)).as_ref()),
                    None => {}
                }
            } else {
                recording.record(command, without_session_params(command, marked.as_ref().unwrap_or(params)).as_ref());
            }
        }
        None
    }

    /// Takes what to tell the person about the last command that was not recorded.
    pub fn take_left_out(&mut self) -> Option<String> {
        self.left_out.take()
    }
}

/// The module half: the Modules folder, switches, safe mode.
impl ExtensionState {
    /// Brings the installed modules in line with the files read from the Modules folder
    /// (`(file name, bytes)`, as [`read_modules_folder`] gives them) and keeps `stamps` for the
    /// next poll. A file seen for the first time is installed off, listed as new, and its switch
    /// recorded as off, so it is no longer new at the next launch; a file that is gone
    /// uninstalls its module; a file that cannot be read or loaded is kept in
    /// [`ExtensionState::module_failures`]. In safe mode the modules are listed all the same.
    pub fn sync_modules(&mut self, files: Vec<FolderFile>, stamps: FolderStamps) -> FolderReport {
        let mut failed = Vec::new();
        let mut read = Vec::new();
        for (name, bytes) in files.into_iter().take(MAX_FOLDER_FILES) {
            match bytes {
                Ok(bytes) => read.push((name, bytes)),
                Err(e) => failed.push((name, e)),
            }
        }
        let refs: Vec<(&str, &[u8])> = read.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
        let mut report = self.registry.sync_folder(&refs, &self.module_switches);
        for id in &report.new {
            if let Some(file) = self.registry.get(id).and_then(|m| m.file.clone()) {
                self.module_switches.insert(file, false);
            }
        }
        // Switches of files that are gone are dropped with them.
        let listed: std::collections::BTreeSet<&str> =
            read.iter().map(|(name, _)| name.as_str()).chain(failed.iter().map(|(name, _)| name.as_str())).collect();
        self.module_switches.retain(|file, _| listed.contains(file.as_str()));
        for id in &report.removed {
            self.module_errors.remove(id);
        }
        failed.extend(report.failed.iter().cloned());
        report.failed = failed.clone();
        self.module_failures = failed;
        self.modules_stamps = stamps;
        self.retain_reporter_drawings();
        report
    }

    /// The module `id` if it may run now: installed, turned on, of `kind`, and the session not
    /// in safe mode. The error says which of these failed, in words for the user.
    pub fn runnable(&self, id: &str, kind: Kind) -> Result<Arc<Plugin>, String> {
        let m = self.registry.get(id).ok_or_else(|| format!("no module {id:?} is installed"))?;
        if m.plugin.kind() != kind {
            return Err(format!("module {id:?} is a {} module, not a {} module", m.plugin.kind().name(), kind.name()));
        }
        if self.safe_mode {
            return Err("extensions are off in safe mode: Help › Load Extensions turns them on for this session".into());
        }
        if !m.enabled {
            return Err(format!("module {id:?} is turned off: turn it on in the Extension Manager"));
        }
        Ok(m.plugin.clone())
    }

    /// Turns the module `id` on or off; the switch is kept for its file in the Modules folder
    /// (written by [`save_switches`]).
    pub fn set_module_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        self.registry.set_enabled(id, enabled).map_err(|e| e.to_string())?;
        if let Some(file) = self.registry.get(id).and_then(|m| m.file.clone()) {
            self.module_switches.insert(file, enabled);
        }
        Ok(())
    }

    /// Uninstalls the module `id`: it leaves the registry, its switch, its last error and its
    /// cached drawings. Returns the file it came from; moving that file out of the Modules
    /// folder is the caller's ([`move_out_of_folder`]). `None` when no such module is installed.
    pub fn forget_module(&mut self, id: &str) -> Option<Option<String>> {
        let file = self.registry.get(id)?.file.clone();
        self.registry.remove(id);
        if let Some(file) = &file {
            self.module_switches.remove(file);
        }
        self.module_errors.remove(id);
        self.retain_reporter_drawings();
        Some(file)
    }

    /// Drops a file of the Modules folder that could not be loaded from
    /// [`ExtensionState::module_failures`], with its switch, as removing it does.
    pub fn forget_failed_module(&mut self, file: &str) {
        self.module_failures.retain(|(name, _)| name != file);
        self.module_switches.remove(file);
    }

    /// Keeps `error` as the last error of the module `id` (cut to a readable length).
    pub fn note_module_error(&mut self, id: &str, error: &str) {
        self.module_errors.insert(id.to_string(), error.chars().take(MAX_MODULE_ERROR_CHARS).collect());
    }

    /// Leaves safe mode: the modules that are turned on run again (`app.loadExtensions`).
    pub fn leave_safe_mode(&mut self) {
        self.safe_mode = false;
    }

    /// Drops reporter drawings of modules that are no longer installed.
    fn retain_reporter_drawings(&self) {
        let serials: Vec<u64> = self.registry.list().iter().map(|m| m.plugin.serial()).collect();
        self.reporter_cache.retain_modules(&serials);
    }

    /// The installed modules as `app.info` and `pluginManager.list` describe them.
    pub fn modules_json(&self) -> Vec<Value> {
        self.registry
            .list()
            .iter()
            .map(|m| {
                let man = m.plugin.manifest();
                json!({
                    "id": man.id, "name": man.name, "kind": man.kind.name(), "version": man.version, "author": man.author,
                    "enabled": m.enabled, "new": m.new, "file": m.file, "size": m.plugin.size(), "sha256": m.sha256,
                })
            })
            .collect()
    }
}

/// Whether `name` is a module file (`.wasm`, any case).
pub fn is_module_file(name: &str) -> bool {
    Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(MODULE_EXTENSION))
}

/// The stamps of the module files directly in `dir` (the Modules folder has no subfolders), at
/// most [`MAX_FOLDER_FILES`], sorted by name. Hidden files and other files are skipped; a missing
/// folder has none.
pub fn stamp_modules_folder(dir: &Path) -> FolderStamps {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return FolderStamps(out) };
    for (seen, entry) in entries.flatten().enumerate() {
        if seen >= crate::macros::MAX_FOLDER_ENTRIES || out.len() >= MAX_FOLDER_FILES {
            break;
        }
        let Ok(name) = entry.file_name().into_string() else { continue };
        if name.starts_with('.') || !is_module_file(&name) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(entry.path()) else { continue };
        if !meta.is_file() {
            continue;
        }
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        out.push(FileStamp { path: name, size: meta.len(), modified_ms });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    FolderStamps(out)
}

/// Reads a module file, refusing one over the module size limit without reading the rest.
pub fn read_module_file(path: &Path) -> Result<Vec<u8>, String> {
    let max = glyphcraft_plugins::error::MAX_MODULE_BYTES;
    let file = crate::file_access::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    let cap = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
    file.take(cap).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() > max {
        return Err(format!("the file is larger than the module limit of {} MiB", max >> 20));
    }
    Ok(bytes)
}

/// Reads the module files directly in `dir`: their stamps and contents, at most
/// [`MAX_MODULES_FOLDER_BYTES`] in all and [`glyphcraft_plugins::error::MAX_INSTALLED`] files.
pub fn read_modules_folder(dir: &Path) -> (FolderStamps, Vec<FolderFile>) {
    let stamps = stamp_modules_folder(dir);
    let mut left = MAX_MODULES_FOLDER_BYTES;
    let files = stamps
        .0
        .iter()
        .enumerate()
        .map(|(i, stamp)| {
            let bytes = if i >= glyphcraft_plugins::error::MAX_INSTALLED {
                Err(format!("not read: at most {} modules can be installed", glyphcraft_plugins::error::MAX_INSTALLED))
            } else if stamp.size > left {
                Err(format!("not read: the Modules folder holds more than {} MiB of modules", MAX_MODULES_FOLDER_BYTES >> 20))
            } else {
                crate::file_access::unguarded(|| read_module_file(&dir.join(&stamp.path)))
                    .inspect(|b| left = left.saturating_sub(u64::try_from(b.len()).unwrap_or(u64::MAX)))
            };
            (stamp.path.clone(), bytes)
        })
        .collect();
    (stamps, files)
}

/// The switches kept in the Modules folder `dir`: `{"version": 1, "modules": {file: bool}}`. A
/// missing file has none; an unreadable one is an error and is left as it is.
pub fn read_switches(dir: &Path) -> Result<BTreeMap<String, bool>, String> {
    let path = dir.join(SWITCHES_FILE);
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut bytes = Vec::new();
    file.take(MAX_SWITCHES_BYTES.saturating_add(1)).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_SWITCHES_BYTES {
        return Err(format!("{}: larger than {} KiB", path.display(), MAX_SWITCHES_BYTES >> 10));
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let modules = value.get("modules").and_then(Value::as_object).ok_or_else(|| format!("{}: no `modules` object", path.display()))?;
    Ok(modules
        .iter()
        .filter(|(file, _)| is_module_file(file) && !file.contains(['/', '\\']))
        .filter_map(|(file, on)| on.as_bool().map(|on| (file.clone(), on)))
        .take(MAX_FOLDER_FILES)
        .collect())
}

/// Writes `switches` to the Modules folder `dir` (creating it when missing).
pub fn save_switches(dir: &Path, switches: &BTreeMap<String, bool>) -> Result<(), String> {
    make_own_folder(dir)?;
    let text = serde_json::to_string_pretty(&json!({"version": 1, "modules": switches})).map_err(|e| e.to_string())?;
    crate::file_access::unguarded(|| write_file(&dir.join(SWITCHES_FILE), text.as_bytes()))
}

/// What extension indexes installed in the Macros folder `dir`: `{"version": 1, "macros": {file:
/// {"version", "sha256"}}}`. A missing file has none; an unreadable one is an error, and stays
/// until the next install from an index writes the record again.
pub fn read_macro_installs(dir: &Path) -> Result<BTreeMap<String, MacroInstall>, String> {
    let path = dir.join(MACRO_INSTALLS_FILE);
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut bytes = Vec::new();
    file.take(MAX_MACRO_INSTALLS_BYTES.saturating_add(1)).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_MACRO_INSTALLS_BYTES {
        return Err(format!("{}: larger than {} MiB", path.display(), MAX_MACRO_INSTALLS_BYTES >> 20));
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let macros = value.get("macros").and_then(Value::as_object).ok_or_else(|| format!("{}: no `macros` object", path.display()))?;
    Ok(macros
        .iter()
        .filter_map(|(file, m)| {
            let version = m.get("version")?.as_str()?.chars().take(MAX_MACRO_VERSION_CHARS).collect();
            let sha256 = m.get("sha256")?.as_str().filter(|s| s.len() == 64)?.to_ascii_lowercase();
            Some((file.clone(), MacroInstall { version, sha256 }))
        })
        .take(MAX_FOLDER_FILES)
        .collect())
}

/// Writes `installs` to the Macros folder `dir` (creating it when missing).
pub fn save_macro_installs(dir: &Path, installs: &BTreeMap<String, MacroInstall>) -> Result<(), String> {
    make_own_folder(dir)?;
    let macros: serde_json::Map<String, Value> =
        installs.iter().map(|(file, i)| (file.clone(), json!({"version": i.version, "sha256": i.sha256}))).collect();
    let text = serde_json::to_string_pretty(&json!({"version": 1, "macros": macros})).map_err(|e| e.to_string())?;
    crate::file_access::unguarded(|| write_file(&dir.join(MACRO_INSTALLS_FILE), text.as_bytes()))
}

/// Makes one of the folders of extensions, with those above it.
pub fn make_own_folder(dir: &Path) -> Result<(), String> {
    crate::file_access::unguarded(|| glyphcraft_format::output::create_dir_all(dir)).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Writes `bytes` to `path` in one step where the platform allows it.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    let written = glyphcraft_format::write_atomic(path, bytes).map_err(|e| e.to_string());
    // The web build has no folders; a plain write keeps it compiling.
    #[cfg(target_arch = "wasm32")]
    let written = std::fs::write(path, bytes).map_err(|e| e.to_string());
    written.map_err(|e| format!("{}: {e}", path.display()))
}

/// Moves `file` (a path relative to `dir`) into the [`REMOVED_FOLDER`] beside `dir`, under a free name
/// (`name 2.wasm`, `name 3.wasm`…). Returns where it went.
pub fn move_out_of_folder(dir: &Path, file: &str) -> Result<PathBuf, String> {
    let from = dir.join(file);
    let removed = dir.parent().unwrap_or(dir).join(REMOVED_FOLDER);
    make_own_folder(&removed)?;
    // A macro in a subfolder lands directly in the Removed folder.
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    let mut to = removed.join(name);
    let mut n = 2u32;
    while to.exists() {
        if n > 10_000 {
            return Err(format!("{} holds too many copies of {file}", removed.display()));
        }
        to = removed.join(format!("{stem} {n}{ext}"));
        n += 1;
    }
    crate::file_access::unguarded(|| glyphcraft_format::output::rename(&from, &to))
        .map_err(|e| format!("cannot move {} to {}: {e}", from.display(), to.display()))?;
    if !glyphcraft_format::output::dry_run() {
        glyphcraft_format::written::record(&to);
    }
    Ok(to)
}

/// Re-reads the session's Modules folder when its files changed since the last poll; `None`
/// when nothing changed or the session has none. Switches of files seen for the first time
/// are written back to the folder.
pub fn poll_modules(ext: &mut ExtensionState) -> Option<Result<FolderReport, String>> {
    let dir = ext.modules_dir.clone()?;
    if !ext.modules_stamps.changed(&stamp_modules_folder(&dir)) {
        return None;
    }
    let (stamps, files) = read_modules_folder(&dir);
    let switches = ext.module_switches.clone();
    let report = ext.sync_modules(files, stamps);
    if ext.module_switches != switches
        && let Err(e) = save_switches(&dir, &ext.module_switches)
    {
        return Some(Err(e));
    }
    Some(Ok(report))
}

/// Sets the session's extension folders inside the per-user data folder `data_dir`
/// ([`MODULES_FOLDER`], [`MACROS_FOLDER`]) and reads the module switches and the record of
/// installed macros; `safe_mode` keeps every module from running. The folders are read by the
/// first [`poll_folders`]. Returns the
/// problems found, one line each.
pub fn open_folders(ext: &mut ExtensionState, data_dir: Option<&Path>, safe_mode: bool) -> Vec<String> {
    ext.safe_mode = safe_mode;
    ext.modules_dir = data_dir.map(|d| d.join(MODULES_FOLDER));
    ext.macros_dir = data_dir.map(|d| d.join(MACROS_FOLDER));
    let mut problems = Vec::new();
    if let Some(dir) = &ext.modules_dir {
        match read_switches(dir) {
            Ok(switches) => ext.module_switches = switches,
            Err(e) => problems.push(format!("module switches: {e}")),
        }
    }
    if let Some(dir) = &ext.macros_dir {
        match read_macro_installs(dir) {
            Ok(installs) => ext.macro_installs = installs,
            Err(e) => problems.push(format!("installed macros: {e}")),
        }
    }
    problems
}

/// Polls both extension folders (the desktop app calls it on focus and every
/// [`FOLDER_POLL_MS`]); returns what the user should hear about: files that failed to load and
/// switches that could not be saved, one line each.
pub fn poll_folders(ext: &mut ExtensionState) -> Vec<String> {
    let mut problems = Vec::new();
    crate::macros::poll(ext);
    match poll_modules(ext) {
        Some(Ok(report)) => {
            for (file, e) in &report.failed {
                problems.push(format!("module {file}: {e}"));
            }
            for id in &report.new {
                problems.push(format!("new module {id} found in the Modules folder: it stays off until you turn it on"));
            }
        }
        Some(Err(e)) => problems.push(format!("module switches: {e}")),
        None => {}
    }
    problems
}

/// Parameters with what the host read for one call, which may hold credentials: left out of the log and of recorded
/// macros, which can be copied and run again in another session.
const SESSION_PARAMS: &[(&str, &str)] = &[("pluginManager.reloadIndexes", "fetched"), ("pluginManager.reloadIndexes", "indexes")];

/// Parameters too long for the log. A recorded macro keeps them: it can't run without them.
const LONG_PARAMS: &[(&str, &str)] = &[("pluginManager.install", "dataBase64")];

/// Parameters that hold the location of an index, which may have a user name and password: logged without them.
const INDEX_PARAMS: &[(&str, &str)] = &[("pluginManager.install", "index")];

/// Parameters that list open documents or projects by the ids this session gave them. In other lists of documents
/// (`compareFamily.report`) a number is a position, which means the same in another session.
const ID_LISTS: &[(&str, &str)] = &[("app.closePlan", "documents"), ("app.closePlan", "projects"), ("file.close", "discard")];

/// Whether the parameter `key` of `command` with this `value` names open documents or projects by the ids this session
/// gave them: a number in `document` or `project`, which every command reads as an id, or in one of the [`ID_LISTS`]. A
/// title, a path, a position and `true` mean the same in another session and stay.
fn names_session_ids(command: &str, key: &str, value: &Value) -> bool {
    match key {
        "document" | "project" => value.is_number(),
        _ => ID_LISTS.contains(&(command, key)) && value.as_array().is_some_and(|ids| ids.iter().any(Value::is_number)),
    }
}

/// Whether `params` name a document or project to work on by its id, and not the active `document` or `project`. The
/// steps of a batch or macro are commands of their own, asked about as each one runs.
pub(crate) fn names_another(command: &str, params: &Value, document: Option<u64>, project: Option<u64>) -> bool {
    let other = |key: &str, active: Option<u64>| {
        params.get(key).is_some_and(|value| names_session_ids(command, key, value) && (active.is_none() || value.as_u64() != active))
    };
    other("document", document) || other("project", project)
}

/// Where `params` of `command` hold the steps it runs or keeps, as the keys that lead there. An action set is given as its
/// steps or as a macro.
pub(crate) fn steps_at(command: &str, params: &Value) -> &'static [&'static str] {
    match command {
        "command.batch" | "script.saveActionSet" => &["steps"],
        "script.run" => &["macro", "steps"],
        "script.runActionSet" if params.get("set").is_some_and(Value::is_array) => &["set"],
        "script.runActionSet" => &["set", "steps"],
        _ => &[],
    }
}

/// The steps in `params` of `command` ([`steps_at`]) with the parameters each has without its session's, when that
/// changes one.
fn steps_without_session_params(command: &str, params: &Value, log: bool, depth: u32) -> Option<Value> {
    let path = steps_at(command, params);
    if path.is_empty() {
        return None;
    }
    let steps = path.iter().try_fold(params, |at, key| at.get(*key))?.as_array()?;
    let mut changed = false;
    let kept = steps.iter().map(|step| {
        let (Some(command), Some(given)) = (step.get("command").and_then(Value::as_str), step.get("params")) else { return step.clone() };
        let std::borrow::Cow::Owned(clean) = without_params(command, given, log, depth) else { return step.clone() };
        changed = true;
        let mut step = step.clone();
        if let Some(map) = step.as_object_mut() {
            map.insert("params".into(), clean);
        }
        step
    });
    let kept: Vec<Value> = kept.collect();
    changed.then_some(Value::Array(kept))
}

/// Takes the ids of this session ([`names_session_ids`]) out of `steps` that are kept in a file, also out of the batches
/// and macros among them: they run on the font and project that are active then. A step for another document or project
/// than the active ones is an error, which names the step. In macro text ([`crate::doc_ref::lasting`] takes the ids out of
/// it) the steps are only looked at.
pub(crate) fn settle_steps(steps: &mut [Value], document: Option<u64>, project: Option<u64>, depth: u32) -> std::result::Result<(), String> {
    for (i, step) in steps.iter_mut().enumerate() {
        let Some(command) = step.get("command").and_then(Value::as_str).map(str::to_string) else { continue };
        let Some(params) = step.get_mut("params") else { continue };
        settle_params(&command, params, document, project, depth).map_err(|e| format!("step {} (`{command}`): {e}", i + 1))?;
    }
    Ok(())
}

fn settle_params(command: &str, params: &mut Value, document: Option<u64>, project: Option<u64>, depth: u32) -> std::result::Result<(), String> {
    let lists_another = ID_LISTS.iter().filter(|(c, _)| *c == command).any(|(_, key)| {
        let active = if *key == "projects" { project } else { document };
        let other = |id: &Value| id.is_number() && (active.is_none() || id.as_u64() != active);
        params.get(*key).and_then(Value::as_array).is_some_and(|ids| ids.iter().any(other))
    });
    if lists_another || names_another(command, params, document, project) {
        return Err("it is for a document or project that is not the active one, and its number means another one in another session".into());
    }
    if let Some(map) = params.as_object_mut() {
        map.retain(|key, value| !names_session_ids(command, key, value));
    }
    if depth >= crate::MAX_DEPTH {
        return Ok(());
    }
    if command == "script.runText" {
        for (i, line) in params.get("text").and_then(Value::as_str).unwrap_or_default().lines().enumerate() {
            for mut step in crate::macros::text::parse_line(line).unwrap_or_default() {
                settle_params(&step.command, &mut step.params, document, project, depth + 1).map_err(|e| format!("line {}: {e}", i + 1))?;
            }
        }
    }
    let path = steps_at(command, params);
    if path.is_empty() {
        return Ok(());
    }
    match path.iter().try_fold(params, |at, key| at.get_mut(*key)).and_then(Value::as_array_mut) {
        Some(steps) => settle_steps(steps, document, project, depth + 1),
        None => Ok(()),
    }
}

/// `params` without the ids of this session ([`names_session_ids`]), also in the steps of a batch or macro, without the
/// [`SESSION_PARAMS`] of `command` and without the passwords of its [`INDEX_PARAMS`].
pub(crate) fn without_session_params<'a>(command: &str, params: &'a Value) -> std::borrow::Cow<'a, Value> {
    without_params(command, params, false, 0)
}

/// [`without_session_params`], and without the [`LONG_PARAMS`]: as the log shows the command.
pub(crate) fn for_log<'a>(command: &str, params: &'a Value) -> std::borrow::Cow<'a, Value> {
    without_params(command, params, true, 0)
}

/// `depth`: how many batches and macros the command is a step of. They are looked through as deep as commands may run each other.
fn without_params<'a>(command: &str, params: &'a Value, log: bool, depth: u32) -> std::borrow::Cow<'a, Value> {
    let named = params.as_object().into_iter().flatten().filter(|(k, v)| names_session_ids(command, k, v)).map(|(k, _)| k.as_str());
    let long = LONG_PARAMS.iter().filter(|_| log);
    let mut keys: Vec<&str> = SESSION_PARAMS.iter().chain(long).filter(|(c, k)| *c == command && params.get(k).is_some()).map(|(_, k)| *k).collect();
    keys.extend(named);
    let steps = if depth < crate::MAX_DEPTH { steps_without_session_params(command, params, log, depth.saturating_add(1)) } else { None };
    let location = |key: &str| params.get(key).and_then(Value::as_str);
    let shown: Vec<(&str, String)> = INDEX_PARAMS
        .iter()
        .filter(|(c, _)| *c == command)
        .filter_map(|(_, k)| location(k).map(|at| (*k, crate::extension_index::redact(at))).filter(|(k, clean)| location(k) != Some(clean.as_str())))
        .collect();
    if keys.is_empty() && shown.is_empty() && steps.is_none() {
        return std::borrow::Cow::Borrowed(params);
    }
    let mut kept = params.clone();
    if let Some(steps) = steps
        && let Some(at) = steps_at(command, params).iter().try_fold(&mut kept, |at, key| at.get_mut(*key))
    {
        *at = steps;
    }
    if let Some(map) = kept.as_object_mut() {
        for k in keys {
            map.remove(k);
        }
        for (k, clean) in shown {
            map.insert(k.to_string(), json!(clean));
        }
    }
    std::borrow::Cow::Owned(kept)
}

/// A settings command's parameters or result without the user names and passwords of the index
/// list ([`SOURCES_SETTING`]), for the log.
fn without_index_passwords<'a>(command: &str, value: &'a Value) -> std::borrow::Cow<'a, Value> {
    if !matches!(command, "settings.set" | "settings.get" | "settings.schema" | "settings.exportText" | "settings.importText") {
        return std::borrow::Cow::Borrowed(value);
    }
    let hide = |v: &mut Value| {
        if let Some(text) = v.as_str() {
            *v = json!(redact_lines(text));
        }
    };
    let mut kept = value.clone();
    // `settings.set` and `settings.get {id}`; `settings.get {}`; `settings.schema`.
    if kept.get("id").and_then(Value::as_str) == Some(SOURCES_SETTING)
        && let Some(v) = kept.get_mut("value")
    {
        hide(v);
    }
    match kept.get_mut("settings") {
        Some(Value::Object(all)) => {
            if let Some(v) = all.get_mut(SOURCES_SETTING) {
                hide(v);
            }
        }
        Some(Value::Array(all)) => {
            for s in all.iter_mut().filter(|s| s.get("id").and_then(Value::as_str) == Some(SOURCES_SETTING)) {
                if let Some(v) = s.get_mut("value") {
                    hide(v);
                }
            }
        }
        _ => {}
    }
    // A whole settings text is left out rather than parsed.
    if let Some(v) = kept.get_mut("text")
        && v.as_str().is_some_and(|t| t.contains(SOURCES_SETTING) && t.contains('@'))
    {
        *v = json!("(not logged: it holds the extension index list)");
    }
    std::borrow::Cow::Owned(kept)
}

/// The macro half: the Macros folder's listing.
impl ExtensionState {
    /// Replaces the macro listing with the files read from the Macros folder (paths relative to
    /// it, `/`-separated) and keeps `stamps` for the next poll. Files that cannot be read or
    /// parsed are listed with their error. Returns whether the listing changed.
    pub fn sync_macros(&mut self, files: Vec<FolderFile>, stamps: FolderStamps) -> bool {
        let mut entries = Vec::new();
        let mut bodies = BTreeMap::new();
        let mut sums = BTreeMap::new();
        for (path, bytes) in files.into_iter().take(MAX_FOLDER_FILES) {
            if path.is_empty() || path.len() > MAX_MACRO_TEXT || bodies.contains_key(&path) || entries.iter().any(|e: &MacroEntry| e.path == path) {
                continue;
            }
            let stem = file_stem(&path).to_string();
            match bytes.and_then(|b| Macro::parse(&b).map(|m| (m, sha256::hex(&b))).map_err(|e| e.to_string())) {
                Ok((m, sum)) => {
                    sums.insert(path.clone(), sum);
                    let title = if m.title.trim().is_empty() { stem } else { m.title.trim().to_string() };
                    entries.push(MacroEntry { path: path.clone(), title, description: m.description.clone(), error: None });
                    bodies.insert(path, m);
                }
                Err(error) => entries.push(MacroEntry { path, title: stem, description: String::new(), error: Some(error) }),
            }
        }
        entries.sort_by(menu_order);
        self.macros_stamps = stamps;
        self.macro_sums = sums;
        let changed = entries != self.macros || bodies != self.macro_files;
        if changed {
            self.macros = entries;
            self.macro_files = bodies;
            self.index_titles();
            self.macros_revision = self.macros_revision.wrapping_add(1);
        }
        changed
    }

    /// Adds or replaces one macro of the Macros folder, as saving it there does; the next poll
    /// reads the folder again anyway.
    pub fn put_macro(&mut self, path: String, m: Macro) {
        let stem = file_stem(&path).to_string();
        let title = if m.title.trim().is_empty() { stem } else { m.title.trim().to_string() };
        self.macros.retain(|e| e.path != path);
        self.macros.push(MacroEntry { path: path.clone(), title, description: m.description.clone(), error: None });
        self.macros.sort_by(menu_order);
        self.macro_sums.remove(&path);
        self.macro_files.insert(path, m);
        self.index_titles();
        self.macros_revision = self.macros_revision.wrapping_add(1);
    }

    /// Drops one macro of the Macros folder from the listing, as removing its file does; the
    /// next poll reads the folder again anyway. Returns whether it was listed.
    pub fn forget_macro(&mut self, path: &str) -> bool {
        let before = self.macros.len();
        self.macros.retain(|e| e.path != path);
        self.macro_sums.remove(path);
        self.macro_installs.remove(path);
        let removed = self.macro_files.remove(path).is_some() || self.macros.len() != before;
        if removed {
            self.index_titles();
            self.macros_revision = self.macros_revision.wrapping_add(1);
        }
        removed
    }

    /// After every change of the listing. The next step of a running macro reads the macros of the folder as they are now.
    fn index_titles(&mut self) {
        self.macro_titles.clear();
        for e in self.macros.iter().filter(|e| e.error.is_none()) {
            self.macro_titles.entry(e.title.clone()).or_insert_with(|| e.path.clone());
        }
        let mut loaded = std::mem::take(&mut self.macro_run.loaded);
        let now_listed = |name: &str| name.strip_prefix("name:").is_some_and(|name| self.find_macro(name).is_some());
        let folder = self.macros_dir.as_ref().and_then(|dir| dir.canonicalize().ok());
        let in_folder = |key: &str| key.strip_prefix("file:").zip(folder.as_ref()).is_some_and(|(file, dir)| Path::new(file).starts_with(dir));
        loaded.retain(|name, m| !m.key.starts_with("folder:") && !in_folder(&m.key) && !now_listed(name));
        self.macro_run.loaded = loaded;
    }

    /// The macro file with the key `key` was written: the next step of a running macro reads it again.
    pub fn forget_loaded(&mut self, key: &str) {
        self.macro_run.loaded.retain(|_, m| m.key != key);
    }

    /// The macro of the Macros folder that `name` names: its path (`Tools/Tighten.fcmacro`), its
    /// path without the extension, or its menu title (the first in menu order).
    pub fn find_macro(&self, name: &str) -> Option<(&str, &Macro)> {
        let by_path = |p: &str| self.macro_files.get_key_value(p).map(|(k, m)| (k.as_str(), m));
        by_path(name)
            .or_else(|| by_path(&format!("{name}.{}", crate::macros::MACRO_EXTENSION)))
            .or_else(|| self.macro_titles.get(name).and_then(|path| by_path(path)))
    }
}

/// The Script menu's order: folders (submenus) before items at each level, then folder names and
/// item titles in [`natural_cmp`] order.
pub fn menu_order(a: &MacroEntry, b: &MacroEntry) -> Ordering {
    let folders = |e: &MacroEntry| -> Vec<String> {
        let mut parts: Vec<String> = e.path.split('/').map(str::to_string).collect();
        parts.pop();
        parts
    };
    let (fa, fb) = (folders(a), folders(b));
    for i in 0..=fa.len().max(fb.len()) {
        match (fa.get(i), fb.get(i)) {
            (Some(x), Some(y)) => {
                let order = natural_cmp(x, y);
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(_), None) => return Ordering::Less,
            (None, Some(_)) => return Ordering::Greater,
            (None, None) => break,
        }
    }
    natural_cmp(&a.title, &b.title).then_with(|| a.path.cmp(&b.path))
}

// ── Check modules in the audit (M13.5) ──────────────────────────────────────────────────────────
//
// `audit.run` runs every turned-on check module next to the built-in checks of its scope: on the
// layers it examines, on each source, on each compiled font, or once on the family. A module's
// findings join the result document under the check ids `check.plugin.<module id>.<finding
// name>`, with no fix; the canvas markers read them like any other result. A module that fails is
// reported once, as a check with status `error`, and is not run again in that run.

pub(crate) use module_checks::ModuleFont;
pub use module_checks::{
    MAX_MODULE_CHECK_IDS, MAX_MODULE_FINDINGS_PER_RUN, MODULE_CHECK_GROUP, MODULE_CHECK_PREFIX, MODULE_FINDING_CODE, ModuleChecks, ModuleRun,
    module_check_id, names_module_checks,
};

mod module_checks {
    use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
    use std::sync::{Arc, Mutex, OnceLock, PoisonError};

    use glyphcraft_audit::profile::{ModuleRules, Resolved};
    use glyphcraft_audit::{CheckScope, Finding as AuditFinding, Location, Severity as AuditSeverity, matches_pattern};
    use glyphcraft_model::{Font, Glyph, Layer};
    use glyphcraft_plugins::check::{Finding as ModuleFinding, Severity as ModuleSeverity, parse_findings};
    use glyphcraft_plugins::layer_json::LayerInput;
    use glyphcraft_plugins::{Kind, Plugin, Scope};
    use serde_json::{Value, json};

    use super::ExtensionState;
    use crate::module_input;

    pub use glyphcraft_audit::profile::{MODULE_CHECK_PREFIX, names_module_checks};
    /// The audit group of module checks (`groups: ["plugin"]`).
    pub const MODULE_CHECK_GROUP: &str = "plugin";
    /// The `code` of every module finding: the finding's name is already part of its check id.
    pub const MODULE_FINDING_CODE: &str = "module";
    /// Most distinct module check ids one process names. Each is kept for the life of the process,
    /// like the built-in ids, so a module that invents a new name on every run cannot grow memory
    /// without bound.
    pub const MAX_MODULE_CHECK_IDS: usize = 65_536;
    /// Most module findings one audit run keeps; the rest are counted in `summary.truncated`.
    pub const MAX_MODULE_FINDINGS_PER_RUN: usize = 100_000;

    static MODULE_CHECK_IDS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();

    /// The check id of the finding `name` of module `module`: `check.plugin.<module>.<name>`. `None`
    /// once the process has named [`MAX_MODULE_CHECK_IDS`] distinct ids.
    pub fn module_check_id(module: &str, name: &str) -> Option<&'static str> {
        let id = format!("{MODULE_CHECK_PREFIX}{module}.{name}");
        let mut ids = MODULE_CHECK_IDS.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(&known) = ids.get(id.as_str()) {
            return Some(known);
        }
        if ids.len() >= MAX_MODULE_CHECK_IDS {
            return None;
        }
        let kept: &'static str = Box::leak(id.into_boxed_str());
        ids.insert(kept);
        Some(kept)
    }

    /// One turned-on check module of a run.
    #[derive(Clone, Debug)]
    struct Module {
        plugin: Arc<Plugin>,
        /// Its parameters (the manifest's defaults) as JSON.
        params: Vec<u8>,
        /// Whether the profile has built-in checks of the module's scope, so it runs the module's
        /// checks when it says nothing about them.
        by_default: bool,
    }

    /// The check modules one audit run uses, with what narrows their checks: the run's `checks`
    /// and `exclude` patterns and the profile.
    #[derive(Clone, Debug, Default)]
    pub struct ModuleChecks {
        modules: Vec<Module>,
        include: Vec<String>,
        exclude: Vec<String>,
        rules: ModuleRules,
    }

    /// A compiled font handed to binary and family modules.
    pub(crate) struct ModuleFont<'a> {
        /// The font's index in the target's font list.
        pub font: usize,
        pub id: &'a str,
        pub bytes: &'a [u8],
        pub face: u32,
    }

    /// The `scope` value of `audit.run` that a module scope answers to.
    fn row_scope(scope: Scope) -> &'static str {
        match scope {
            Scope::Layer | Scope::Source => CheckScope::Layer.row_scope(),
            Scope::Binary => CheckScope::Binary.row_scope(),
            Scope::Family => CheckScope::Family.row_scope(),
        }
    }

    impl ModuleChecks {
        /// The turned-on check modules of `extensions` (none in safe mode) with a check that
        /// `include` and `exclude` (check ids and `prefix*` patterns, as `audit.run` takes them),
        /// `scopes` and `profile` leave in.
        pub(crate) fn select(
            extensions: &ExtensionState,
            include: &[&str],
            exclude: &[&str],
            scopes: Option<&[&str]>,
            profile: &Resolved,
        ) -> ModuleChecks {
            let mut out = ModuleChecks {
                modules: Vec::new(),
                include: include.iter().map(|s| (*s).to_string()).collect(),
                exclude: exclude.iter().map(|s| (*s).to_string()).collect(),
                rules: profile.modules.clone(),
            };
            for m in extensions.registry.list() {
                if extensions.runnable(m.plugin.id(), Kind::Check).is_err() {
                    continue;
                }
                let manifest = m.plugin.manifest();
                if scopes.is_some_and(|s| !s.contains(&row_scope(manifest.scope))) {
                    continue;
                }
                let by_default = profile.checks.iter().any(|c| c.scope.row_scope() == row_scope(manifest.scope));
                let own = format!("{MODULE_CHECK_PREFIX}{}.", manifest.id);
                let wanted = if manifest.checks.is_empty() {
                    // The names are not known before the module runs.
                    let may_match = |pat: &&str| match pat.strip_suffix('*') {
                        Some(prefix) => prefix.starts_with(&own) || own.starts_with(prefix),
                        None => pat.starts_with(&own),
                    };
                    let all_excluded = exclude.iter().any(|pat| pat.strip_suffix('*').is_some_and(|prefix| own.starts_with(prefix)));
                    // A name no profile spells out: only a pattern covering the module matches it.
                    let any_name = format!("{own}\u{0}");
                    (include.is_empty() || include.iter().any(may_match))
                        && !all_excluded
                        && (out.rules.may_add(&own) || out.rules.decide(&any_name).unwrap_or(by_default))
                } else {
                    manifest.checks.iter().any(|c| out.selects(&format!("{own}{}", c.name), by_default))
                };
                if !wanted {
                    continue;
                }
                let Ok(params) = serde_json::to_vec(&Value::Object(manifest.defaults())) else { continue };
                out.modules.push(Module { plugin: m.plugin.clone(), params, by_default });
            }
            out
        }

        /// Whether a module of the run can report the check `id`.
        pub(crate) fn may_run(&self, id: &str) -> bool {
            self.modules.iter().any(|m| {
                let manifest = m.plugin.manifest();
                let name = id.strip_prefix(MODULE_CHECK_PREFIX).and_then(|rest| rest.strip_prefix(manifest.id.as_str())?.strip_prefix('.'));
                name.is_some_and(|name| manifest.checks.is_empty() || manifest.checks.iter().any(|c| c.name == name))
            })
        }

        fn has(&self, scope: Scope) -> bool {
            self.modules.iter().any(|m| m.plugin.manifest().scope == scope)
        }

        /// Whether a module reads layers.
        pub fn reads_layers(&self) -> bool {
            self.has(Scope::Layer)
        }

        /// Whether a module reads compiled fonts, so sources must be compiled.
        pub fn reads_fonts(&self) -> bool {
            self.has(Scope::Binary) || self.has(Scope::Family)
        }

        fn selects(&self, check: &str, by_default: bool) -> bool {
            (self.include.is_empty() || self.include.iter().any(|pat| matches_pattern(check, pat)))
                && !self.exclude.iter().any(|pat| matches_pattern(check, pat))
                && self.rules.decide(check).unwrap_or(by_default)
        }

        fn of_scope<'a>(&'a self, scope: Scope, state: &'a ModuleRun) -> Vec<&'a Module> {
            self.modules.iter().filter(|m| m.plugin.manifest().scope == scope && !state.errors.contains_key(m.plugin.id())).collect()
        }

        /// Runs each layer module on `layer` of `glyph` and adds its findings to `out`.
        pub fn run_layer(&self, font: &Font, glyph: &Glyph, layer: &Layer, state: &mut ModuleRun, out: &mut Vec<AuditFinding>) {
            for m in &self.modules {
                if m.plugin.manifest().scope != Scope::Layer || state.errors.contains_key(m.plugin.id()) {
                    continue;
                }
                let input = LayerInput::of_outline(font, glyph, layer).and_then(|input| input.to_json()).map_err(|e| e.to_string());
                let found = state.call(m, input, || format!("glyph {}, layer {}", glyph.name, layer.id));
                for f in found {
                    let at = Location { glyph: glyph.name.clone(), layer: layer.id.clone(), point: f.position, ..Location::default() };
                    out.extend(self.finding(m, f, at, state));
                }
            }
        }

        /// Runs each source module on `font`.
        pub(crate) fn run_source(&self, font: &Font, state: &mut ModuleRun, out: &mut Vec<AuditFinding>) {
            if !self.has(Scope::Source) {
                return;
            }
            let input = module_input::source(font).and_then(|v| serde_json::to_vec(&v).map_err(|e| e.to_string()));
            let modules: Vec<Module> = self.of_scope(Scope::Source, state).into_iter().cloned().collect();
            for m in &modules {
                for f in state.call(m, input.clone(), || "the source".to_string()) {
                    let at = Location { glyph: f.glyph.clone().unwrap_or_default(), point: f.position, ..Location::default() };
                    out.extend(self.finding(m, f, at, state));
                }
            }
        }

        /// Runs each binary module on each of `fonts` and each family module on all of them (two
        /// at least), adding each finding with the index of its font (`usize::MAX`: the family).
        pub(crate) fn run_fonts(&self, fonts: &[ModuleFont<'_>], state: &mut ModuleRun, out: &mut Vec<(usize, AuditFinding)>) {
            let tables = |m: &Module| m.plugin.manifest().tables.clone();
            for font in fonts {
                let modules: Vec<Module> = self.of_scope(Scope::Binary, state).into_iter().cloned().collect();
                for m in &modules {
                    let input = module_input::binary(font.id, font.bytes, font.face, &tables(m), &mut module_input::Budget::default())
                        .and_then(|v| serde_json::to_vec(&v).map_err(|e| e.to_string()));
                    for f in state.call(m, input, || font.id.to_string()) {
                        let at = table_location(&f, Some(font.id));
                        out.extend(self.finding(m, f, at, state).map(|f| (font.font, f)));
                    }
                }
            }
            if fonts.len() < 2 {
                return;
            }
            let modules: Vec<Module> = self.of_scope(Scope::Family, state).into_iter().cloned().collect();
            for m in &modules {
                let mut budget = module_input::Budget::default();
                let input = fonts
                    .iter()
                    .map(|font| module_input::binary(font.id, font.bytes, font.face, &tables(m), &mut budget))
                    .collect::<std::result::Result<Vec<Value>, String>>()
                    .and_then(|list| serde_json::to_vec(&json!({"fonts": list})).map_err(|e| e.to_string()));
                for f in state.call(m, input, || "the family".to_string()) {
                    let font = match f.font {
                        None => None,
                        Some(i) => match fonts.get(i) {
                            Some(font) => Some(font),
                            None => {
                                state.errors.insert(m.plugin.id().to_string(), format!("finding `{}` names a font that was not given", f.name));
                                break;
                            }
                        },
                    };
                    let at = table_location(&f, font.map(|f| f.id));
                    out.extend(self.finding(m, f, at, state).map(|f| (font.map_or(usize::MAX, |x| x.font), f)));
                }
            }
        }

        /// The audit finding for `f` of module `m` at `location`, unless it is filtered out or
        /// past a cap.
        fn finding(&self, m: &Module, f: ModuleFinding, location: Location, state: &mut ModuleRun) -> Option<AuditFinding> {
            let module = m.plugin.id();
            let Some(check) = module_check_id(module, &f.name) else {
                state.errors.insert(module.to_string(), format!("more than {MAX_MODULE_CHECK_IDS} module check names in this session"));
                return None;
            };
            if !self.selects(check, m.by_default) {
                return None;
            }
            if state.kept >= MAX_MODULE_FINDINGS_PER_RUN {
                state.truncated = state.truncated.saturating_add(1);
                return None;
            }
            state.kept += 1;
            state.modules_of.insert(check, module.to_string());
            Some(AuditFinding {
                check,
                code: MODULE_FINDING_CODE,
                severity: match f.severity {
                    ModuleSeverity::Error => AuditSeverity::Fail,
                    ModuleSeverity::Warning => AuditSeverity::Warn,
                    ModuleSeverity::Info => AuditSeverity::Info,
                },
                message: f.message,
                location,
                data: BTreeMap::new(),
                fix: None,
            })
        }
    }

    /// Where a binary or family finding is: its table and name ID in font `font`.
    fn table_location(f: &ModuleFinding, font: Option<&str>) -> Location {
        Location { font: font.map(str::to_string), table: f.table.clone(), name_id: f.name_id, ..Location::default() }
    }

    /// What the check modules did in one audit run.
    #[derive(Clone, Debug, Default)]
    pub struct ModuleRun {
        /// The modules that ran at least once.
        ran: BTreeSet<String>,
        /// The first failure of each module that failed.
        errors: BTreeMap<String, String>,
        /// The module behind each check id reported.
        modules_of: BTreeMap<&'static str, String>,
        kept: usize,
        /// Findings dropped past [`MAX_MODULE_FINDINGS_PER_RUN`].
        pub truncated: usize,
    }

    impl ModuleRun {
        /// Runs `m` on `input` and returns its findings. A failure, or a finding the module does
        /// not list, is recorded with `what` it was reading and gives no findings.
        fn call(&mut self, m: &Module, input: std::result::Result<Vec<u8>, String>, what: impl FnOnce() -> String) -> Vec<ModuleFinding> {
            let module = m.plugin.id();
            self.ran.insert(module.to_string());
            let listed = &m.plugin.manifest().checks;
            let found = input
                .and_then(|input| m.plugin.call(&input, &m.params).and_then(|output| parse_findings(&output)).map_err(|e| e.to_string()))
                .and_then(|found| match found.iter().find(|f| !listed.is_empty() && !listed.iter().any(|c| c.name == f.name)) {
                    Some(f) => Err(format!("finding `{}` is not among the module's checks", f.name)),
                    None => Ok(found),
                });
            match found {
                Ok(found) => found,
                Err(e) => {
                    self.errors.insert(module.to_string(), format!("{}: {e}", what()));
                    Vec::new()
                }
            }
        }

        /// The result document's `checks` entries for the modules that ran: each module check id with results
        /// (`results` and the worst severity as `status`, from `results`, the counts of the listed
        /// results by check id), each module that failed (`check.plugin.<module>`, status `error`,
        /// with `message`) and, with `include_passed`, each module that ran and reported nothing
        /// (status `pass`). Returns the entries, the passes and the errors.
        pub fn entries(&self, results: &HashMap<&str, (usize, AuditSeverity)>, include_passed: bool) -> (Vec<Value>, usize, usize) {
            let mut out = Vec::new();
            let mut reported: BTreeSet<&str> = BTreeSet::new();
            for (check, module) in &self.modules_of {
                if let Some((n, worst)) = results.get(check) {
                    reported.insert(module.as_str());
                    out.push(json!({"id": check, "status": worst.as_str(), "results": n}));
                }
            }
            let (mut passed, mut errors) = (0, 0);
            for module in &self.ran {
                let id = format!("{MODULE_CHECK_PREFIX}{module}");
                if let Some(message) = self.errors.get(module) {
                    errors += 1;
                    out.push(json!({"id": id, "status": "error", "results": 0, "message": message}));
                } else if !reported.contains(module.as_str()) {
                    passed += 1;
                    if include_passed {
                        out.push(json!({"id": id, "status": "pass", "results": 0}));
                    }
                }
            }
            (out, passed, errors)
        }

        /// The source, binary and family modules of `checks` that had nothing to read, each by its
        /// `check.plugin.<module>` with the reason.
        pub fn left_out(&self, checks: &ModuleChecks) -> Vec<(String, &'static str)> {
            let mut out = Vec::new();
            for m in &checks.modules {
                let reason = match m.plugin.manifest().scope {
                    Scope::Layer => continue,
                    Scope::Source => "the target holds no source",
                    Scope::Binary => "there is no compiled font to read",
                    Scope::Family => "a family check needs at least two compiled fonts",
                };
                if !self.ran.contains(m.plugin.id()) {
                    out.push((format!("{MODULE_CHECK_PREFIX}{}", m.plugin.id()), reason));
                }
            }
            out
        }
    }
}

// ── the filter modules in force on this thread ───────────────────────────────────────────────────────────────────────

/// One installed filter module as the export filter step sees it.
pub(crate) struct ModuleEntry {
    pub(crate) plugin: Arc<Plugin>,
    /// What [`ExtensionState::runnable`] said when the scope was entered: why it cannot run
    /// (turned off, safe mode), if it cannot.
    pub(crate) runnable: std::result::Result<(), String>,
}

/// The filter modules of the session whose command runs on this thread.
pub(crate) struct ModuleSet {
    pub(crate) filters: Vec<ModuleEntry>,
}

/// Which filter modules a build could run ([`ModuleScope::stamp`]).
pub(crate) type ModuleStamp = Vec<(u64, bool)>;

thread_local! {
    /// The modules in force on this thread ([`ModuleScope`]).
    static MODULES: RefCell<Option<Arc<ModuleSet>>> = const { RefCell::new(None) };
}

/// Makes a session's filter modules visible to the export filter step (`export_steps`) while one command (or one
/// step of a command) runs, and puts back what it replaced when dropped (also when the command panics).
/// Export builds run deep inside commands that have no other way to the session's
/// `ExtensionState`; the sessions the steps open for built-in filters enter their own, empty,
/// scope and restore this one.
pub(crate) struct ModuleScope(Option<Arc<ModuleSet>>);

impl ModuleScope {
    /// Enters the filter modules of `ext`; none when it has none.
    pub(crate) fn enter(ext: &ExtensionState) -> ModuleScope {
        Self::enter_set(Self::modules_of(ext))
    }

    /// Enters `set`, for work that another thread does for a session.
    pub(crate) fn enter_set(set: Option<Arc<ModuleSet>>) -> ModuleScope {
        ModuleScope(MODULES.with(|m| m.replace(set)))
    }

    /// The filter modules of `ext`; `None` when it has none.
    pub(crate) fn modules_of(ext: &ExtensionState) -> Option<Arc<ModuleSet>> {
        let filters: Vec<ModuleEntry> = ext
            .registry
            .list()
            .iter()
            .filter(|m| m.plugin.kind() == Kind::Filter)
            .map(|m| ModuleEntry { plugin: Arc::clone(&m.plugin), runnable: ext.runnable(m.plugin.id(), Kind::Filter).map(|_| ()) })
            .collect();
        (!filters.is_empty()).then(|| Arc::new(ModuleSet { filters }))
    }

    /// The modules in force on this thread.
    pub(crate) fn current() -> Option<Arc<ModuleSet>> {
        MODULES.with(|m| m.borrow().clone())
    }

    /// The modules in force on this thread, each as its load number and whether it can run: a font
    /// kept from an earlier build stands only while these stay the same.
    pub(crate) fn stamp() -> ModuleStamp {
        Self::current().map(|set| set.filters.iter().map(|m| (m.plugin.serial(), m.runnable.is_ok())).collect()).unwrap_or_default()
    }
}

impl Drop for ModuleScope {
    fn drop(&mut self) {
        let previous = self.0.take();
        MODULES.with(|m| *m.borrow_mut() = previous);
    }
}
