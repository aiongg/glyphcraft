//! Commands about the session: running several commands as one step, switching documents.

use serde_json::{Map, Value, json};

use super::every_master::EveryMaster;
use super::shared::find_open;
use super::*;
use crate::params::Params;

/// Most steps one batch may have.
pub const MAX_BATCH_STEPS: usize = 100_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "command.batch",
            "Run Commands as One Step",
            [],
            None,
            "{label?: string, steps: [{command: id, params?: object}], matchAdded?: {glyphs: [names], layer: id}, everyMaster?: bool | \"listed\" = false} run the steps in order as one transaction: if one fails, none takes effect (files the steps before it wrote are removed or put back; one that cannot be is named in the error). The edits are one undo step per document, labeled `label` (default \"Batch\"); undo and redo cannot be steps. With `matchAdded`, what the steps add to the foreground of that layer of each glyph is added, in the same undo step, to every other master, intermediate and alternate layer that had the same shapes and node types before them (two empty layers match, and a master without a layer gets one): new shapes, with what hangs on them, and points at the same place (hints and instructions only where the hints of the master count), while what was there stays as each layer has it; a master or intermediate layer that differed is left alone and listed in `skipped`. With `everyMaster`, each step that changes how a glyph is built (the number, kind or order of its shapes, nodes, components or anchors, the direction or start of a path, a flip, a quarter or half turn) is made, in the same undo step, on the other layers that blend with the one it names: the masters and intermediate layers, or the alternates of the same range. edit.cut takes the same parts from each and copies them all, and edit.paste gives each its own from such a copy. They get only what the step did to the layer it names, but Set and Reset Anchors, Create Composite and Correct Path Direction are made on every one in any case, the last also on those built differently, each by its own drawing, while those built the same get the directions of the one the step names. A path or component that is locked on one of them counts as locked on all; a step that cannot be done for a lock on another layer than its own changes nothing and has `locked: true` in its result. A layer that was built differently is left alone and listed in `skipped` (`why`: \"empty\", \"start\", \"shapes\", \"refused\", \"unsure\" when it was put back because its nodes might not pair up any more, or \"nothing\" when a paste has nothing for it); a step on a background, on several layers or with `matchLayers: false`, and a deletion of all there is, stay on their layer; `apart` lists the layers that matched before the batch and do not after it (`why`: \"shapes\" when they are built differently, \"twisted\" when they have as many nodes of the same kinds but other nodes at the same places), `replaced` those that did not match and got a new drawing from Create Composite. With `everyMaster: \"listed\"` the steps stay on the layers they name: of those that are built the same, the others get only what the step did to the first one named (but Correct Path Direction is made on each), and what is locked on one of them counts as locked on all. Neither goes with `matchAdded` → {results: [value] (of the layers the steps name), matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason, name?, why?}], apart?: [{glyph, layer, name, why}], replaced?: [{glyph, layer, name}], warnings?: [string] (hints that a layer had no room for, with `matchAdded`)}",
            always,
            batch
        ).own_text(const { &["results"] }),
        cmd!(
            "document.activate",
            "Show Document",
            [],
            None,
            "{index?: number, path?: string} make an open document the active one, by its position among the open documents (document.inspect lists them) or the path it was opened from → {title, index}",
            has_doc,
            activate
        ),
        cmd!(
            "document.showNext",
            "Show Next Document",
            ["Window"],
            Some("Cmd+`"),
            "{} make the open document after the active one the active one; after the last comes the first → {title, index}",
            has_doc,
            show_next
        ),
        cmd!(
            "document.showPrevious",
            "Show Previous Document",
            ["Window"],
            Some("Cmd+Shift+`"),
            "{} make the open document before the active one the active one; before the first comes the last → {title, index}",
            has_doc,
            show_previous
        ),
    ]
}

fn batch(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("command.batch", p)?;
    let label = p.opt_str("label")?.unwrap_or("Batch");
    let steps = p.array("steps")?;
    if steps.len() > MAX_BATCH_STEPS {
        return Err(p.bad(format!("`steps` has {} entries; at most {MAX_BATCH_STEPS}", steps.len())));
    }
    // A batch inside a batch is part of the outer one.
    let mut results = Vec::with_capacity(steps.len());
    let mut reply = Map::new();
    let before = super::node::before_added(s, &p)?;
    let listed = p.get("everyMaster").and_then(Value::as_str) == Some("listed");
    let mut every = if listed || p.bool_or("everyMaster", false)? { Some(EveryMaster::new(s, listed)?) } else { None };
    if before.is_some() && every.is_some() {
        return Err(p.bad("give either `matchAdded` or `everyMaster`"));
    }
    one_step_naming_files(s, label, "command.batch", |s| {
        run_steps(s, &p, steps, every.as_mut(), &mut results)?;
        if let Some(every) = every.take() {
            every.report(s, &mut reply)?;
        }
        before.map_or(Ok(()), |before| super::node::carry_added(s, &p, before, &mut reply))
    })?;
    reply.insert("results".into(), Value::Array(results));
    Ok(Value::Object(reply))
}

