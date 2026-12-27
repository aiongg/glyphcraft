//! Part of `cmd::file_picker`: what more than one area uses of it.

use std::path::Path;

use super::*;

/// The formats the save commands write (the `format` names of `file.saveAs`).
pub const SAVE_EXTENSIONS: [&str; 6] = ["glyphcraft", "glyphs", "glyphspackage", "ufo", "ufoz", "designspace"];

/// The save commands' name of the format `name`'s extension names, in any case; `None` for any
/// other extension.
pub fn format_of(name: &str) -> Option<&'static str> {
    let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    SAVE_EXTENSIONS.into_iter().find(|e| *e == extension)
}
