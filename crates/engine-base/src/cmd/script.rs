//! Part of `cmd::script`: what more than one area uses of it.

use std::path::Path;
use std::sync::Arc;

use serde_json::Value;

use super::*;
use crate::extensions::LoadedMacro;
use crate::macros::text::{self as macro_text, ParsedText};
use crate::macros::{self, BUILT_IN_ARGS, MAX_MACRO_RUN_BYTES, MAX_MACRO_TEXT, Macro};
use crate::params::Params;

/// Reads the macro file `name`. Its bytes are taken from `left`, what a run may still read of its
/// [`MAX_MACRO_RUN_BYTES`]; once a file does not fit any more, none is read.
pub fn read_file(p: &Params, name: &str, left: Option<&mut usize>) -> Result<LoadedMacro> {
    let over = || p.bad(format!("{name}: the macro reads more than {} MiB of macro files in all", MAX_MACRO_RUN_BYTES >> 20));
    if left.as_ref().is_some_and(|left| **left == 0) {
        return Err(over());
    }
    if name.len() > MAX_MACRO_TEXT || !(macros::is_macro_file(name) || name.contains(['/', '\\'])) {
        return Err(p.bad(format!("there is no macro named {name:?} in the Macros folder")));
    }
    let path = Path::new(name);
    // `macro` is a name or a path, so no file declaration covers it.
    crate::file_access::check_read(path).map_err(|e| p.bad(e))?;
    let bytes = macros::read_macro_file(path).map_err(|e| p.bad(format!("{name}: {e}")))?;
    if let Some(left) = left {
        let rest = left.checked_sub(bytes.len());
        *left = rest.unwrap_or(0);
        if rest.is_none() {
            return Err(over());
        }
    }
    let m = Macro::parse(&bytes).map_err(|e| p.bad(format!("{name}: {e}")))?;
    Ok(LoadedMacro { key: file_key(path), path: name.to_string(), m: Arc::new(m) })
}

/// The key of the macro file `path` ([`LoadedMacro::key`]).
pub fn file_key(path: &Path) -> String {
    format!("file:{}", std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).display())
}

/// The arguments of a run: `args`, with `glyphs` and `layers` given beside it.
pub fn call_args(p: &Params) -> Result<Value> {
    let mut args = p.opt_object("args")?.cloned().unwrap_or_default();
    for key in BUILT_IN_ARGS {
        if let Some(v) = p.get(key) {
            args.insert((*key).to_string(), v.clone());
        }
    }
    Ok(Value::Object(args))
}

/// The macro text a `script.runText` or `script.parseText` call names, read with its header.
pub fn read_text(p: &Params) -> Result<(ParsedText, Macro)> {
    let text = p.str("text")?;
    let line = |key: &str| -> Result<Option<usize>> {
        match p.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => {
                v.as_u64().and_then(|n| usize::try_from(n).ok()).map(Some).ok_or_else(|| p.bad(format!("`{key}` is a line number, counted from 1")))
            }
        }
    };
    let header = match p.opt_object("header")? {
        None => Macro::default(),
        Some(h) if h.contains_key("steps") => {
            return Err(p.bad("`header` holds the macro's title, description, args and requires; the steps come from `text`"));
        }
        Some(h) => Macro::from_value(&Value::Object(h.clone()))?,
    };
    let parsed = macro_text::parse_text(text, line("first")?, line("last")?, &header).map_err(|e| p.bad(e))?;
    Ok((parsed, header))
}
