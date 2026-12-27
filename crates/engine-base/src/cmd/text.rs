//! Part of `cmd::text`: what more than one area uses of it.

use serde_json::Value;

use super::*;
use crate::params::Params;
use crate::prelude::*;
use crate::text_session::{DEFAULT_TAB, SessionTextExt, TextSession, check_tab};

/// Whether the parameters name no tab ([`CommandSpec::showing_tab`]): [`tab`] then gives the one that shows.
pub fn no_tab(params: &Value) -> bool {
    params.get("tab").is_none_or(Value::is_null)
}

/// The tab the parameters name, a string or a whole number: when they name none, the showing Edit View tab, else
/// [`DEFAULT_TAB`].
pub fn tab(s: &Session, p: &Params) -> Result<String> {
    match p.get("tab") {
        Some(v) => tab_id(p, "tab", v),
        None => Ok(s.shown_tab(p.command())?.unwrap_or_else(|| DEFAULT_TAB.to_string())),
    }
}

/// The tab id `value`, given at parameter `key`: a string or a whole number.
pub fn tab_id(p: &Params, key: &str, value: &Value) -> Result<String> {
    let tab = match value {
        Value::String(s) => s.clone(),
        Value::Number(n) if n.as_u64().is_some() => n.to_string(),
        _ => return Err(p.bad(format!("`{key}` must be a string or a whole number"))),
    };
    check_tab(&tab).map_err(|e| p.bad(e))?;
    Ok(tab)
}

/// Runs `edit` on a copy of tab `tab`'s session (a new one when the document has none) and keeps the copy when it
/// succeeds.
pub fn edit(
    s: &mut Session,
    v: &Value,
    id: &'static str,
    edit: impl FnOnce(&Params, &glyphcraft_model::Font, &mut TextSession) -> Result<()>,
) -> Result<Value> {
    let p = Params::new(id, v)?;
    let tab = tab(s, &p)?;
    let mut session = s.text_session(&tab).cloned().unwrap_or_default();
    let font = s.font()?;
    edit(&p, font, &mut session)?;
    let reply = session.reply(font, &tab);
    s.put_text_session(&tab, session).map_err(|e| p.bad(e.to_string()))?;
    Ok(reply)
}
