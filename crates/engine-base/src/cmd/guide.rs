//! Part of `cmd::guide`: what more than one area uses of it.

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