/// Runs `f`, which keeps the results of the steps it runs (`macros::hold_result`), and takes them off the count when
/// it ends: a run around it counts what `f` returns.
pub(super) fn holding_results<T>(s: &mut Session, f: impl FnOnce(&mut Session) -> T) -> T {
    // Outside a batch nothing is held: anything still counted is from a run that was cut short.
    let before = if s.batch_is_idle() { 0 } else { s.extensions().results_held };
    s.extensions_mut().results_held = before;
    let out = f(s);
    s.extensions_mut().results_held = before;
    out
}

/// Runs the steps `f` as one undo step of `command` ([`Session::one_step`]). When they fail or are cancelled, the
/// documents are put back and so are the files: what the steps created is removed and what they replaced is
/// restored. A file that cannot be put back stays, and the error names it. Inside a running batch the batch does this.
/// The results `f` keeps are counted as [`holding_results`] says.
pub(super) fn one_step_naming_files<T>(s: &mut Session, label: &str, command: &str, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
    holding_results(s, |s| run_naming_files(s, label, command, f))
}

fn run_naming_files<T>(s: &mut Session, label: &str, command: &str, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
    let outermost = s.batch_is_idle();
    if !outermost {
        return s.one_step(label, f);
    }
    let mut journal = None;
    let (outcome, written) = glyphcraft_format::written::collect(|| {
        let (outcome, kept) = glyphcraft_format::rollback::collect(|| s.one_step(label, f));
        journal = Some(kept);
        outcome
    });
    let Some(journal) = journal.filter(|j| !j.is_empty() || written.count > 0) else { return outcome };
    // A cancel after the last step is either noticed here or too late.
    match outcome.and_then(|out| crate::work::seal().map(|()| out)) {
        Ok(out) => Ok(out),
        Err(e) => {
            let left = journal.undo();
            if left.is_empty() {
                return Err(e);
            }
            let why = match e {
                crate::EngineError::BadParams { message, .. } => message,
                e => e.to_string(),
            };
            Err(crate::EngineError::BadParams { command: command.into(), message: format!("{why}; {}", glyphcraft_format::rollback::names(&left)) })
        }
    }
}

fn run_steps(s: &mut Session, p: &Params, steps: &[Value], mut every: Option<&mut EveryMaster>, results: &mut Vec<Value>) -> Result<()> {
    crate::work::plan(steps.len());
    for (i, step) in steps.iter().enumerate() {
        let id = step.get("command").and_then(Value::as_str).ok_or_else(|| p.bad(format!("step {i} has no `command`")))?;
        if matches!(id, "edit.undo" | "edit.redo") {
            return Err(p.bad(format!("step {i}: `{id}` cannot be part of a batch")));
        }
        let mut params = step.get("params").cloned().unwrap_or_else(|| json!({}));
        // Each step is a request of its own while automation roots are in force.
        if let (Some(roots), Some(spec)) = (crate::file_access::current(), super::registry::find(id)) {
            params = crate::file_access::command::check(s, spec, &params, &roots).map_err(|e| p.bad(format!("step {i} (`{id}`) failed: {e}")))?;
        }
        super::host_steps::refuse(s, id, &params).map_err(|e| p.bad(format!("step {i} (`{id}`) failed: {e}")))?;
        s.note_target(id, &params);
        // A cancel stays a cancel, so the caller can tell it from a step that failed.
        let run = match every.as_deref_mut() {
            Some(every) => every.run(s, id, &params),
            None => s.execute(id, &params),
        };
        let value = run.map_err(|e| match e {
            crate::EngineError::Cancelled => e,
            e => p.bad(format!("step {i} (`{id}`) failed: {e}")),
        })?;
        // The reply of the batch does not say which command gave which answer.
        let value = crate::file_access::told(id, value);
        crate::macros::hold_result(s.extensions_mut(), &value).map_err(|e| p.bad(format!("step {i} (`{id}`) failed: {e}")))?;
        results.push(value);
        crate::work::advance(1, id);
    }
    Ok(())
}

fn activate(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("document.activate", p)?;
    let index = match (p.opt_int("index", 0, i64::from(u32::MAX))?, p.opt_str("path")?) {
        (Some(i), None) => usize::try_from(i).map_err(|_| p.bad("`index` is out of range"))?,
        (None, Some(path)) => find_open(s, std::path::Path::new(path)).ok_or_else(|| p.bad(format!("no open document was opened from {path}")))?,
        _ => return Err(p.bad("give either `index` or `path`")),
    };
    s.set_active(index).map_err(|_| p.bad(format!("there is no open document {index}")))?;
    let doc = s.doc()?;
    Ok(json!({ "title": doc.title, "index": index }))
}

fn show_next(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("document.showNext", p)?;
    show_beside(s, &p, true)
}

fn show_previous(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("document.showPrevious", p)?;
    show_beside(s, &p, false)
}

/// Makes the document after (`next`) or before the active one active, around the ends of the list.
fn show_beside(s: &mut Session, p: &Params, next: bool) -> Result<Value> {
    let active = s.doc()?.id;
    let count = s.documents().len();
    let at = s.documents().iter().position(|d| d.id == active).ok_or(crate::EngineError::NoDocument)?;
    let step = if next { 1 } else { count.saturating_sub(1) };
    // An active document is in the list, so `count` is at least 1.
    let index = at.saturating_add(step).checked_rem(count).unwrap_or(at);
    s.set_active(index).map_err(|_| p.bad(format!("there is no open document {index}")))?;
    Ok(json!({ "title": s.doc()?.title, "index": index }))
}
