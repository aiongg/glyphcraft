//! What became of a document's font, for a host that remembers something of its own by a name or a place in the font: a
//! window has rows picked and tabs open.
//!
//! Each change is told once, whole: the font before and after, the glyphs it renamed, what happened to the undo steps. A
//! command is one change of each document it changed, with all its steps and what the engine brings in line after it. While
//! an interaction is open each preview is told from the font it began from, and [`ChangeKind::Commit`] or
//! [`ChangeKind::Cancel`] ends them: a host works each of them out from what it had at the beginning. A command that fails
//! tells nothing.
//!
//! The list holds fonts, so only a host that asked for it has one ([`Session::report_font_changes`]).

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_model::{Font, Renamed};

use crate::undo_steps::StepChange;
use crate::{DocState, Session, glyph_renames::GlyphRenames};

/// Most changes kept for a host that does not take them; past it the newest two of a document become one.
const MAX_CHANGES: usize = 1_024;

/// Which way a change went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// Anything new: a command, or what a host did itself.
    Edit,
    Undo,
    Redo,
    /// An open interaction shows `after`; `before` is the font it began from.
    Preview,
    /// The interaction ended and its last preview stays; `before` is the font it began from.
    Commit,
    /// The interaction ended and the font is the one it began from, before and after.
    Cancel,
}

/// One change of one document's font.
#[derive(Clone, Debug)]
pub struct FontChange {
    pub document: u64,
    pub before: Arc<Font>,
    pub after: Arc<Font>,
    /// The glyphs with another name in `after`. One that is in neither list of names was removed or is new.
    pub renames: Arc<[Renamed]>,
    /// One edit made it, or it is the undo or redo of a step one edit made. An entry of a list that has another value then is
    /// the same entry. After several edits, and whenever it is not known, it can have been removed and another one added.
    pub one_edit: bool,
    /// What happened to the undo steps, oldest first; none for a preview.
    pub steps: Vec<StepChange>,
    pub kind: ChangeKind,
}

impl FontChange {
    /// `doc` has a new font, made of `before` with `renames`. `steps`: the place of the last thing that had happened to its
    /// steps before that ([`DocState::last_step_change`]).
    pub(crate) fn made(doc: &DocState, before: Arc<Font>, renames: Arc<[Renamed]>, steps: u64) -> FontChange {
        let steps: Vec<StepChange> = doc.step_changes(steps).iter().map(|(_, change)| *change).collect();
        let one_edit = match steps.as_slice() {
            [StepChange::Made(step) | StepChange::Undone(step) | StepChange::Redone(step)] => {
                // The step the change is about is the last one of its list.
                let newest = [doc.history.undo.last(), doc.history.redo.last()];
                newest.into_iter().flatten().any(|entry| entry.step == *step && entry.one_edit)
            }
            _ => false,
        };
        FontChange { document: doc.id, before, after: Arc::clone(&doc.font), renames, one_edit, steps, kind: ChangeKind::Edit }
    }

    /// The interaction on `doc` ended, and it has the font again that it had at the beginning.
    pub(crate) fn cancelled(doc: &DocState) -> FontChange {
        let font = || Arc::clone(&doc.font);
        FontChange {
            document: doc.id,
            before: font(),
            after: font(),
            renames: Arc::default(),
            one_edit: false,
            steps: Vec::new(),
            kind: ChangeKind::Cancel,
        }
    }
}

/// What a host that asked for it is told of.
#[derive(Debug, Default)]
pub(crate) struct Changes {
    /// The changes nobody took yet.
    list: Option<Vec<FontChange>>,
    /// The glyphs the running command renamed, by document id, over all its steps.
    renamed: HashMap<u64, GlyphRenames>,
}

impl Changes {
    pub(crate) fn wanted(&self) -> bool {
        self.list.is_some()
    }

    pub(crate) fn begin_command(&mut self) {
        self.renamed.clear();
    }

    /// The running command renamed glyphs of `document`, also by taking a step back or making it again.
    pub(crate) fn renamed(&mut self, document: u64, renames: &[Renamed]) {
        if self.wanted() && !renames.is_empty() {
            self.renamed.entry(document).or_default().add(renames);
        }
    }

    pub(crate) fn note(&mut self, change: FontChange) {
        let Some(list) = &mut self.list else { return };
        let full = list.len() >= MAX_CHANGES;
        if let Some(last) = list.last_mut().filter(|last| last.document == change.document) {
            // Each preview starts from the same font, so the last one says it all.
            if last.kind == ChangeKind::Preview && change.kind == ChangeKind::Preview {
                *last = change;
                return;
            }
            let open = |kind| matches!(kind, ChangeKind::Preview | ChangeKind::Commit | ChangeKind::Cancel);
            if full && !open(last.kind) && !open(change.kind) {
                let mut renames = GlyphRenames::of(&last.renames);
                renames.add(&change.renames);
                last.after = change.after;
                last.renames = renames.pairs();
                last.steps.extend(change.steps);
                last.one_edit = false;
                last.kind = ChangeKind::Edit;
                return;
            }
        }
        list.push(change);
    }
}

impl Session {
    /// From now on the session lists what becomes of the fonts, for [`Session::take_font_changes`].
    pub fn report_font_changes(&mut self) {
        if !self.font_changes.wanted() {
            self.font_changes.list = Some(Vec::new());
        }
    }

    /// Whether [`Session::take_font_changes`] has something to tell.
    pub fn has_font_changes(&self) -> bool {
        self.font_changes.list.as_ref().is_some_and(|list| !list.is_empty())
    }

    /// What became of the fonts since the last call, oldest first, also of documents that were closed since. Nothing for a
    /// host that never called [`Session::report_font_changes`].
    pub fn take_font_changes(&mut self) -> Vec<FontChange> {
        self.font_changes.list.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Tells what a command, or an edit a host made itself, made of the documents, which were `before` it.
    pub(crate) fn tell_changes(&mut self, kind: ChangeKind, before: &[DocState]) {
        if !self.font_changes.wanted() {
            return;
        }
        for doc in &self.docs {
            let Some(old) = before.iter().find(|old| old.id == doc.id).filter(|old| !Arc::ptr_eq(&old.font, &doc.font)) else { continue };
            let renames = self.font_changes.renamed.get(&doc.id).map(GlyphRenames::pairs).unwrap_or_default();
            let change = FontChange::made(doc, Arc::clone(&old.font), renames, old.last_step_change());
            self.font_changes.note(FontChange { kind, ..change });
        }
    }
}
