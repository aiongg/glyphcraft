//! Part of `cmd::collection`: what more than one area uses of it.

use std::path::Path;

use glyphcraft_tables::collection::{self};

use super::*;

/// Whether the file at `path` (on disk or in the memory store) is a font collection (or a WOFF2
/// one), by its first bytes.
pub fn is_collection_file(path: &Path) -> bool {
    use std::io::Read as _;
    let is_collection = |head: &[u8]| head.starts_with(b"ttcf") || (head.starts_with(b"wOF2") && head.get(4..8) == Some(b"ttcf".as_slice()));
    if let Some(bytes) = glyphcraft_format::output::held(path) {
        return is_collection(&bytes);
    }
    // A named pipe or a device can wait for a writer forever.
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut head = Vec::new();
    let read = crate::file_access::open(path).and_then(|f| f.take(8).read_to_end(&mut head));
    read.is_ok() && is_collection(&head)
}
