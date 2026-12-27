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

/// The file in the Macros folder that keeps what extension indexes installed there (hidden, so
/// folder listings skip it).
pub const MACRO_INSTALLS_FILE: &str = ".installed.json";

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
    /// It ran as part of a batch, which makes its undo step when it ends.
    pub(crate) in_batch: bool,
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
        let (docs, in_batch) = (run.docs, run.in_batch);
        let recorded = self.recording.as_ref().map_or(0, |r| r.steps.len());
        let left_out = self.note_command(run, result);
        if let Some(recording) = &mut self.recording {
            recording.follow(docs, recorded, in_batch);
        }
        left_out
    }

    /// The end of a batch that is no command: what a host did as one step.
    pub(crate) fn after_batch(&mut self, docs: &[crate::DocState]) {
        if let Some(recording) = &mut self.recording {
            let from = recording.batch_ended();
            recording.follow(docs, from, false);
        }
    }

    fn note_command(&mut self, run: Ran<'_>, result: &crate::Result<Value>) -> Option<String> {
        let Ran { command, params, docs, marked, journal, elsewhere, window, in_batch: _ } = run;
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

/// Parameters with what the host read for one call, which may hold credentials: left out of the log and of recorded
/// macros, which can be copied and run again in another session.
const SESSION_PARAMS: &[(&str, &str)] = &[("pluginManager.reloadIndexes", "fetched"), ("pluginManager.reloadIndexes", "indexes")];

/// Parameters too long for the log. A recorded macro keeps them: it can't run without them.
const LONG_PARAMS: &[(&str, &str)] = &[("pluginManager.install", "dataBase64")];

/// Parameters that hold the location of an index, which may have a user name and password: logged without them.
const INDEX_PARAMS: &[(&str, &str)] = &[("pluginManager.install", "index")];

/// Parameters that list open documents or projects by the ids this session gave them. In other lists of documents
/// (`compareFamily.report`) a number is a position, which means the same in another session.
pub const ID_LISTS: &[(&str, &str)] = &[("app.closePlan", "documents"), ("app.closePlan", "projects"), ("file.close", "discard")];

/// Whether the parameter `key` of `command` with this `value` names open documents or projects by the ids this session
/// gave them: a number in `document` or `project`, which every command reads as an id, or in one of the [`ID_LISTS`]. A
/// title, a path, a position and `true` mean the same in another session and stay.
pub fn names_session_ids(command: &str, key: &str, value: &Value) -> bool {
    match key {
        "document" | "project" => value.is_number(),
        _ => ID_LISTS.contains(&(command, key)) && value.as_array().is_some_and(|ids| ids.iter().any(Value::is_number)),
    }
}

/// Whether `params` name a document or project to work on by its id, and not the active `document` or `project`. The
/// steps of a batch or macro are commands of their own, asked about as each one runs.
pub fn names_another(command: &str, params: &Value, document: Option<u64>, project: Option<u64>) -> bool {
    let other = |key: &str, active: Option<u64>| {
        params.get(key).is_some_and(|value| names_session_ids(command, key, value) && (active.is_none() || value.as_u64() != active))
    };
    other("document", document) || other("project", project)
}

/// Where `params` of `command` hold the steps it runs or keeps, as the keys that lead there. An action set is given as its
/// steps or as a macro.
pub fn steps_at(command: &str, params: &Value) -> &'static [&'static str] {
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

/// `params` without the ids of this session ([`names_session_ids`]), also in the steps of a batch or macro, without the
/// [`SESSION_PARAMS`] of `command` and without the passwords of its [`INDEX_PARAMS`].
pub(crate) fn without_session_params<'a>(command: &str, params: &'a Value) -> std::borrow::Cow<'a, Value> {
    without_params(command, params, false, 0)
}

/// [`without_session_params`], and without the [`LONG_PARAMS`]: as the log shows the command.
pub fn for_log<'a>(command: &str, params: &'a Value) -> std::borrow::Cow<'a, Value> {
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

// ── the filter modules in force on this thread ───────────────────────────────────────────────────────────────────────

/// One installed filter module as the export filter step sees it.
pub struct ModuleEntry {
    pub(crate) plugin: Arc<Plugin>,
    /// What [`ExtensionState::runnable`] said when the scope was entered: why it cannot run
    /// (turned off, safe mode), if it cannot.
    pub(crate) runnable: std::result::Result<(), String>,
}

/// The filter modules of the session whose command runs on this thread.
pub struct ModuleSet {
    pub(crate) filters: Vec<ModuleEntry>,
}

/// Which filter modules a build could run ([`ModuleScope::stamp`]).
pub type ModuleStamp = Vec<(u64, bool)>;

thread_local! {
    /// The modules in force on this thread ([`ModuleScope`]).
    static MODULES: RefCell<Option<Arc<ModuleSet>>> = const { RefCell::new(None) };
}

/// Makes a session's filter modules visible to the export filter step (`export_steps`) while one command (or one
/// step of a command) runs, and puts back what it replaced when dropped (also when the command panics).
/// Export builds run deep inside commands that have no other way to the session's
/// `ExtensionState`; the sessions the steps open for built-in filters enter their own, empty,
/// scope and restore this one.
pub struct ModuleScope(pub Option<Arc<ModuleSet>>);

impl ModuleScope {
    /// Enters the filter modules of `ext`; none when it has none.
    pub(crate) fn enter(ext: &ExtensionState) -> ModuleScope {
        Self::enter_set(Self::modules_of(ext))
    }

    /// Enters `set`, for work that another thread does for a session.
    pub fn enter_set(set: Option<Arc<ModuleSet>>) -> ModuleScope {
        ModuleScope(MODULES.with(|m| m.replace(set)))
    }

    /// The filter modules of `ext`; `None` when it has none.
    pub fn modules_of(ext: &ExtensionState) -> Option<Arc<ModuleSet>> {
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
