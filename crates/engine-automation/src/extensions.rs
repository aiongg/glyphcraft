//! Part of `extensions`: what only this area uses of it.

pub use glyphcraft_engine_base::extensions::*;

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use glyphcraft_plugins::sha256;
use serde_json::{Value, json};

/// The extension of module files.
pub const MODULE_EXTENSION: &str = "wasm";

/// Where removed extensions go, beside the two folders, so a removal can be taken back by hand.
pub const REMOVED_FOLDER: &str = "Removed";
/// The file in the Modules folder that keeps the switch per module file (a hidden file, so
/// folder listings skip it).
pub const SWITCHES_FILE: &str = ".switches.json";

/// Whether `name` is a module file (`.wasm`, any case).
pub fn is_module_file(name: &str) -> bool {
    Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(MODULE_EXTENSION))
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

/// Writes `switches` to the Modules folder `dir` (creating it when missing).
pub fn save_switches(dir: &Path, switches: &BTreeMap<String, bool>) -> Result<(), String> {
    make_own_folder(dir)?;
    let text = serde_json::to_string_pretty(&json!({"version": 1, "modules": switches})).map_err(|e| e.to_string())?;
    crate::file_access::unguarded(|| write_file(&dir.join(SWITCHES_FILE), text.as_bytes()))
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
