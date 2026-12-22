//! The memory file store: files kept in memory by [`glyphcraft_format::output`], which every
//! command that reads or writes a path consults first. In the browser the session holds `/`, so
//! every absolute path is in the store: the host puts a file there before `file.open` and takes a
//! saved or exported one back with `files.get`. In native builds the store is opt-in: only the
//! paths put here are held, and what is written to them stays in memory too.

use std::path::Path;

use base64::Engine as _;
use glyphcraft_format::output;
use serde_json::{Value, json};

use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "files.put",
            "Put File in Memory",
            [],
            None,
            "{path: string, data?: string, text?: string, asFolder?: bool} keep a file in the memory store at path, from data (base64) or text (UTF-8); exactly one of data, text and asFolder. Commands that read path read these bytes, and a write to path stays in memory. asFolder: true keeps everything written under the folder path in memory, with nothing in it yet. In the browser every absolute path is in the store already; natively only the paths put here are. One file holds at most 512 MiB, the store at most 1 GiB and 200,000 files → {path, bytes, folder}",
            always,
            put
        )
        .files(const { &[FileParam::write("path")] }),
        cmd!(query
            "files.get",
            "Get File from Memory",
            [],
            None,
            "{path: string} the bytes held at path in the memory store, as base64; refused when nothing is held there → {path, bytes, data}",
            always,
            get
        )
        .files(const { &[FileParam::read("path")] }),
        cmd!(query
            "files.list",
            "List Files in Memory",
            [],
            None,
            "{prefix?: string} the files held in the memory store at or under the folder prefix (all of them without one), in path order → {files: [{path, bytes}]}",
            always,
            list
        )
        .files(const { &[FileParam::read("prefix")] }),
        cmd!(
            "files.remove",
            "Remove File from Memory",
            [],
            None,
            "{path: string} drop the file held at path, or every file held under the folder path, from the memory store; natively a later write there goes to disk again. removed counts the files dropped → {removed}",
            always,
            remove
        )
        .files(const { &[FileParam::write("path")] }),
    ]
}

/// The path a `files.*` command names: not empty, no NUL.
fn place<'a>(p: &Params<'a>, key: &str) -> Result<&'a Path> {
    let text = p.str(key)?;
    if text.is_empty() || text.contains('\0') {
        return Err(p.bad(format!("`{key}` must be a path")));
    }
    Ok(Path::new(text))
}

/// The longest base64 text that can hold [`glyphcraft_format::MAX_BYTES`] bytes.
const MAX_BASE64: usize = glyphcraft_format::MAX_BYTES / 3 * 4 + 4;

fn put(_: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("files.put", p)?;
    let path = place(&p, "path")?;
    let folder = p.bool_or("asFolder", false)?;
    let bytes = match (p.opt_str("data")?, p.opt_str("text")?, folder) {
        (Some(data), None, false) => {
            if data.len() > MAX_BASE64 {
                return Err(p.bad(format!("`data` holds more than {} bytes", glyphcraft_format::MAX_BYTES)));
            }
            base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|e| p.bad(format!("`data` is not base64: {e}")))?
        }
        (None, Some(text), false) => text.as_bytes().to_vec(),
        (None, None, true) => {
            output::hold(path);
            return Ok(json!({ "path": path.to_string_lossy(), "bytes": 0, "folder": true }));
        }
        _ => return Err(p.bad("give exactly one of `data`, `text` and `asFolder: true`")),
    };
    if bytes.len() > glyphcraft_format::MAX_BYTES {
        return Err(glyphcraft_format::FormatError::TooLarge(bytes.len()).into());
    }
    if output::held_dir(path) {
        return Err(p.bad(format!("{} is a folder in the memory store", path.display())));
    }
    if let Some(file) = path.ancestors().skip(1).find(|a| output::held_file(a)) {
        return Err(p.bad(format!("{} is a file in the memory store, so nothing can be put under it", file.display())));
    }
    let n = bytes.len();
    output::put_held(path, bytes)?;
    Ok(json!({ "path": path.to_string_lossy(), "bytes": n, "folder": false }))
}

fn get(_: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("files.get", p)?;
    let path = place(&p, "path")?;
    let bytes = output::held(path).ok_or_else(|| p.bad(format!("nothing is held at {} in the memory store", path.display())))?;
    Ok(json!({ "path": path.to_string_lossy(), "bytes": bytes.len(), "data": base64::engine::general_purpose::STANDARD.encode(&bytes) }))
}

fn list(_: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("files.list", p)?;
    let prefix = match p.opt_str("prefix")? {
        Some(_) => Some(place(&p, "prefix")?),
        None => None,
    };
    let files: Vec<Value> = output::held_files(prefix).into_iter().map(|(path, n)| json!({ "path": path.to_string_lossy(), "bytes": n })).collect();
    Ok(json!({ "files": files }))
}

fn remove(_: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("files.remove", p)?;
    let path = place(&p, "path")?;
    let removed = output::held_files(Some(path)).len();
    output::release_under(path);
    // The browser has no disk to fall back to: every absolute path stays in the store.
    #[cfg(target_arch = "wasm32")]
    output::hold(Path::new("/"));
    Ok(json!({ "removed": removed }))
}
