//! Undo per glyph and for Font Info: which steps of the one history each has, and taking one of them back alone.
//!
//! The history stays one list of fonts. A step taken back out of turn is a new entry on top of it
//! ([`crate::step_scope::TakeBack`]), so work on other glyphs keeps its place and its Redo.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, Renamed};
use serde_json::{Value, json};

use super::*;
use crate::filter_steps::FilterChange;
use crate::glyph_renames::{self, GlyphRenames};
use crate::step_scope::{TakeBack, TakeBackStep, drawn_differently};
use crate::{DocState, EngineError, HistoryEntry};

/// The step changed more than glyphs' own content.
pub(super) fn is_whole(e: &HistoryEntry) -> bool {
    e.whole || !e.includes.is_empty() || e.filters.is_some()
}

/// The name before `renames` of the glyph called `name` after them.
fn before_renames(renames: &[Renamed], name: &str) -> String {
    renames.iter().find(|r| r.to == name).map_or_else(|| name.to_string(), |r| r.from.clone())
}

/// Whose steps a command asks for.
#[derive(Clone, Copy)]
pub(super) enum Of<'a> {
    /// A glyph, by the name it has now.
    Glyph(&'a str),
    /// Font Info: the font-wide steps made with no glyph open.
    Font,
}

/// What one entry of the undo list is to a glyph or to Font Info.
struct Seen {
    /// The glyph's name before the entry.
    before: String,
    /// The entry is one of the steps asked for.
    changed: bool,
}

/// What the history says of a glyph or of Font Info.
pub(super) struct Own {
    seen: Vec<Seen>,
    /// The numbers of the steps taken back.
    taken: HashSet<u64>,
    /// The entries that took one of them back and can be done again, newest last.
    redo: Vec<(u64, usize)>,
}

/// The font the entry at `index` of the undo list led to.
fn after(doc: &DocState, index: usize) -> &Font {
    doc.history.undo.get(index + 1).map_or(&doc.font, |e| &e.font)
}

impl Own {
    pub(super) fn of(doc: &DocState, of: Of) -> Self {
        let undo = &doc.history.undo;
        let mut seen = Vec::with_capacity(undo.len());
        let mut name = match of {
            Of::Glyph(name) => name.to_string(),
            Of::Font => String::new(),
        };
        for (i, e) in undo.iter().enumerate().rev() {
            let before = before_renames(&e.renames, &name);
            let changed = e.takes_back.is_none()
                && match of {
                    Of::Font => is_whole(e) && e.made_in.is_none(),
                    Of::Glyph(_) if is_whole(e) => {
                        e.made_in.as_deref() == Some(before.as_str())
                            || match (e.font.glyph(&before), after(doc, i).glyph(&name)) {
                                (Some(a), Some(b)) => drawn_differently(a, b),
                                (a, b) => a.is_some() || b.is_some(),
                            }
                    }
                    Of::Glyph(_) => e.direct.contains(&name),
                };
            seen.push(Seen { before: before.clone(), changed });
            name = before;
        }
        seen.reverse();
        let mut taken = HashSet::new();
        let mut redo: Vec<(u64, usize)> = Vec::new();
        let mut own = HashSet::new();
        for (i, (e, s)) in undo.iter().zip(&seen).enumerate() {
            if s.changed {
                own.insert(e.step);
            }
            let Some(t) = &e.takes_back else {
                // A new change ends the Redo.
                if s.changed {
                    redo.clear();
                }
                continue;
            };
            let about = match (&t.glyph, of) {
                (Some(glyph), Of::Glyph(_)) => *glyph == s.before,
                (Some(_), Of::Font) => false,
                (None, Of::Glyph(_)) => true,
                (None, Of::Font) => own.contains(&t.step),
            };
            if !about {
                continue;
            }
            if t.redo {
                taken.remove(&t.step);
                redo.retain(|(step, _)| *step != t.step);
            } else {
                taken.insert(t.step);
                // What the Glyphs view took back of a glyph, the Glyphs view does again.
                if t.glyph.is_some() || matches!(of, Of::Font) {
                    redo.push((t.step, i));
                }
            }
        }
        Self { seen, taken, redo }
    }

