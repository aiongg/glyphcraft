//! What happened to a document's undo steps, for a host that keeps something of its own for each step: a window keeps
//! what was selected before and after it (`crates/editing/src/past.rs`).
//!
//! Every step has a number ([`HistoryEntry::step`]) that it keeps while undo and redo move it between the two lists, and
//! that no other step gets. A document lists what happened to its steps ([`DocState::step_changes`]). The list is rolled
//! back with the document, so a command that fails is not in it; previews make no steps.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::{DocState, History, HistoryEntry};

/// Most entries a document keeps for its readers; the oldest go first. One undo of a thousand steps makes a thousand.
const MAX_CHANGES: usize = 4_096;

/// What happened to an undo step, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepChange {
    /// A change of the document made it.
    Made(u64),
    Undone(u64),
    Redone(u64),
    /// The step made after it joined it, and is no step any more.
    FoldedInto(u64),
    /// It was taken back and can't be redone.
    Withdrawn(u64),
}

/// The changes of a document's steps, oldest first, each with its place: a number that only grows, over all documents.
#[derive(Clone, Debug, Default)]
pub(crate) struct StepLog {
    changes: Vec<(u64, StepChange)>,
    /// The place of the last entry that was dropped, 0 for none.
    dropped: u64,
}

impl StepLog {
    pub(crate) fn note(&mut self, change: StepChange) {
        self.changes.push((next_number(), change));
        let extra = self.changes.len().saturating_sub(MAX_CHANGES);
        if let Some((place, _)) = self.changes.drain(..extra).next_back() {
            self.dropped = place;
        }
    }
}

/// A number for a step or a place in a list of changes. The counter is the process's and only grows, so a number that was
/// rolled back is not given again.
pub(crate) fn next_number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl DocState {
    /// What happened to the undo steps after place `after` (0: all that is kept), oldest first, each with its place.
    pub fn step_changes(&self, after: u64) -> &[(u64, StepChange)] {
        let changes = &self.steps.changes;
        changes.get(changes.partition_point(|(place, _)| *place <= after)..).unwrap_or_default()
    }

    /// The place of the last thing that happened to the undo steps, 0 while nothing did.
    pub fn last_step_change(&self) -> u64 {
        self.steps.changes.last().map_or(self.steps.dropped, |(place, _)| *place)
    }

    /// Whether some of what happened after place `after` is no longer kept.
    pub fn step_changes_lost(&self, after: u64) -> bool {
        self.steps.dropped > after
    }
}

impl History {
    /// Whether the undo or the redo list has step `step`.
    pub fn has_step(&self, step: u64) -> bool {
        // Steps are made at the end of the undo list and undone from there: their numbers grow in it and fall in the other.
        let found = |list: &[HistoryEntry], falls: bool| {
            list.binary_search_by(|entry| if falls { step.cmp(&entry.step) } else { entry.step.cmp(&step) }).is_ok()
        };
        found(&self.undo, false) || found(&self.redo, true)
    }
}
