//! Part of `cmd::loss_report`: what more than one area uses of it.

use serde_json::Value;

use super::*;

/// A loss that a report has and an earlier one did not, or had less of.
#[cfg(not(target_arch = "wasm32"))]
pub struct Fresh {
    pub entry: Value,
    /// The items (or files) the earlier report did not list.
    pub added: Vec<String>,
    /// How many more entries it counts.
    pub grew: u64,
}

/// The entries of the loss report `new` that name something `old` did not; `by_glyph`, also those
/// whose glyphs `old` did not list, though they are no more than before.
#[cfg(not(target_arch = "wasm32"))]
pub fn fresh(old: &[Value], new: &[Value], by_glyph: bool) -> Vec<Fresh> {
    use std::collections::HashSet;
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let key = |v: &Value| (text(v, "family"), text(v, "what"));
    let entries = |v: &Value| v.get("entries").and_then(Value::as_u64).unwrap_or(0);
    let items = |v: &Value| -> Vec<String> {
        let list = v.get("items").or_else(|| v.get("files")).and_then(Value::as_array);
        list.map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
    };
    let glyphs = |v: &Value| -> Option<Vec<String>> {
        let list = v.get("glyphs")?.as_array()?;
        // A full list may leave glyphs out, so it says nothing about those it does not have.
        (list.len() < crate::io::MAX_LOSS_GLYPHS).then(|| list.iter().filter_map(Value::as_str).map(str::to_string).collect())
    };
    let elsewhere = |was: &Value, now: &Value| -> bool {
        let (Some(was), Some(now)) = (glyphs(was), glyphs(now)) else { return false };
        let was: HashSet<String> = was.into_iter().collect();
        now.iter().any(|g| !was.contains(g))
    };
    let identity = |item: &str| glyphcraft_io_ufo::ufo::loss_line_identity(item).to_string();
    let mut out = Vec::new();
    for entry in new {
        let was = old.iter().find(|b| key(b) == key(entry));
        let had: HashSet<String> = was.map(items).unwrap_or_default().iter().map(|i| identity(i)).collect();
        let added: Vec<String> = items(entry).into_iter().filter(|i| !had.contains(&identity(i))).collect();
        let grew = entries(entry).saturating_sub(was.map(entries).unwrap_or(0));
        if !added.is_empty() || grew > 0 || (by_glyph && was.is_some_and(|was| elsewhere(was, entry))) {
            out.push(Fresh { entry: entry.clone(), added, grew });
        }
    }
    out
}
