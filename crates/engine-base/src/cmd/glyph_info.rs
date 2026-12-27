//! Part of `cmd::glyph_info`: what more than one area uses of it.

use glyphcraft_model::MAX_NAME_LEN;

use super::*;
use crate::params::Params;

/// A tag as stored: trimmed, not empty, at most [`MAX_NAME_LEN`] bytes, no comma or control
/// character.
pub fn tag(p: &Params, text: &str) -> Result<String> {
    let t = text.trim();
    if t.is_empty() {
        return Err(p.bad("a tag is empty"));
    }
    if t.len() > MAX_NAME_LEN {
        return Err(p.bad(format!("a tag is longer than {MAX_NAME_LEN} bytes")));
    }
    if t.contains(',') || t.chars().any(char::is_control) {
        return Err(p.bad(format!("the tag \"{t}\" contains a comma or a control character")));
    }
    Ok(t.to_string())
}

pub fn sorted_tags(mut tags: Vec<String>) -> Vec<String> {
    tags.sort();
    tags.dedup();
    tags
}
