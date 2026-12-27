//! Changes of the filters that are kept on the computer, as undo steps of the document they were made in. The settings hold
//! these filters, not the font: a step says which list it puts back, and which list must be there for that. Another window
//! may have changed them since; then they stay as they are.

use std::sync::Arc;

use glyphcraft_glyphquery::Filter;

use crate::settings::Reserved;
use crate::{DocState, Result, Session, push_undo};

/// The filters before and after a step.
#[derive(Clone, Debug)]
pub struct FilterChange {
    /// The list the step puts back.
    pub put: Arc<Vec<Filter>>,
    /// The list the step takes the place of.
    pub there: Arc<Vec<Filter>>,
}

impl FilterChange {
    /// What takes this step back.
    pub fn reversed(&self) -> FilterChange {
        FilterChange { put: Arc::clone(&self.there), there: Arc::clone(&self.put) }
    }

    /// This change with a later one: one step for both.
    pub fn with_later(self, later: FilterChange) -> FilterChange {
        FilterChange { put: self.put, there: later.there }
    }

    fn approx_bytes(&self) -> usize {
        serde_json::to_vec(&*self.put).map_or(0, |text| text.len())
    }
}

/// Gives the newest undo step the filters it puts back.
pub fn note(doc: &mut DocState, change: FilterChange) {
    if let Some(step) = doc.history.undo.last_mut() {
        step.approx_bytes = step.approx_bytes.saturating_add(change.approx_bytes());
        step.filters = Some(change);
    }
}

impl Session {
    /// The filters changed from `before` to `after`, which the settings have now: a step of the active document, or part of the
    /// one the running batch makes. Without a document there is nothing to undo it in.
    pub fn filters_changed(&mut self, label: &str, before: Vec<Filter>, after: Vec<Filter>) {
        if before == after {
            return;
        }
        let change = FilterChange { put: Arc::new(before), there: Arc::new(after) };
        let budget = self.undo_budget();
        let Some(doc) = self.active.and_then(|i| self.docs.get_mut(i)) else { return };
        let (font, revision) = (Arc::clone(&doc.font), doc.revision);
        let mut dropped = None;
        match &mut self.batch {
            Some(batch) => {
                batch.changed(doc.id, font, revision, &[]);
                if let Some(of) = batch.before.iter_mut().find(|b| b.doc == doc.id) {
                    of.filters = Some(match of.filters.take() {
                        Some(earlier) => earlier.with_later(change),
                        None => change,
                    });
                }
            }
            None => {
                dropped = push_undo(doc, label.into(), font, revision, Arc::default(), budget);
                note(doc, change);
            }
        }
        doc.bump_revision();
        if let Some(dropped) = dropped {
            self.note_dropped(dropped);
        }
    }

    /// Puts the filters of `changes` back, one after the other. False when one found other filters than it left, and so left
    /// those alone.
    pub fn put_filters_back(&mut self, changes: &[FilterChange]) -> Result<bool> {
        let mut all = true;
        for change in changes {
            if crate::cmd::font_view::stored_filters(self)? == *change.there {
                self.settings_mut().set_reserved(Reserved::Filters, &*change.put)?;
            } else {
                all = false;
            }
        }
        Ok(all)
    }
}
