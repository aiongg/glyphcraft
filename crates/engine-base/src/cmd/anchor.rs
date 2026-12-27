//! Part of `cmd::anchor`: what more than one area uses of it.

use glyphcraft_model::{Font, Shape};
use serde_json::Value;

use super::*;
use crate::params::Params;

/// The `amend` parameter: `None` without it (or `false`); `Some(None)` for `true`; `Some(Some(revision))` for a
/// revision the document must still have.
pub fn amend_param(p: &Params) -> Result<Option<Option<u64>>> {
    match p.get("amend") {
        None | Some(Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(None)),
        Some(Value::Number(n)) => n.as_u64().map(|r| Some(Some(r))).ok_or_else(|| p.bad("`amend` must be true, false or a revision number")),
        Some(_) => Err(p.bad("`amend` must be true, false or a revision number")),
    }
}

/// Whether a change can join the newest undo step: that step is labelled `label`, nothing was undone after it, the
/// document still has `revision` when one is given, the document was not saved since the step (its saved state would
/// leave the history), and `made` says the font before the step lacks the object.
pub fn made_by_newest_add(s: &Session, label: &str, revision: Option<u64>, made: impl FnOnce(&Font) -> bool) -> bool {
    let Some((newest, before, now)) = s.newest_undo_step() else { return false };
    newest == label && revision.is_none_or(|r| r == now) && s.active().is_some_and(crate::DocState::modified) && made(before)
}
