//! Edit menu: undo and redo, the undo history as a query, and the command that empties it.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use glyphcraft_model::Font;

use crate::changes;
use crate::glyph_renames::GlyphRenames;
use crate::params::Params;
use crate::text_session::follow_glyphs;
use crate::undo_steps::StepChange;
use crate::{DocState, EngineError, HistoryEntry, glyph_renames};

/// Most steps one `edit.undo`, `edit.redo` or `edit.history` call takes or lists.
const MAX_STEPS: i64 = 1_000;
/// Steps `edit.history` lists when the call gives no `limit`.
const DEFAULT_HISTORY_LIMIT: usize = 100;
/// Most glyph names one `edit.history` step lists in its `changes`.
const MAX_STEP_GLYPHS: usize = 50;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "edit.undo",
            "Undo",
            ["Edit"],
            Some("Cmd+Z"),
            "{document?: id, steps?: 1..1000 = 1} → {undone: label | [labels], revision}. `document` is a document's id (`document.inspect`, events), not its position; without it the active document. `steps` undoes that many steps in one call, with one new revision; with fewer steps kept, nothing changes. `undone` is the label for one step, else the labels newest first.",
            can_undo,
            undo
        ),
        cmd!(
            "edit.redo",
            "Redo",
            ["Edit"],
            Some("Cmd+Shift+Z"),
            "{document?: id, steps?: 1..1000 = 1} → {redone: label | [labels], revision}. `document` is a document's id, not its position; without it the active document. `steps` redoes that many steps in one call, with one new revision; with fewer steps kept, nothing changes. `redone` is the label for one step, else the labels in the order they were redone.",
            can_redo,
            redo
        ),
        cmd!(query
            "edit.history",
            "Undo History",
            [],
            None,
            "{document?: id, limit?: number = 100} → {document, steps: [{label, revision, saved, changes}], redo: [{label, revision, saved, changes}], undoCount, redoCount, savedAt}. `document` is a document's id; without it the active document. `steps` lists the undo steps newest first and `redo` the redo steps next first, each at most `limit` (at most 1,000). A step's `revision` is the document's revision while that step's font was current; `saved` is true for the step that holds the font as last saved (for a document never saved: as it was created). `changes` ({areas, glyphs, glyphsTruncated?, glyphOrder?}, at most 50 glyph names) is what the step's change did: for an undo step, between its font and the next newer one; for a redo step, what redoing it changes. `savedAt`: `current` when the document is unmodified, `undo:N` or `redo:N` (N counted from 0 in listing order) for the step that holds the saved font, null when no kept step holds it.",
            has_doc,
            history
        ),
        cmd!(
            "edit.clearHistory",
            "Clear History",
            [],
            None,
            "{} drop the undo and redo steps of the active document. The font and its revision stay as they are, and the steps can't be brought back. It is no step of its own, and a batch or a macro can't hold it → {cleared: number of steps dropped}",
            can_clear,
            clear_history
        ),
        cmd!(query
            "document.changesSince",
            "Changes Since Revision",
            [],
            None,
            "{document?: id, revision: number} → {document, from, to, changes: {areas, glyphs, glyphsTruncated?, glyphOrder?} | null, reason?}. Compares the font the document had at `revision` (the current one, or one an undo or redo step keeps) with the current font, `to` being the current revision: the areas that differ and at most 1,000 glyph names. A revision the history no longer holds gives `changes: null` and a `reason`, not an error: reload everything then. `document` is a document's id; without it the active document.",
            has_doc,
            changes_since
        ),
    ]
}

/// The position of the document whose id `document` gives, else of the active document.
pub(crate) fn doc_position(s: &Session, p: &Params) -> Result<usize> {
    let id = match p.opt_int("document", 0, i64::MAX)? {
        Some(id) => u64::try_from(id).map_err(|_| p.bad(format!("no open document has the id {id}")))?,
        None => s.doc()?.id,
    };
    s.position_of(id).ok_or_else(|| p.bad(format!("no open document has the id {id}")))
}

/// Runs `run` with the document `document` names as the active one; the one that shows stays the active document after it.
pub(crate) fn in_document(s: &mut Session, p: &Params, run: impl FnOnce(&mut Session) -> Result<Value>) -> Result<Value> {
    if p.opt_int("document", 0, i64::MAX)?.is_none() {
        return run(s);
    }
    let at = doc_position(s, p)?;
    let shown = s.active.replace(at);
    let out = run(s);
    s.active = shown;
    out
}

