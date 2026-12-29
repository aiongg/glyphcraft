//! What an undo step changed itself, and the steps that take another one back, for Undo per glyph.
//!
//! An edit is noted before the composites, linked metrics and spaced marks follow it, so a glyph that only followed
//! is not among a step's own.

use std::collections::BTreeSet;
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, GlyphTable, Renamed};

use crate::clock::same_but_last_change;
use crate::filter_steps::FilterChange;
use crate::include_files::IncludeTexts;
use crate::spacing_state::SpacingState;
use crate::{DocState, EngineError, Result, Session};

/// An entry of the undo list that takes an older step back for one glyph or as a whole, or does that again.
#[derive(Clone, Debug)]
pub struct TakeBack {
    /// The number of the older step.
    pub step: u64,
    /// The glyph, by the name it had when this entry was made; `None` for all the step changed.
    pub glyph: Option<String>,
    /// It does the step again.
    pub redo: bool,
    /// The number of the entry that Redo without `glyph` took away again by making this one.
    pub cancels: Option<u64>,
    /// How the step was taken back: all it changed, not the glyph's drawing alone. Redo goes the same way.
    pub whole: bool,
    /// A glyph's or Font Info's own Redo made this entry, which leaves Redo without `glyph` nothing to take away.
    pub own_redo: bool,
}

/// The edits made since the last step was recorded.
#[derive(Clone, Debug, Default)]
pub struct StepScope {
    direct: BTreeSet<String>,
    whole: bool,
    told: bool,
    unnoted: bool,
    made_in: Option<String>,
}

/// The two glyphs differ in more than their names.
pub fn drawn_differently(a: &Arc<Glyph>, b: &Arc<Glyph>) -> bool {
    if Arc::ptr_eq(a, b) {
        return false;
    }
    if a.name == b.name {
        return a != b;
    }
    let mut a = Glyph::clone(a);
    a.name.clone_from(&b.name);
    a != **b
}

/// The same glyph names in the same order.
fn same_names(a: &Font, b: &Font) -> bool {
    let (a, b) = (a.glyphs.as_arcs(), b.glyphs.as_arcs());
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.name == b.name)
}

/// The names of the glyphs that differ, that came or that went between `before` and `after`.
fn differing<'a>(before: &'a Font, after: &'a Font) -> impl Iterator<Item = &'a String> {
    let new = after.glyphs.iter().filter(|g| before.glyph(&g.name).is_none_or(|b| !Arc::ptr_eq(b, g) && b != *g));
    let gone = before.glyphs.iter().filter(|g| after.glyph(&g.name).is_none());
    new.chain(gone).map(|g| &g.name)
}

impl DocState {
    /// Says that the font was changed past [`Session::edit`]: the next step counts as font-wide, with every glyph
    /// that differs.
    pub fn note_unnoted_change(&mut self) {
        self.scope.unnoted = true;
    }
}

impl StepScope {
    /// Notes the edit that leads from `before` to `after`.
    pub(crate) fn add(&mut self, before: &Font, after: &Font, renamed: bool, made_in: Option<&str>) {
        self.told = true;
        self.made_in = made_in.map(str::to_string);
        if renamed || !same_names(before, after) {
            self.whole = true;
            self.direct.extend(differing(before, after).cloned());
            return;
        }
        let mut rest = after.clone();
        rest.glyphs = before.glyphs.clone();
        self.whole |= !rest.same_as(before);
        let pairs = before.glyphs.as_arcs().iter().zip(after.glyphs.as_arcs());
        let changed: Vec<(&Arc<Glyph>, &Arc<Glyph>)> = pairs.filter(|(a, b)| !Arc::ptr_eq(a, b) && a != b).collect();
        // A code point that went from one glyph to another cannot be taken back in one of them alone.
        let lost: BTreeSet<u32> = changed.iter().flat_map(|(a, b)| a.unicodes.iter().filter(|c| !b.unicodes.contains(c))).copied().collect();
        self.whole |= changed.iter().any(|(a, b)| b.unicodes.iter().any(|c| !a.unicodes.contains(c) && lost.contains(c)));
        self.direct.extend(changed.into_iter().map(|(_, b)| b.name.clone()));
    }

    /// The glyphs the step from `before` to `after` changed itself, and whether it changed more than glyphs. A step
    /// no edit was noted for changed more, as far as anybody knows.
    pub(crate) fn take(&mut self, before: &Font, after: &Font) -> (Arc<[String]>, bool, Option<String>) {
        let mut scope = std::mem::take(self);
        // No edit says which glyphs a step like this is about, so it is about all that differ.
        let unnoted = !scope.told || scope.unnoted || !same_names(before, after);
        if unnoted {
            scope.direct.extend(differing(before, after).cloned());
        }
        let changed = |name: &String| match (before.glyph(name), after.glyph(name)) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b) && a != b,
            _ => true,
        };
        (scope.direct.into_iter().filter(changed).collect(), scope.whole || unnoted, scope.made_in)
    }
}

