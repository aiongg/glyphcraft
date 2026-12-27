//! Part of `events`: what no area uses of it.

pub use glyphcraft_engine_base::events::*;

use serde_json::Value;

use crate::{EngineError, Result};

/// The `since` of an `events.list` request: absent or null for 0 (everything the ring holds), else a whole number.
pub fn since_param(params: &Value) -> Result<u64> {
    let bad = |why: &str| EngineError::BadParams { command: "events.list".into(), message: why.into() };
    let since = match params {
        Value::Null => None,
        Value::Object(map) => map.get("since"),
        _ => return Err(bad("the parameters must be a JSON object")),
    };
    match since {
        None | Some(Value::Null) => Ok(0),
        Some(v) => v.as_u64().ok_or_else(|| bad("`since` is a sequence number (a whole number from 0)")),
    }
}

/// Most kinds one `events.list` request may name.
pub const MAX_QUERY_KINDS: usize = 32;

/// The parameters of an `events.list` request: `{since?, kinds?: [kind], document?: id, limit?: 1..1000}`.
pub fn list_query(params: &Value) -> Result<ListQuery> {
    let bad = |why: String| EngineError::BadParams { command: "events.list".into(), message: why };
    let since = since_param(params)?;
    let Value::Object(map) = params else { return Ok(ListQuery::since(since)) };
    let kinds = match map.get("kinds") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) if list.len() <= MAX_QUERY_KINDS => list
            .iter()
            .map(|k| k.as_str().map(|k| clip(k).to_string()).ok_or_else(|| bad("`kinds` is a list of event kinds (texts)".into())))
            .collect::<Result<Vec<_>>>()?,
        Some(Value::Array(_)) => return Err(bad(format!("`kinds` names at most {MAX_QUERY_KINDS} kinds"))),
        Some(_) => return Err(bad("`kinds` is a list of event kinds (texts)".into())),
    };
    let document = match map.get("document") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().ok_or_else(|| bad("`document` is a document id (a whole number)".into()))?),
    };
    let limit = match map.get("limit") {
        None | Some(Value::Null) => EVENT_RING,
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (1..=EVENT_RING).contains(n))
            .ok_or_else(|| bad(format!("`limit` is a whole number from 1 to {EVENT_RING}")))?,
    };
    Ok(ListQuery { since, kinds, document, limit })
}