    /// The newest of the steps that is not taken back.
    fn next_undo(&self, doc: &DocState) -> Option<usize> {
        let undo = doc.history.undo.iter().zip(&self.seen).enumerate().rev();
        undo.filter(|(_, (e, s))| s.changed && !self.taken.contains(&e.step)).map(|(i, _)| i).next()
    }
}

/// The parts of a font besides its glyphs, one at a time.
macro_rules! each_part {
    ($do:ident) => {
        $do!(source, family_name, units_per_em, version_major, version_minor, axes, metrics, stems, numbers, masters, instances, info);
        $do!(kerning, features, groups, display_strings, note, files, bitmap_strikes, extra);
    };
}

/// `current` with what differs between `had` and `want` set as `want` has it. With `checked`, `None` when `current`
/// has changed one of those parts since `had`: setting it would lose that change.
fn reapply(current: &Font, want: &Font, had: &Font, checked: bool) -> Option<Font> {
    let mut out = current.clone();
    macro_rules! parts {
        ($($part:ident),*) => {$(
            if want.$part != had.$part {
                if checked && current.$part != had.$part {
                    return None;
                }
                out.$part = want.$part.clone();
            }
        )*};
    }
    each_part!(parts);
    if want.glyphs == had.glyphs {
        return Some(out);
    }
    let names = |f: &Font| f.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect::<Vec<_>>();
    if names(want) == names(had) {
        for (w, h) in want.glyphs.as_arcs().iter().zip(had.glyphs.as_arcs()) {
            if w == h {
                continue;
            }
            if checked && current.glyph(&h.name) != Some(h) {
                return None;
            }
            *out.glyph_mut(&w.name).ok()? = Glyph::clone(w);
        }
        return Some(out);
    }
    // Glyphs were added, removed, renamed or reordered: only as long as no glyph changed since.
    if current.glyphs != had.glyphs {
        return None;
    }
    out.glyphs = want.glyphs.clone();
    Some(out)
}

/// Something besides glyphs differs.
fn parts_differ(a: &Font, b: &Font) -> bool {
    macro_rules! parts {
        ($($part:ident),*) => {$(
            if a.$part != b.$part {
                return true;
            }
        )*};
    }
    each_part!(parts);
    false
}

/// `font` with the glyph called `name` in it replaced by the one `source` has, where `renames` lead from the names of
/// `source` to those of `font`.
fn with_glyph_of(font: &mut Font, name: &str, source: &Font, renames: &[Renamed]) -> Result<()> {
    let glyph = if renames.is_empty() {
        source.glyph(name).map(|g| Glyph::clone(g))
    } else {
        // The component references follow the later renames too.
        let mut renamed = source.clone();
        let pairs: Vec<(String, String)> =
            renames.iter().filter(|r| source.glyph(&r.from).is_some()).map(|r| (r.from.clone(), r.to.clone())).collect();
        glyphcraft_model::rename_glyphs(&mut renamed, &pairs)?;
        renamed.glyph(name).map(|g| Glyph::clone(g))
    }
    .ok_or_else(|| EngineError::Disabled("edit.undo".into(), format!("the history holds no glyph `{name}` to put back")))?;
    *font.glyph_mut(name)? = glyph;
    Ok(())
}

/// The renames of the entries from `from` on, as one.
fn renames_from(doc: &DocState, from: usize) -> Arc<[Renamed]> {
    let mut all = GlyphRenames::default();
    doc.history.undo.iter().skip(from).for_each(|e| all.add(&e.renames));
    all.pairs()
}

fn gone() -> EngineError {
    EngineError::Internal("the step is no longer in the history".into())
}

