//! Part of `cmd::audit`: what more than one area uses of it.

use glyphcraft_model::{Path, Shape};

use super::*;

/// Whether `path` is a file that starts with the signature of a compiled font.
pub fn is_compiled_font(path: &std::path::Path) -> bool {
    starts_as_font(path)
}

/// Whether the file at `path` starts with the signature of a compiled font; only its first
/// bytes are read.
pub fn starts_as_font(path: &std::path::Path) -> bool {
    use std::io::Read as _;
    if let Some(bytes) = glyphcraft_format::output::held(path) {
        return bytes.get(..4).is_some_and(|head| glyphcraft_container::sniff(head).is_some());
    }
    let mut head = [0u8; 4];
    crate::file_access::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && glyphcraft_container::sniff(&head).is_some()
}
