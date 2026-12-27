//! Part of `cmd::edit`: what more than one area uses of it.

use serde_json::Value;

use super::*;
use crate::params::Params;

/// The position of the document whose id `document` gives, else of the active document.
pub fn doc_position(s: &Session, p: &Params) -> Result<usize> {
    let id = match p.opt_int("document", 0, i64::MAX)? {
        Some(id) => u64::try_from(id).map_err(|_| p.bad(format!("no open document has the id {id}")))?,
        None => s.doc()?.id,
    };
    s.position_of(id).ok_or_else(|| p.bad(format!("no open document has the id {id}")))
}

/// Runs `run` with the document `document` names as the active one; the one that shows stays the active document after it.
pub fn in_document(s: &mut Session, p: &Params, run: impl FnOnce(&mut Session) -> Result<Value>) -> Result<Value> {
    if p.opt_int("document", 0, i64::MAX)?.is_none() {
        return run(s);
    }
    let at = doc_position(s, p)?;
    let shown = s.active.replace(at);
    let out = run(s);
    s.active = shown;
    out
}