/// The font with what the entry at `index` changed put back as it was before it, for `of` alone; `None` when that
/// cannot be done without taking other work with it.
fn restored(doc: &DocState, of: Of, own: &Own, index: usize) -> Result<Option<Font>> {
    let entry = doc.history.undo.get(index).ok_or_else(gone)?;
    let (want, had) = (&entry.font, after(doc, index));
    match of {
        Of::Font => Ok(reapply(&doc.font, want, had, true)),
        Of::Glyph(glyph) if is_whole(entry) || parts_differ(want, had) => {
            // Only kerning, guides and the glyph itself, and no glyph renamed then or since.
            let before = &own.seen.get(index).ok_or_else(gone)?.before;
            let alone = entry.made_in.as_ref().is_none_or(|g| g == before)
                && entry.direct.iter().all(|d| d == glyph)
                && entry.includes.is_empty()
                && entry.filters.is_none()
                && renames_from(doc, index).is_empty();
            Ok(if alone { reapply(&doc.font, want, had, true) } else { None })
        }
        Of::Glyph(glyph) => {
            let mut restored = Font::clone(&doc.font);
            // What it was then, put back under the name it has now.
            with_glyph_of(&mut restored, glyph, want, &renames_from(doc, index))?;
            Ok(Some(restored))
        }
    }
}

/// Takes back the newest step of `of` (or does the last one taken back again, when `redoing`), in the document at
/// `at`. Returns the step's label and number and the number of the new entry.
fn one(s: &mut Session, at: usize, of: Of, redoing: bool) -> Result<(Arc<str>, u64, u64)> {
    let id = if redoing { "edit.redo" } else { "edit.undo" };
    let refuse = |why: String| EngineError::Disabled(id.into(), why);
    let doc = s.documents().get(at).ok_or(EngineError::NoDocument)?;
    let place = match of {
        Of::Glyph(glyph) if doc.font.glyph(glyph).is_none() => return Err(refuse(format!("there is no glyph `{glyph}`"))),
        Of::Glyph(glyph) => format!("`{glyph}`"),
        Of::Font => "Font Info".to_string(),
    };
    let own = Own::of(doc, of);
    let (step, index) = if redoing {
        *own.redo.last().ok_or_else(|| refuse(format!("nothing to redo in {place}")))?
    } else {
        let index = own.next_undo(doc).ok_or_else(|| refuse(format!("nothing to undo in {place}")))?;
        (doc.history.undo.get(index).ok_or_else(gone)?.step, index)
    };
    let source = doc.history.undo.get(index).ok_or_else(gone)?;
    let (label, before_step) = (source.label.clone(), Arc::clone(&source.font));
    let (includes, filters) = (source.includes.clone(), source.filters.as_ref().map(FilterChange::reversed));
    let renames: Arc<[Renamed]> = match of {
        Of::Font => glyph_renames::reversed(&source.renames).into(),
        Of::Glyph(_) => Arc::default(),
    };
    let restored =
        restored(doc, of, &own, index)?.ok_or_else(|| refuse(format!("\"{label}\" changed more than {place} since. Undo it on the Glyphs view.")))?;
    let includes = s.docs_mut().get_mut(at).ok_or(EngineError::NoDocument)?.includes.swap(&includes);
    let glyph = match of {
        Of::Glyph(glyph) => Some(glyph.to_string()),
        Of::Font => None,
    };
    let take = TakeBackStep { label: label.clone(), of: TakeBack { step, glyph, redo: redoing }, renames, includes, filters: filters.clone() };
    let entry = s.push_take_back(at, take, restored, &before_step)?;
    if let Some(filters) = filters {
        s.put_filters_back(&[filters])?;
    }
    Ok((label, step, entry))
}