/// How many steps `steps` asks for (1 when absent).
fn step_count(p: &Params) -> Result<usize> {
    Ok(p.opt_int("steps", 1, MAX_STEPS)?.and_then(|n| usize::try_from(n).ok()).unwrap_or(1))
}

/// The labels of the steps taken: a string for one, else an array.
fn labels_json(labels: &[Arc<str>]) -> Value {
    match labels {
        [one] => json!(&**one),
        many => json!(many.iter().map(|l| &**l).collect::<Vec<&str>>()),
    }
}

/// Takes `n` steps from the end of the undo list (or the redo list when `redoing`) and puts each
/// step's font back, moving the font it replaces to the other list. The document gets one new
/// revision for the whole call. Gives the labels of the steps, and adds the glyphs they rename to `renamed`.
fn travel(doc: &mut DocState, n: usize, redoing: bool, renamed: &mut GlyphRenames) -> Vec<Arc<str>> {
    let ufo = glyphcraft_model::is_ufo_family(doc.file_format());
    let mut labels = Vec::with_capacity(n);
    for _ in 0..n {
        let popped = if redoing { doc.history.redo.pop() } else { doc.history.undo.pop() };
        let Some(step) = popped else { break };
        let font = crate::assets::rebased(step.font, step.path.as_deref(), doc.path.as_deref(), ufo);
        let current = std::mem::replace(&mut doc.font, font);
        let renames = if redoing { step.renames.to_vec() } else { glyph_renames::reversed(&step.renames) };
        follow_glyphs(doc, &current, &renames);
        renamed.add(&renames);
        if redoing {
            doc.note_renames(&step.renames);
        } else {
            doc.undo_renames(&step.renames);
        }
        let includes = doc.includes.swap(&step.includes);
        // The step's size counts against the font that now replaces it, as when it was first recorded.
        let approx_bytes = crate::unshared_bytes(&current, &doc.font)
            .saturating_add(glyph_renames::approx_bytes(&step.renames))
            .saturating_add(crate::include_files::bytes(&includes));
        let entry = HistoryEntry {
            step: step.step,
            label: step.label.clone(),
            font: current,
            path: doc.path.clone(),
            revision: doc.revision,
            renames: step.renames,
            one_edit: step.one_edit,
            includes,
            approx_bytes,
        };
        if redoing {
            doc.history.undo.push(entry);
            doc.steps.note(StepChange::Redone(step.step));
        } else {
            doc.history.redo.push(entry);
            doc.steps.note(StepChange::Undone(step.step));
        }
        // While further steps are taken, the font put back keeps the revision it had, so the entry
        // that replaces it records that number.
        doc.revision = step.revision;
        labels.push(step.label);
    }
    doc.bump_revision();
    labels
}

/// Undo (`redoing` false) or redo `p.steps` steps of the document `p.document`.
fn step_through(s: &mut Session, p: &Value, redoing: bool) -> Result<Value> {
    let (id, key, list) = if redoing { ("edit.redo", "redone", "redo") } else { ("edit.undo", "undone", "undo") };
    let p = Params::new(id, p)?;
    let n = step_count(&p)?;
    let i = doc_position(s, &p)?;
    let doc = s.docs_mut().get_mut(i).ok_or(EngineError::NoDocument)?;
    let kept = if redoing { doc.history.redo.len() } else { doc.history.undo.len() };
    if kept == 0 {
        return Err(EngineError::Disabled(id.into(), format!("nothing to {list}")));
    }
    if kept < n {
        return Err(EngineError::Disabled(
            id.into(),
            format!("only {kept} {list} {steps} kept, not {n}", steps = glyphcraft_model::noun(kept, "step is", "steps are")),
        ));
    }
    let (id, mut renamed) = (doc.id, GlyphRenames::default());
    let labels = travel(doc, n, redoing, &mut renamed);
    let mut out = serde_json::Map::new();
    out.insert(key.into(), labels_json(&labels));
    out.insert("revision".into(), json!(doc.revision));
    s.font_changes.renamed(id, &renamed.pairs());
    Ok(Value::Object(out))
}

fn undo(s: &mut Session, p: &Value) -> Result<Value> {
    step_through(s, p, false)
}

fn redo(s: &mut Session, p: &Value) -> Result<Value> {
    step_through(s, p, true)
}