/// `next` with the glyph of `before_step` wherever a glyph the take-back changed is equal to it but for its date: a
/// composite that only followed gets its old place from the upkeep, which leaves it the date of the change.
fn with_dates_of(before_step: &Font, current: &Font, next: Arc<Font>) -> Arc<Font> {
    let older = |glyph: &Arc<Glyph>| {
        let untouched = current.glyphs.get(&glyph.name).is_some_and(|now| Arc::ptr_eq(now, glyph));
        before_step.glyphs.get(&glyph.name).filter(|was| !untouched && !Arc::ptr_eq(was, glyph) && same_but_last_change(was, glyph))
    };
    if !next.glyphs.as_arcs().iter().any(|glyph| older(glyph).is_some()) {
        return next;
    }
    let mut font = Font::clone(&next);
    font.glyphs = GlyphTable::from_glyphs(next.glyphs.as_arcs().iter().map(|glyph| older(glyph).unwrap_or(glyph).clone()).collect());
    Arc::new(font)
}

/// An entry that takes back or does again an older step ([`Session::push_take_back`]).
pub struct TakeBackStep {
    /// The older step's label.
    pub label: Arc<str>,
    pub of: TakeBack,
    /// The glyphs the entry renames.
    pub renames: Arc<[Renamed]>,
    /// The included files it puts back.
    pub includes: IncludeTexts,
    /// The filters on the computer it puts back.
    pub filters: Option<FilterChange>,
}

impl Session {
    /// Makes `restored` the font of the document at `at`, with what follows from the change brought up to date, as a new
    /// step that takes an older one back. The font `before_step` or the saved one stands in for an equal result, so that
    /// a document taken back to its file is unmodified. Returns the new step's number.
    pub fn push_take_back(&mut self, at: usize, step: TakeBackStep, restored: Font, before_step: &Arc<Font>) -> Result<u64> {
        let data = self.glyph_data_of(self.documents().get(at).ok_or(EngineError::NoDocument)?)?;
        let (doc_id, current) = self.documents().get(at).map(|d| (d.id, Arc::clone(&d.font))).ok_or(EngineError::NoDocument)?;
        let mut links = self.slot_mut::<SpacingState>().take_links(doc_id);
        let restored = crate::link_follow::kept_in_line(&mut links, &current, before_step, restored, &data)
            .map_err(|e| EngineError::Disabled("edit.undo".into(), format!("the metrics keys cannot be followed: {e}")));
        let restored = restored.and_then(|font| Ok(font.check_changed(&current).map(|()| Arc::new(font))?));
        let restored = match restored {
            Ok(font) => font,
            Err(e) => {
                self.slot_mut::<SpacingState>().keep_links(doc_id, links);
                return Err(e);
            }
        };
        let mut upkeep = std::mem::take(&mut self.upkeep);
        let followed = match self.docs.get_mut(at) {
            Some(doc) => {
                super::realigned(&step.label, &current, &restored, &data, (&mut links, (doc_id, &self.stated)), &mut doc.ids, None, &mut upkeep, None)
            }
            None => Err(EngineError::NoDocument),
        };
        self.upkeep = upkeep;
        self.slot_mut::<SpacingState>().keep_links(doc_id, links);
        let next = with_dates_of(before_step, &current, followed?.unwrap_or(restored));
        self.record_take_back(at, step, next, before_step)
    }

    /// [`Session::push_take_back`] for a font of the history itself, which is put back as it is.
    pub fn push_exact_take_back(&mut self, at: usize, step: TakeBackStep, font: Arc<Font>) -> Result<u64> {
        let before = Arc::clone(&font);
        self.record_take_back(at, step, font, &before)
    }

    fn record_take_back(&mut self, at: usize, step: TakeBackStep, mut next: Arc<Font>, before_step: &Arc<Font>) -> Result<u64> {
        let budget = self.undo_budget();
        let doc_id = self.documents().get(at).ok_or(EngineError::NoDocument)?.id;
        let current = self.documents().get(at).map(|d| Arc::clone(&d.font)).ok_or(EngineError::NoDocument)?;
        let doc = self.docs.get_mut(at).ok_or(EngineError::NoDocument)?;
        if next.same_as(&doc.saved) {
            next = Arc::clone(&doc.saved);
        } else if next.same_as(before_step) {
            next = Arc::clone(before_step);
        }
        let revision = doc.revision;
        doc.font = next;
        doc.bump_revision();
        crate::text_session::follow_glyphs(doc, &current, &step.renames);
        doc.note_renames(&step.renames);
        let number = crate::undo_steps::next_number();
        let dropped = super::push_numbered(doc, number, step.label, current, revision, Arc::clone(&step.renames), budget);
        if let Some(entry) = doc.history.undo.last_mut() {
            entry.one_edit = true;
            entry.whole = false;
            entry.includes = step.includes;
            entry.filters = step.filters;
            entry.takes_back = Some(step.of);
            entry.made_in = None;
        }
        self.font_changes.renamed(doc_id, &step.renames);
        if let Some(dropped) = dropped {
            self.note_dropped(dropped);
        }
        Ok(number)
    }
}