/// `edit.undo` and `edit.redo` with `glyph` or `scope`: `n` steps, all or none.
pub(super) fn step_through(s: &mut Session, at: usize, of: Of, n: usize, redoing: bool) -> Result<Value> {
    let kept = s.documents().get(at).cloned().ok_or(EngineError::NoDocument)?;
    let mut done = Vec::with_capacity(n);
    for _ in 0..n {
        match one(s, at, of, redoing) {
            Ok(one) => done.push(one),
            Err(e) => {
                if let Some(doc) = s.docs_mut().get_mut(at) {
                    *doc = kept;
                }
                return Err(e);
            }
        }
    }
    let revision = s.documents().get(at).map(|d| d.revision);
    let labels: Vec<Arc<str>> = done.iter().map(|d| d.0.clone()).collect();
    let (step, entry) = done.last().map(|d| (d.1, d.2)).ok_or_else(gone)?;
    let mut out = serde_json::Map::new();
    out.insert(if redoing { "redone" } else { "undone" }.into(), super::edit::labels_json(&labels));
    out.insert("revision".into(), json!(revision));
    out.insert("step".into(), json!(step));
    out.insert("entry".into(), json!(entry));
    Ok(Value::Object(out))
}

/// The number of the newest step of the whole history that is not taken back.
fn newest_live(doc: &DocState) -> Option<u64> {
    if !has_take_backs(doc) {
        return doc.history.undo.last().map(|e| e.step);
    }
    next_whole_undo(doc).and_then(|(at, _)| doc.history.undo.get(at)).map(|e| e.step)
}

fn next_json(entry: &HistoryEntry, newest: Option<u64>) -> Value {
    json!({"step": entry.step, "label": entry.label.as_ref(), "whole": is_whole(entry), "newest": newest == Some(entry.step)})
}

/// The step `edit.undo` without `glyph` and `scope` would come to.
pub(super) fn next_of_all(doc: &DocState) -> Value {
    let newest = newest_live(doc);
    let next = newest.and_then(|step| doc.history.undo.iter().rev().find(|e| e.takes_back.is_none() && e.step == step));
    next.map_or(Value::Null, |e| next_json(e, newest))
}

/// `edit.history` with `glyph` or `scope`: its steps, newest first, and what Undo and Redo would do.
pub(super) fn history(doc: &DocState, of: Of, limit: usize) -> Value {
    let own = Own::of(doc, of);
    let labels: HashMap<u64, &str> = doc.history.undo.iter().map(|e| (e.step, e.label.as_ref())).collect();
    let steps: Vec<Value> = doc
        .history
        .undo
        .iter()
        .zip(&own.seen)
        .rev()
        .filter(|(_, s)| s.changed)
        .take(limit)
        .map(|(e, _)| json!({"step": e.step, "label": e.label.as_ref(), "takenBack": own.taken.contains(&e.step), "whole": is_whole(e)}))
        .collect();
    let redo: Vec<Value> = own.redo.iter().rev().take(limit).map(|(step, _)| json!({"step": step, "label": labels.get(step)})).collect();
    let index = own.next_undo(doc);
    let next = index.and_then(|i| doc.history.undo.get(i));
    let possible = index.is_some_and(|i| matches!(restored(doc, of, &own, i), Ok(Some(_))));
    json!({
        "document": doc.id,
        "steps": steps,
        "redo": redo,
        "next": next.map(|e| next_json(e, newest_live(doc))),
        "canUndo": possible,
        "canRedo": !own.redo.is_empty(),
        "blocked": next.filter(|_| !possible).map(|e| json!({"step": e.step, "label": e.label.as_ref()})),
        "dropped": doc.history.dropped,
    })
}

/// The steps of the whole history that are not taken back entirely, as far as `entries` say.
pub(super) fn live<'a>(entries: impl Iterator<Item = &'a HistoryEntry> + Clone) -> HashSet<u64> {
    let mut all = HashSet::new();
    let mut glyphs: HashMap<u64, HashSet<&str>> = HashMap::new();
    for t in entries.clone().filter_map(|e| e.takes_back.as_ref()) {
        match (&t.glyph, t.redo) {
            (None, false) => {
                all.insert(t.step);
            }
            (None, true) => {
                all.remove(&t.step);
            }
            (Some(g), false) => {
                glyphs.entry(t.step).or_default().insert(g);
            }
            (Some(g), true) => {
                if let Some(of) = glyphs.get_mut(&t.step) {
                    of.remove(g.as_str());
                }
            }
        }
    }
    entries
        .filter(|e| e.takes_back.is_none() && !all.contains(&e.step))
        .filter(|e| {
            let letters = glyphs.get(&e.step);
            let alone = e.made_in.as_deref().is_some_and(|g| letters.is_some_and(|taken| taken.contains(g)));
            !alone && (is_whole(e) || e.direct.is_empty() || letters.is_none_or(|g| e.direct.iter().any(|d| !g.contains(d.as_str()))))
        })
        .map(|e| e.step)
        .collect()
}

