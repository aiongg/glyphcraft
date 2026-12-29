//! Part of `cmd::file_io`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::file_io::*;

use std::collections::HashSet;
use std::path::Path;

use glyphcraft_format::output;

use crate::{EngineError, Result};

/// Notes `out` among the outputs of a command that names a file after each of its `what`. The
/// reason to refuse it when another of them goes to the same file ([`same_file_key`]).
pub fn claim_output(claimed: &mut HashSet<String>, out: &Path, what: &str) -> std::result::Result<(), String> {
    if claimed.insert(same_file_key(&resolved(out))) {
        return Ok(());
    }
    Err(format!("two {what} would both be written to {} (names that differ only in upper and lower case count as one file)", out.display()))
}

/// Most files one staged folder holds.
#[cfg(not(target_arch = "wasm32"))]
const MAX_FOLDER_FILES: usize = crate::io::MAX_PACKAGE_FILES;

/// Writes `files` (paths relative to the folder, `/`-separated) into a new temporary folder
/// beside `out` (beside the folder it links to, for a link). An existing `out` must be a folder
/// that `is_replaceable` accepts. Both the folder replaced and the temporary must pass the write
/// check before anything is created.
#[cfg(not(target_arch = "wasm32"))]
pub fn stage_folder(
    out: &Path,
    files: &std::collections::BTreeMap<String, Vec<u8>>,
    n: usize,
    is_replaceable: impl Fn(&Path) -> bool,
) -> Result<Staged> {
    let io = |path: &Path, e: std::io::Error| EngineError::Io(format!("cannot write {}: {e}", path.display()));
    let target = if out.is_symlink() { std::fs::canonicalize(out).map_err(|e| io(out, e))? } else { out.to_path_buf() };
    if output::exists(&target) && !(crate::io::is_folder(&target) && is_replaceable(&target)) {
        return Err(EngineError::Io(format!("cannot write {}: something that is not a UFO has that name", target.display())));
    }
    if files.len() > MAX_FOLDER_FILES {
        return Err(EngineError::Io(format!("cannot write {}: more than {MAX_FOLDER_FILES} files", target.display())));
    }
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "instance".into());
    let temp = target.with_file_name(format!(".{name}.{}-{n}.tmp", std::process::id()));
    check_write(&target)?;
    check_write(&temp)?;
    if output::diverted(&target) {
        output::plan_folder(&target, files)?;
        return Ok(Staged { temp, target, folder: true });
    }
    std::fs::create_dir(&temp).map_err(|e| io(&temp, e))?;
    let staged = Staged { temp, target, folder: true };
    let written = write_tree(&staged.temp, &staged.target, files);
    match written {
        Ok(()) => Ok(staged),
        Err(e) => {
            discard(std::slice::from_ref(&staged));
            Err(e)
        }
    }
}

/// Writes `files` under `root`, a new folder that stands in for `target` in messages.
#[cfg(not(target_arch = "wasm32"))]
fn write_tree(root: &Path, target: &Path, files: &std::collections::BTreeMap<String, Vec<u8>>) -> Result<()> {
    let io = |path: &Path, e: std::io::Error| EngineError::Io(format!("cannot write {}: {e}", path.display()));
    for (rel, bytes) in files {
        let safe = !rel.is_empty() && !rel.starts_with('/') && !rel.contains('\\') && rel.split('/').all(|s| !s.is_empty() && s != "." && s != "..");
        if !safe {
            return Err(EngineError::Io(format!("cannot write {}: `{rel}` is not a path inside it", target.display())));
        }
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            output::create_dir_all(parent).map_err(|e| io(parent, e))?;
        }
        glyphcraft_format::includes::check(&target.join(rel), bytes).map_err(|e| io(&target.join(rel), e))?;
        std::fs::write(&path, bytes).map_err(|e| io(&path, e))?;
    }
    Ok(())
}
