//! Part of `cmd::guide`: what more than one area uses of it.

use glyphcraft_model::{Font, Guide, Master};
use serde_json::Value;

use super::*;
use crate::params::{GuideRef, GuideScope, Params};

/// One `{scope, index}` guide address.
pub fn guide_ref(p: &Params, key: &str) -> Result<GuideRef> {
    let bad = || p.bad(format!("`{key}` must be {{scope: \"local\" | \"global\", index}}"));
    let Some(Value::Object(o)) = p.get(key) else { return Err(bad()) };
    let scope = match o.get("scope").and_then(Value::as_str) {
        Some("local") => GuideScope::Local,
        Some("global") => GuideScope::Global,
        _ => return Err(bad()),
    };
    let index = o.get("index").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).ok_or_else(bad)?;
    Ok(GuideRef { scope, index })
}

/// The indexes of `master`'s global guides whose filter leaves `glyph` out. A filter that does not
/// read as a glyph predicate keeps its guide.
pub fn out_of_scope(font: &Font, data: &glyphcraft_model::glyphdata::GlyphData, glyph: &glyphcraft_model::Glyph, master: &Master) -> Vec<usize> {
    let filter = |g: &Guide| g.filter.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    if master.guides.iter().all(|g| filter(g).is_none()) {
        return Vec::new();
    }
    let Ok(env) = glyphcraft_glyphquery::Env::new(font, data, Some(&master.id)) else { return Vec::new() };
    master
        .guides
        .iter()
        .enumerate()
        .filter(|(_, g)| {
            let Some(text) = filter(g) else { return false };
            let Ok(scope) = glyphcraft_glyphquery::parse_predicate(&text) else { return false };
            !glyphcraft_glyphquery::guide_in_scope(Some(&scope), glyph, &env)
        })
        .map(|(i, _)| i)
        .collect()
}