/// Whether any entry of the document's history takes another back; without one, Undo and Redo go down the list.
pub(super) fn has_take_backs(doc: &DocState) -> bool {
    doc.history.undo.iter().chain(&doc.history.redo).any(|e| e.takes_back.is_some())
}

/// Where the newest step that Undo without `glyph` takes is in the undo list, and whether every entry above it takes
/// back that step or a newer one, so that going down the list to it is right.
pub(super) fn next_whole_undo(doc: &DocState) -> Option<(usize, bool)> {
    let live = live(doc.history.undo.iter());
    let at = doc.history.undo.iter().rposition(|e| live.contains(&e.step))?;
    let step = doc.history.undo.get(at)?.step;
    let clean = doc.history.undo.iter().skip(at + 1).filter_map(|e| e.takes_back.as_ref()).all(|t| t.step >= step);
    Some((at, clean))
}

/// Whether the next entry of the redo list is a step that Redo takes on its own, not what goes with the one before it.
pub(super) fn redo_starts_a_step(doc: &DocState) -> bool {
    let Some(next) = doc.history.redo.last() else { return true };
    next.takes_back.is_none() && live(doc.history.undo.iter().chain(doc.history.redo.iter().rev())).contains(&next.step)
}

/// Takes back the step at `index` of the undo list while older steps stay taken back above it: the glyphs they are
/// taken back for stay as they are. Returns the step's label.
pub(super) fn take_whole_step(s: &mut Session, at: usize, index: usize) -> Result<Arc<str>> {
    let doc = s.documents().get(at).ok_or(EngineError::NoDocument)?;
    let source = doc.history.undo.get(index).ok_or_else(gone)?;
    let (step, label, before_step) = (source.step, source.label.clone(), Arc::clone(&source.font));
    let (includes, filters) = (source.includes.clone(), source.filters.as_ref().map(FilterChange::reversed));
    let since = renames_from(doc, index);
    let mut restored = Font::clone(&before_step);
    for (above, e) in doc.history.undo.iter().enumerate().skip(index + 1) {
        let Some(t) = e.takes_back.as_ref().filter(|t| t.step < step) else { continue };
        // What it did besides glyphs, and for a step taken back whole its glyphs too.
        if (t.glyph.is_none() || parts_differ(&e.font, after(doc, above)))
            && let Some(next) = reapply(&restored, after(doc, above), &e.font, false)
        {
            restored = next;
        }
        let Some(name) = &t.glyph else { continue };
        let then = before_renames(&since, name);
        if let Some(glyph) = doc.font.glyph(name)
            && restored.glyph(&then).is_some()
        {
            let mut glyph = Glyph::clone(glyph);
            glyph.name.clone_from(&then);
            *restored.glyph_mut(&then)? = glyph;
        }
    }
    let renames: Arc<[Renamed]> = glyph_renames::reversed(&since).into();
    let includes = s.docs_mut().get_mut(at).ok_or(EngineError::NoDocument)?.includes.swap(&includes);
    let of = TakeBack { step, glyph: None, redo: false };
    let take = TakeBackStep { label: label.clone(), of, renames, includes, filters: filters.clone() };
    s.push_take_back(at, take, restored, &before_step)?;
    if let Some(filters) = filters {
        s.put_filters_back(&[filters])?;
    }
    Ok(label)
}
