//! Edit menu: undo and redo, the undo history as a query, and the command that empties it.

pub use glyphcraft_engine_base::cmd::edit::*;

use std::sync::Arc;

use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::*;
use crate::changes;
use crate::cmd::edit_letter::{self, Of};
use crate::filter_steps::FilterChange;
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
            "{document?: id, steps?: 1..1000 = 1, glyph?: name, scope?: \"font\"} → {undone: label | [labels], revision, step?, entry?, filtersStay?: true (the step changed the filters kept on the computer, and they were changed elsewhere since: they stay as they are)}. `document` is a document's id (`document.inspect`, events), not its position; without it the active document. `steps` undoes that many steps in one call, with one new revision; with fewer steps kept, nothing changes. `undone` is the label for one step, else the labels newest first. With `glyph` only that glyph's steps are taken back, each as a new entry on top of the history (`step` is the number of the last one taken back, `entry` of the entry made), and what follows from the glyph follows again; a font-wide step that changed the glyph since refuses. Kerning and global guides changed while that glyph was open are its steps too. `scope: \"font\"` does the same for the steps of Font Info: the font-wide ones made with no glyph open. Without `glyph` and `scope` the newest step not taken back yet is taken whole.",
            can_undo,
            undo
        ),
        cmd!(
            "edit.redo",
            "Redo",
            ["Edit"],
            Some("Cmd+Shift+Z"),
            "{document?: id, steps?: 1..1000 = 1, glyph?: name, scope?: \"font\"} → {redone: label | [labels], revision, step?, entry?, filtersStay?: true (as for edit.undo)}. `document` is a document's id, not its position; without it the active document. `steps` redoes that many steps in one call, with one new revision; with fewer steps kept, nothing changes. `redone` is the label for one step, else the labels in the order they were redone. With `glyph` or `scope` the steps last taken back for it are done again; changes of other glyphs leave them, a new change of this one ends them. A step taken back for the whole font counts too: with `glyph`, a change of several glyphs comes back for that glyph alone, and the others stay to be done again. In another glyph than `glyph` a step comes back only when it is the one that was taken back there last.",
            can_redo,
            redo
        ),
        cmd!(query
            "edit.history",
            "Undo History",
            [],
            None,
            "{document?: id, limit?: number = 100, glyph?: name, scope?: \"font\"} → {document, next, steps: [{label, revision, saved, changes}], redo: [{label, revision, saved, changes}], undoCount, redoCount, dropped, savedAt}. `document` is a document's id; without it the active document. `dropped` is how many of the oldest steps were given up for their number or for memory. `steps` lists the undo steps newest first and `redo` the redo steps next first, each at most `limit` (at most 1,000). A step's `revision` is the document's revision while that step's font was current; `saved` is true for the step that holds the font as last saved (for a document never saved: as it was created). `changes` ({areas, glyphs, glyphsTruncated?, glyphOrder?}, at most 50 glyph names) is what the step's change did: for an undo step, between its font and the next newer one; for a redo step, what redoing it changes. `savedAt`: `current` when the document is unmodified, `undo:N` or `redo:N` (N counted from 0 in listing order) for the step that holds the saved font, null when no kept step holds it. A step of the whole font also says what it was about, where that is one thing: `about` (a glyph name) or `kerned` (the first side of a kerning pair); `byScript: true` marks a step a script or an agent made. A step taken back out of turn (`edit.undo` with `glyph`) stays listed with `takenBack: true`. `newest` is the number of the newest step of the whole font not taken back, in every form. `next` is {step, label, whole, newest} | null, the step Undo would come to; `newest` says it is the newest step of the whole font not taken back. With `glyph` or `scope`: {document, steps: [{step, label, takenBack, whole, in?, byScript?, saved?}], redo: [{step, label, in?, byScript}], next, canUndo, canRedo, blocked: {step, label} | null (the step Undo would come to, when it cannot be taken back alone), dropped}. A glyph also has the steps made while it was open that changed only glyphs it was made of then; `in` names those (a name, or a list of several), and `label` says them too. In `steps`, `in` has all glyphs the step changed; in `next` and `redo` it has those that Undo or Redo would change. `redo` is empty while the next one can't be done again.",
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

/// How many steps `steps` asks for (1 when absent).
fn step_count(p: &Params) -> Result<usize> {
    Ok(p.opt_int("steps", 1, MAX_STEPS)?.and_then(|n| usize::try_from(n).ok()).unwrap_or(1))
}

/// The labels of the steps taken: a string for one, else an array.
pub(super) fn labels_json(labels: &[Arc<str>]) -> Value {
    match labels {
        [one] => json!(&**one),
        many => json!(many.iter().map(|l| &**l).collect::<Vec<&str>>()),
    }
}

/// Takes `n` steps from the end of the undo list (or the redo list when `redoing`) and puts each
/// step's font back, moving the font it replaces to the other list. The document gets one new
/// revision for the whole call. Gives the labels of the steps, and adds the glyphs they rename to `renamed` and what they
/// change in the filters on the computer to `filters`.
pub(super) fn travel(doc: &mut DocState, n: usize, redoing: bool, renamed: &mut GlyphRenames, filters: &mut Vec<FilterChange>) -> Vec<Arc<str>> {
    let ufo = glyphcraft_model::is_ufo_family(doc.file_format());
    let mut labels = Vec::with_capacity(n);
    for _ in 0..n {
        let popped = if redoing { doc.history.redo.pop() } else { doc.history.undo.pop() };
        let Some(step) = popped else { break };
        let font = crate::assets::brought_back(step.font, step.path.as_deref(), doc.image_base().as_deref(), ufo);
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
        filters.extend(step.filters.clone());
        // The step's size counts against the font that now replaces it, as when it was first recorded.
        let approx_bytes = crate::unshared_bytes(&current, &doc.font)
            .saturating_add(glyph_renames::approx_bytes(&step.renames))
            .saturating_add(crate::include_files::bytes(&includes))
            .saturating_add(step.own.as_ref().map_or(0, |own| own.approx_bytes));
        let entry = HistoryEntry {
            step: step.step,
            label: step.label.clone(),
            direct: step.direct,
            whole: step.whole,
            takes_back: step.takes_back,
            made_in: step.made_in,
            own: step.own,
            moved_files: step.moved_files,
            font: current,
            path: doc.image_base(),
            revision: doc.revision,
            renames: step.renames,
            one_edit: step.one_edit,
            includes,
            filters: step.filters.as_ref().map(FilterChange::reversed),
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

/// Whose steps `glyph` or `scope` ask for; `None` for those of the whole history.
fn target<'a>(p: &Params<'a>) -> Result<Option<Of<'a>>> {
    match (p.opt_str("glyph")?, p.opt_str("scope")?) {
        (None, None) => Ok(None),
        (Some(glyph), None) => Ok(Some(Of::Glyph(glyph))),
        (None, Some("font")) => Ok(Some(Of::Font)),
        (None, Some(_)) => Err(p.bad("`scope` is \"font\"")),
        (Some(_), Some(_)) => Err(p.bad("give `glyph` or `scope`, not both")),
    }
}

/// Undo (`redoing` false) or redo `p.steps` steps of the document `p.document`.
fn step_through(s: &mut Session, p: &Value, redoing: bool) -> Result<Value> {
    let (id, key, list) = if redoing { ("edit.redo", "redone", "redo") } else { ("edit.undo", "undone", "undo") };
    let p = Params::new(id, p)?;
    let n = step_count(&p)?;
    let i = doc_position(s, &p)?;
    if let Some(of) = target(&p)? {
        return edit_letter::step_through(s, i, of, n, redoing);
    }
    let kept = s.documents().get(i).cloned().ok_or(EngineError::NoDocument)?;
    let apart = edit_letter::has_take_backs(&kept);
    let listed = if redoing { kept.history.redo.len() } else { kept.history.undo.len() };
    if !apart {
        if listed == 0 {
            return Err(EngineError::Disabled(id.into(), format!("nothing to {list}")));
        }
        if listed < n {
            return Err(EngineError::Disabled(
                id.into(),
                format!("only {listed} {list} {steps} kept, not {n}", steps = glyphcraft_model::noun(listed, "step is", "steps are")),
            ));
        }
    }
    let mut renamed = GlyphRenames::default();
    let mut filters = Vec::new();
    let out = if apart {
        let mut labels = Vec::with_capacity(n);
        (0..n)
            .try_for_each(|_| {
                labels.push(one_step_of_many(s, i, redoing, &mut renamed, &mut filters)?);
                Ok::<(), EngineError>(())
            })
            .map(|()| labels)
    } else {
        s.docs_mut().get_mut(i).map(|doc| travel(doc, n, redoing, &mut renamed, &mut filters)).ok_or(EngineError::NoDocument)
    };
    let labels = match out {
        Ok(labels) => labels,
        Err(e) => {
            if let Some(doc) = s.docs_mut().get_mut(i) {
                *doc = kept;
            }
            return Err(e);
        }
    };
    let mut out = serde_json::Map::new();
    out.insert(key.into(), labels_json(&labels));
    out.insert("revision".into(), json!(s.documents().get(i).map(|d| d.revision)));
    s.font_changes.renamed(kept.id, &renamed.pairs());
    if !s.put_filters_back(&filters)? {
        out.insert("filtersStay".into(), json!(true));
    }
    Ok(Value::Object(out))
}

/// One Undo or Redo without `glyph` of a history in which steps were taken back out of turn.
fn one_step_of_many(s: &mut Session, i: usize, redoing: bool, renamed: &mut GlyphRenames, filters: &mut Vec<FilterChange>) -> Result<Arc<str>> {
    let id = if redoing { "edit.redo" } else { "edit.undo" };
    let nothing = || EngineError::Disabled(id.into(), format!("nothing to {}", if redoing { "redo" } else { "undo" }));
    let doc = s.docs_mut().get_mut(i).ok_or(EngineError::NoDocument)?;
    if !redoing {
        let (at, clean) = edit_letter::next_whole_undo(doc).ok_or_else(nothing)?;
        if !clean {
            return edit_letter::take_whole_step(s, i, at, filters);
        }
        let n = doc.history.undo.len().saturating_sub(at);
        return travel(doc, n, false, renamed, filters).pop().ok_or_else(nothing);
    }
    if doc.history.redo.is_empty() {
        return edit_letter::redo_newest(s, i, renamed, filters);
    }
    let label = travel(doc, 1, true, renamed, filters).pop().ok_or_else(nothing)?;
    edit_letter::redo_the_rest(doc, renamed, filters);
    Ok(label)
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
    let mut out = json!({
        "label": entry.label.as_ref(),
        "revision": entry.revision,
        "saved": Arc::ptr_eq(&entry.font, &doc.saved),
        "changes": c.to_json(),
    });
    if let Some(out) = out.as_object_mut() {
        if doc.history.outside.contains(&entry.step) {
            out.insert("byScript".into(), json!(true));
        }
        // What the step was about, where it was about one thing: a glyph, or the first side of a kerning pair.
        let glyph = match (&*entry.direct, c.glyphs.as_slice()) {
            ([one], _) => Some(one.as_str()),
            ([], [one]) => Some(one.as_str()),
            _ => None,
        };
        let kerned = (entry.direct.is_empty() && c.glyphs.is_empty() && c.has("kerning")).then(|| first_kerned(older, newer)).flatten();
        if let Some(kerned) = kerned {
            out.insert("kerned".into(), json!(kerned));
        } else if let Some(glyph) = glyph.or_else(|| entry.made_in.as_deref().filter(|_| c.glyphs.is_empty())) {
            out.insert("about".into(), json!(glyph));
        }
    }
    out
}

/// The first side of a kerning pair that differs between `old` and `new`.
fn first_kerned<'a>(old: &'a Font, new: &'a Font) -> Option<&'a str> {
    let tables = |font: &'a Font| [&font.kerning.ltr, &font.kerning.rtl, &font.kerning.vertical];
    tables(old).into_iter().zip(tables(new)).find_map(|(old, new)| {
        let differs = |a: &'a glyphcraft_model::KernTable, b: &'a glyphcraft_model::KernTable| {
            a.0.iter().find_map(|master| {
                let other = b.0.iter().find(|other| other.master == master.master);
                let there: std::collections::HashMap<&str, &Vec<(String, f64)>> =
                    other.into_iter().flat_map(|other| &other.firsts).map(|first| (first.first.as_str(), &first.seconds)).collect();
                master.firsts.iter().find(|first| there.get(first.first.as_str()) != Some(&&first.seconds)).map(|first| first.first.as_str())
            })
        };
        differs(new, old).or_else(|| differs(old, new))
    })
}

/// Where the saved font is: `current`, `undo:N`, `redo:N` (N the place among the listed entries, `undo` and `redo` in
/// listing order), or null.
fn saved_at<'a>(doc: &DocState, mut undo: impl Iterator<Item = &'a HistoryEntry>, mut redo: impl Iterator<Item = &'a HistoryEntry>) -> Value {
    if !doc.font_modified() {
        return json!("current");
    }
    if let Some(n) = undo.position(|e| Arc::ptr_eq(&e.font, &doc.saved)) {
        return json!(format!("undo:{n}"));
    }
    if let Some(n) = redo.position(|e| Arc::ptr_eq(&e.font, &doc.saved)) {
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
    if let Some(of) = target(&p)? {
        return Ok(edit_letter::history(doc, of, limit));
    }
    // An undo step's change led from its font to the next newer font: the next step's, or the current one.
    let undo = &doc.history.undo;
    let live = edit_letter::has_take_backs(doc).then(|| edit_letter::live(undo.iter()));
    let steps: Vec<Value> = (0..undo.len())
        .rev()
        .filter(|j| undo.get(*j).is_some_and(|e| e.takes_back.is_none()))
        .take(limit)
        .filter_map(|j| {
            let e = undo.get(j)?;
            let newer = undo.get(j + 1).map_or(&doc.font, |n| &n.font);
            let mut step = step_json(doc, e, &e.font, newer);
            if let Some(live) = &live
                && !live.contains(&e.step)
                && let Some(step) = step.as_object_mut()
            {
                step.insert("takenBack".into(), json!(true));
            }
            Some(step)
        })
        .collect();
    // A redo step's change leads from the font before it (the current one for the next step) to its own.
    let mut older = &doc.font;
    let mut redo = Vec::new();
    // What goes along with the step before it is no row of its own.
    let full = (live.is_some() && !doc.history.redo.is_empty()).then(|| edit_letter::live(undo.iter().chain(doc.history.redo.iter().rev())));
    let own_row = |e: &&HistoryEntry| e.takes_back.is_none() && full.as_ref().is_none_or(|l| l.contains(&e.step));
    for e in doc.history.redo.iter().rev() {
        if redo.len() >= limit {
            break;
        }
        if own_row(&e) {
            redo.push(step_json(doc, e, older, &e.font));
        }
        older = &e.font;
    }
    // Past the redo list, Redo takes away the entries Undo made, one after the other.
    let entries: Vec<&HistoryEntry> = undo.iter().chain(doc.history.redo.iter().rev()).collect();
    let again = if live.is_some() { edit_letter::taking_back(doc) } else { Vec::new() };
    for i in again.into_iter().rev().take(limit.saturating_sub(redo.len())) {
        let Some(e) = entries.get(i) else { continue };
        // An entry of the undo list keeps the font before it.
        let without = entries.get(i + 1).filter(|_| i + 1 < undo.len()).map_or(&doc.font, |n| &n.font);
        redo.push(step_json(doc, e, without, &e.font));
    }
    let redo_count = if live.is_some() { redo.len() } else { doc.history.redo.len() };
    let listed = undo.iter().rev().filter(|e| e.takes_back.is_none());
    let saved = saved_at(doc, listed, doc.history.redo.iter().rev().filter(own_row));
    let newest = edit_letter::newest_live(doc);
    Ok(json!({
        "document": doc.id,
        "newest": newest,
        "next": edit_letter::next_of_all(doc, newest),
        "steps": steps,
        "redo": redo,
        "undoCount": undo.iter().filter(|e| e.takes_back.is_none()).count(),
        "redoCount": redo_count,
        "dropped": doc.history.dropped,
        "savedAt": saved,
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