/// One listed step, with what the change between `older` and `newer` did.
fn step_json(doc: &DocState, entry: &HistoryEntry, older: &Font, newer: &Font) -> Value {
    let mut c = changes::between(older, newer);
    if c.glyphs.len() > MAX_STEP_GLYPHS {
        c.glyphs.truncate(MAX_STEP_GLYPHS);
        c.glyphs_truncated = true;
    }
    json!({
        "label": entry.label.as_ref(),
        "revision": entry.revision,
        "saved": Arc::ptr_eq(&entry.font, &doc.saved),
        "changes": c.to_json(),
    })
}

/// Where the saved font is: `current`, `undo:N`, `redo:N` (N in listing order), or null.
fn saved_at(doc: &DocState) -> Value {
    if !doc.font_modified() {
        return json!("current");
    }
    if let Some(n) = doc.history.undo.iter().rev().position(|e| Arc::ptr_eq(&e.font, &doc.saved)) {
        return json!(format!("undo:{n}"));
    }
    if let Some(n) = doc.history.redo.iter().rev().position(|e| Arc::ptr_eq(&e.font, &doc.saved)) {
        return json!(format!("redo:{n}"));
    }
    Value::Null
}

fn history(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("edit.history", p)?;
    let limit = match p.opt_int("limit", 0, i64::MAX)? {
        Some(l) => usize::try_from(l.min(MAX_STEPS)).unwrap_or(DEFAULT_HISTORY_LIMIT),
        None => DEFAULT_HISTORY_LIMIT,
    };
    let i = doc_position(s, &p)?;
    let doc = s.documents().get(i).ok_or(EngineError::NoDocument)?;
    // An undo step's change led from its font to the next newer font: the next step's, or the current one.
    let undo = &doc.history.undo;
    let steps: Vec<Value> = (0..undo.len())
        .rev()
        .take(limit)
        .filter_map(|j| {
            let e = undo.get(j)?;
            let newer = undo.get(j + 1).map_or(&doc.font, |n| &n.font);
            Some(step_json(doc, e, &e.font, newer))
        })
        .collect();
    // A redo step's change leads from the font before it (the current one for the next step) to its own.
    let mut older = &doc.font;
    let mut redo = Vec::new();
    for e in doc.history.redo.iter().rev().take(limit) {
        redo.push(step_json(doc, e, older, &e.font));
        older = &e.font;
    }
    Ok(json!({
        "document": doc.id,
        "steps": steps,
        "redo": redo,
        "undoCount": doc.history.undo.len(),
        "redoCount": doc.history.redo.len(),
        "savedAt": saved_at(doc),
    }))
}

fn can_clear(s: &Session) -> std::result::Result<(), String> {
    can_undo(s).or_else(|_| can_redo(s)).map_err(|_| "the history is empty".into())
}

fn clear_history(s: &mut Session, _: &Value) -> Result<Value> {
    // A batch counts the steps made since it began.
    if !s.batch_is_idle() {
        return Err(EngineError::Disabled("edit.clearHistory".into(), "it cannot be part of a batch".into()));
    }
    let dropped = std::mem::take(&mut s.doc_mut()?.history);
    Ok(json!({ "cleared": dropped.undo.len() + dropped.redo.len() }))
}

/// The font the document had at `revision`: the current one, or the one an undo or redo step keeps.
fn font_at(doc: &DocState, revision: u64) -> Option<&Arc<Font>> {
    if revision == doc.revision {
        return Some(&doc.font);
    }
    doc.history.undo.iter().rev().chain(&doc.history.redo).find(|e| e.revision == revision).map(|e| &e.font)
}

fn changes_since(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("document.changesSince", p)?;
    let revision = p.opt_int("revision", 0, i64::MAX)?.ok_or_else(|| p.bad("`revision` is required"))?;
    let i = doc_position(s, &p)?;
    let doc = s.documents().get(i).ok_or(EngineError::NoDocument)?;
    let then = u64::try_from(revision).ok().and_then(|r| font_at(doc, r));
    let out = match then {
        Some(then) => json!({ "document": doc.id, "from": revision, "to": doc.revision, "changes": changes::between(then, &doc.font).to_json() }),
        None => json!({
            "document": doc.id,
            "from": revision,
            "to": doc.revision,
            "changes": Value::Null,
            "reason": format!("revision {revision} is not in the history"),
        }),
    };
    Ok(out)
}
