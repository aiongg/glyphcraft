//! Part of `cmd::power_guides`: what more than one area uses of it.

use std::collections::HashSet;

use glyphcraft_model::Shape;
use serde_json::Value;

use super::*;
use crate::params::{MAX_TARGETS, Params, kind};

/// A list of `[shape, node]` pairs, repeats dropped.
pub fn node_list(p: &Params, key: &str) -> Result<Option<Vec<(usize, usize)>>> {
    let Some(list) = p.opt_array(key)? else { return Ok(None) };
    if list.len() > MAX_TARGETS {
        return Err(p.bad(format!("`{key}` holds {} entries; at most {MAX_TARGETS} are allowed", list.len())));
    }
    let index = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
    let mut out = Vec::with_capacity(list.len());
    let mut seen = HashSet::with_capacity(list.len());
    for v in list {
        let pair = match v.as_array().map(Vec::as_slice) {
            Some([s, n]) => index(s).zip(index(n)),
            _ => None,
        };
        let pair = pair.ok_or_else(|| p.bad(format!("`{key}` must hold [shape, node] pairs, found {}", kind(v))))?;
        if seen.insert(pair) {
            out.push(pair);
        }
    }
    Ok(Some(out))
}
