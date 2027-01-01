//! `font.features.changedGlyphs`: the glyphs added, renamed and deleted since *Update* last wrote the automatic code, for
//! the sign beside *Features* and *Update* (feature 7.2.1).
//!
//! Each run of `font.features.update` keeps the glyph names the font had then, also when it changed no code. An *Update*
//! that was undone does not count until it is done again. In a font not updated since it was opened, the names count from
//! when it was opened, or from when it got its first automatic entry. Nothing of this is saved.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::{Font, Renamed};
use serde_json::{Value, json};

use super::*;
use crate::glyph_renames::{GlyphRenames, reversed};
use crate::params::Params;
use crate::undo_steps::StepChange;
use crate::{DocState, Result, Session};

/// Most updates a document remembers; the oldest go first.
const MAX_UPDATES: usize = 32;
/// Most names of each list in one answer, and how many it has when nothing is said.
const MAX_LISTED: i64 = glyphcraft_model::MAX_GLYPHS as i64;
const LISTED: usize = 1_000;

/// Glyph names, shared with the fonts that have the same ones.
type Names = Arc<HashMap<String, usize>>;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.features.changedGlyphs",
        "Glyphs Changed Since Update",
        [],
        None,
        "{limit?: number (most names in each list, 1–262144, default 1000)} the glyphs added, renamed and deleted since font.features.update last ran, or since the font was opened when it has not run; undoing a change takes it out again. Nothing is listed for a font without automatic entries → {counts: {added, renamed, deleted: how many there are}, added: [name], renamed: [{from, to}], deleted: [name]}",
        has_doc,
        changed_glyphs
    )]
}

#[derive(Clone)]
struct Update {
    names: Names,
    /// The place in the document's list of step changes before the update, and after it.
    before: u64,
    after: u64,
    /// The undo step it made; `None` when the code was up to date.
    step: Option<u64>,
}

/// The updates of a document, oldest first.
#[derive(Clone, Default)]
struct Updates(Vec<Update>);

/// Remembers that *Update* has just run. `before` is the document's last step change before it.
pub(super) fn updated(doc: &mut DocState, before: u64) {
    let step = doc.step_changes(before).iter().rev().find_map(|(_, change)| match change {
        StepChange::Made(step) => Some(*step),
        _ => None,
    });
    if step.is_none() && !Arc::ptr_eq(&start(doc).0, doc.font.glyphs.names()) {
        // The font is the same, but what is asked about it has another answer now.
        doc.bump_revision();
    }
    let mut updates = doc.ext::<Updates>().cloned().unwrap_or_default();
    updates.0.push(Update { names: Arc::clone(doc.font.glyphs.names()), before, after: doc.last_step_change(), step });
    let extra = updates.0.len().saturating_sub(MAX_UPDATES);
    updates.0.drain(..extra);
    doc.set_ext(updates);
}

impl Update {
    fn stands(&self, doc: &DocState) -> bool {
        let Some(own) = self.step else { return true };
        let last = doc.step_changes(self.before).iter().rev().find_map(|(_, change)| match change {
            StepChange::Made(step) | StepChange::Redone(step) if *step == own => Some(true),
            StepChange::Undone(step) | StepChange::Withdrawn(step) if *step == own => Some(false),
            _ => None,
        });
        last.unwrap_or(true)
    }
}

fn has_automatic(font: &Font) -> bool {
    let f = &font.features;
    f.prefixes.iter().chain(&f.classes).chain(&f.features).any(|entry| entry.automatic)
}

/// The names to compare with, and the place in the list of step changes from which renames count.
fn start(doc: &DocState) -> (Names, u64) {
    let updates = doc.ext::<Updates>();
    if let Some(update) = updates.and_then(|all| all.0.iter().rev().find(|update| update.stands(doc))) {
        return (Arc::clone(&update.names), update.after);
    }
    // Each step holds the font as it was before it.
    match doc.history.undo.iter().find(|entry| has_automatic(&entry.font)) {
        Some(entry) => {
            let made = doc.step_changes(0).iter().find(|(_, change)| *change == StepChange::Made(entry.step));
            (Arc::clone(entry.font.glyphs.names()), made.map_or(0, |(place, _)| place.saturating_sub(1)))
        }
        None => (Arc::clone(doc.font.glyphs.names()), doc.last_step_change()),
    }
}

/// The renames after `place`, as one list. A step that is in neither list any more left nothing in the font, or its
/// renames are not known.
fn renamed_since(doc: &DocState, place: u64) -> Arc<[Renamed]> {
    let steps = doc.history.undo.iter().chain(&doc.history.redo);
    let renames: HashMap<u64, &[Renamed]> = steps.filter(|entry| !entry.renames.is_empty()).map(|entry| (entry.step, &*entry.renames)).collect();
    let mut all = GlyphRenames::default();
    if !renames.is_empty() {
        for (_, change) in doc.step_changes(place) {
            match change {
                StepChange::Made(step) | StepChange::Redone(step) => all.add(renames.get(step).copied().unwrap_or_default()),
                StepChange::Undone(step) => all.add(&reversed(renames.get(step).copied().unwrap_or_default())),
                StepChange::FoldedInto(_) | StepChange::Withdrawn(_) => {}
            }
        }
    }
    all.pairs()
}

fn changed_glyphs(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.changedGlyphs", raw)?;
    let limit = p.opt_int("limit", 1, MAX_LISTED)?.and_then(|n| usize::try_from(n).ok()).unwrap_or(LISTED);
    let doc = s.doc()?;
    let now = doc.font.glyphs.names();
    let (then, place) = start(doc);
    if !has_automatic(&doc.font) || Arc::ptr_eq(&then, now) {
        return Ok(json!({"counts": {"added": 0, "renamed": 0, "deleted": 0}, "added": [], "renamed": [], "deleted": []}));
    }
    let renames = renamed_since(doc, place);
    let renamed: Vec<&Renamed> = renames.iter().filter(|r| then.contains_key(&r.from) && now.contains_key(&r.to)).collect();
    let (from, to): (HashSet<&str>, HashSet<&str>) = renamed.iter().map(|r| (r.from.as_str(), r.to.as_str())).unzip();
    let added: Vec<&str> = (doc.font.glyphs.iter().map(|g| g.name.as_str())).filter(|name| !then.contains_key(*name) && !to.contains(name)).collect();
    let mut deleted: Vec<(usize, &str)> =
        then.iter().filter(|(name, _)| !now.contains_key(*name) && !from.contains(name.as_str())).map(|(name, at)| (*at, name.as_str())).collect();
    deleted.sort_unstable();
    Ok(json!({
        "counts": {"added": added.len(), "renamed": renamed.len(), "deleted": deleted.len()},
        "added": added.iter().take(limit).collect::<Vec<_>>(),
        "renamed": renamed.iter().take(limit).map(|r| json!({"from": r.from, "to": r.to})).collect::<Vec<_>>(),
        "deleted": deleted.iter().take(limit).map(|(_, name)| name).collect::<Vec<_>>(),
    }))
}
