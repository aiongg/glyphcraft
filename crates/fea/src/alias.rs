//! Production names in the code (`fea.glyphNameDevelopment`): fea-rs knows each glyph by one
//! name, so a glyph name no glyph has but that is a glyph's production name is replaced by that
//! glyph's own name. The parse tree says which words are glyph names, so a lookup or a tag that
//! happens to spell a production name is left alone.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::PathBuf;

use fea_rs::{GlyphMap, Kind};

use crate::lift::{next_token, word};
use crate::resolve::{Loaded, MapResolver, parent};
use crate::run::Remap;
use crate::{GlyphOrder, Limits};

/// The replacements in one file, in order.
pub(crate) type Rewrites = Vec<FileRewrites>;
/// A file and what replaces ranges of its text.
pub(crate) type FileRewrites = (String, Vec<(Range<usize>, String)>);

/// Whether some word of some file is a production name.
fn any_alias(files: &Loaded, order: &GlyphOrder) -> bool {
    files.values().any(|text| {
        let mut pos = 0usize;
        while let Some(tok) = next_token(text.as_bytes(), pos) {
            pos = tok.end.max(pos + 1);
            if order.alias(word(text, tok).trim_start_matches('\\')).is_some() {
                return true;
            }
        }
        false
    })
}

/// Where the code reached from `root` names a glyph by its production name, with the text to
/// write there. Empty for code that cannot be parsed, which the compile then reports.
pub(crate) fn rewrites(root: &str, files: &Loaded, order: &GlyphOrder, limits: &Limits) -> Rewrites {
    if !any_alias(files, order) {
        return Vec::new();
    }
    let Ok(glyph_map) = GlyphMap::new(order.names().iter().map(String::as_str)) else { return Vec::new() };
    // Its messages are not used.
    let resolver = MapResolver { files: files.clone(), root_dir: parent(root).to_string(), missing: "" };
    let Ok((tree, parsed)) = fea_rs::parse::parse_root(PathBuf::from(root), Some(&glyph_map), Box::new(resolver)) else { return Vec::new() };
    if parsed.has_errors() {
        return Vec::new();
    }
    let remap = Remap::new(&tree, root, files, Vec::new(), limits.text_bytes);
    // A file included twice gives each of its places twice.
    let mut found: BTreeMap<String, BTreeMap<usize, (usize, String)>> = BTreeMap::new();
    let mut pos = 0usize;
    for token in tree.root().iter_tokens() {
        let text = token.as_str();
        let at = pos;
        pos = pos.saturating_add(text.len());
        if token.kind != Kind::GlyphName {
            continue;
        }
        let Some(own) = order.alias(text.trim_start_matches('\\')) else { continue };
        let Some((file, start)) = remap.place(at) else { continue };
        let end = start.saturating_add(text.len());
        let Some(code) = files.get(&file) else { continue };
        if code.get(start..end) != Some(text) {
            continue;
        }
        // The `\` of an escaped name is a token of its own, which stays.
        let escaped = code.get(..start).is_some_and(|before| before.ends_with('\\'));
        let with = if escaped { own.to_string() } else { crate::splice::written(own) };
        found.entry(file).or_default().insert(start, (end, with));
    }
    found.into_iter().map(|(file, edits)| (file, edits.into_iter().map(|(start, (end, with))| (start..end, with)).collect())).collect()
}
