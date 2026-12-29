//! The folders automation may read and write.
//!
//! `glyphcraft-cli mcp --automation-read-root <dir> --automation-write-root <dir>`, and the desktop
//! app's control channel started with the same flags, confine the files an agent's commands reach.
//! [`AutomationRoots`] holds the two folders, and [`confine`] or a [`Scope`] puts them in force on the
//! calling thread while it runs a request ([`glyphcraft_format::access`]). While they are in force:
//!
//! - every command's declared file parameters are checked before it runs ([`command`]): the files
//!   it reads against the read root, the files it writes against the write root, and the places
//!   it writes or reads without a parameter (the open documents' files, the open projects' files
//!   and export destinations) as well. Commands that run steps or open files no parameter names
//!   (macros, recent documents, URLs) are refused, and so is `app.recoverDocuments`, whose copies of
//!   unsaved work lie in the app's own folder and name the files they came from.
//! - whatever opens a file asks again where it opens it: [`open`], [`read`], [`read_to_string`] and
//!   [`read_dir`] here, and [`glyphcraft_format::output`] for every write. The test `opens` lists the
//!   files of the engine and the window that open files in another way, each with its reason.
//! - the files a document links to are read only inside the read root ([`check_read`]): Import
//!   Font and Import Master sources, images, glyph data files and feature includes. A link that
//!   points outside it is treated as a missing file.
//! - every answer passes through [`tell`], which leaves out the paths outside the roots, and what is kept knows for whom it
//!   was made ([`PerReader`], [`Reader`]).

pub mod command;
#[cfg(test)]
mod opens;
pub mod told;

pub use glyphcraft_format::access::{
    Access, AutomationRoots, PerReader, Reader, Scope, check_read, check_write, confine, current, is_refusal, keep_link, keeps_links, kept_link,
    may_name, open, read, read_dir, read_to_string, scope, unguarded,
};
pub use told::{ELSEWHERE, TO_THE_PERSON, as_told, may_tell, names_outside, tell, told, told_error};

use std::path::Path;
use std::sync::Arc;

/// Writes a file the person chose, whole or not at all, where the roots allow it.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    check_write(path)?;
    glyphcraft_format::write_atomic(path, bytes).map_err(|e| e.to_string())
}

/// The check for the files feature code includes: each must pass [`check_read`] against the
/// roots in force now. Without roots, only what an agent linked is checked: from the first such file on, every file
/// read must be inside its folders. `None` when nothing is checked.
pub fn include_check() -> Option<glyphcraft_fea::IncludeCheck> {
    let roots = current();
    if roots.is_none() && !keeps_links() {
        return None;
    }
    let linked = std::sync::OnceLock::new();
    Some(glyphcraft_fea::IncludeCheck(Arc::new(move |path: &Path| {
        if roots.is_none()
            && let Some(kept) = kept_link(path)
        {
            // The files it includes are the agent's too.
            let _ = linked.set(kept);
        }
        let Some(roots) = roots.as_ref().or_else(|| linked.get()) else { return Ok(()) };
        let text = path.to_str().ok_or_else(|| format!("automation path rejected: not a UTF-8 path: {}", path.display()))?;
        roots.check(text, Access::Read)
    })))
}
