//! Part of `extensions`: what no area uses of it.

pub use glyphcraft_engine_audit::extensions::*;
pub use glyphcraft_engine_automation::extensions::*;

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::Path;

use glyphcraft_plugins::FolderReport;
use serde_json::Value;

use crate::macros::FolderFile;

/// How often the desktop app polls the extension folders while it has focus, in milliseconds.
pub const FOLDER_POLL_MS: u64 = 5_000;

/// The Modules folder's name in the per-user data folder (`plugin.pluginsFolder`).
pub const MODULES_FOLDER: &str = "Modules";
/// The Macros folder's name beside it.
pub const MACROS_FOLDER: &str = "Macros";

/// Most bytes of module files read from the Modules folder in one sync.
pub const MAX_MODULES_FOLDER_BYTES: u64 = 512 << 20;
/// Largest switches file read.
const MAX_SWITCHES_BYTES: u64 = 1 << 20;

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
