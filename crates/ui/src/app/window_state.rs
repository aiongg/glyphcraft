//! The one door to what the window shows of the open fonts ([`State`]): [`GlyphCraftApp::act`].
//!
//! `app.view.state` is read everywhere and written here alone. What an action needs beside the state is what the window shows
//! where (`app.view.layout`, which the places say in one function) and the font it is for.
//!
//! | What | Where |
//! |---|---|
//! | What each action does | `glyphcraft_window` |
//! | What a person or a command does with the tabs that show | [`GlyphCraftApp::tab`] |
//! | What a person or a command selects in the drawing | [`GlyphCraftApp::select`] and its neighbours |
//! | A changed font, whoever changed it, in front or not | [`changed`], from [`super::carry::follow`] |
//! | A font that was opened or closed | [`meet`], from there as well |
//!
//! [`State`]: glyphcraft_window::State

use std::sync::Arc;

use glyphcraft_engine::DocState;
use glyphcraft_engine::font_changes::{ChangeKind, FontChange};
use glyphcraft_window::tabs::TabAct;
use glyphcraft_window::{Action, Change, DocId, Facts, reduce};

use super::{GlyphCraftApp, carry};
use crate::canvas::tools::apply;
use crate::shell::tabs::{self, Was};

impl GlyphCraftApp {
    /// Does `action`. Whether anything is another now.
    pub(crate) fn act(&mut self, action: &Action) -> bool {
        let of = document(action);
        // What a person does is meant for the font as it is now: the state hears first what became of it.
        if let Some(doc) = of.filter(|_| !tells_of_font(action))
            && (self.session.has_font_changes() || self.view.state.doc(doc).is_none() && self.document(doc).is_some())
        {
            carry::follow(self);
        }
        let front = self.view.tab_views.document();
        let selects = matches!(action, Action::Tabs { act: TabAct::Select { .. }, .. });
        if matches!(action, Action::Tabs { doc, .. } if front == Some(*doc)) && !selects {
            // What is selected is left as it is now.
            apply::follow(self);
        }
        let was = Was::of(&self.view);
        let doc = of.and_then(|doc| self.document(doc));
        // Only what is open inside a letter asks for the glyph data.
        let asks = matches!(action, Action::Edit { .. } | Action::Changed { .. });
        let data = doc.filter(|_| asks).and_then(|doc| self.session.glyph_data_of(doc).ok());
        let facts = Facts {
            layout: self.view.layout,
            font: doc.map(|doc| &*doc.font),
            data: data.as_deref(),
            font_step: doc.map_or(0, |doc| self.font_step(doc)),
        };
        let Some(state) = reduce(&self.view.state, action, &facts) else { return false };
        self.view.state = state;
        match action {
            Action::Tabs { doc, .. } if front == Some(*doc) => {
                if !selects {
                    tabs::changed(self, &was);
                }
                apply::moved(self, &was);
            }
            // [`carry::follow`] sees to what is selected, after the last change.
            Action::Changed { doc, .. } if front == Some(*doc) => tabs::changed(self, &was),
            Action::Closed { .. } => tabs::forget_gone(&mut self.view),
            _ => {}
        }
        true
    }

    /// The state hears what became of the fonts, so that it can be read for them as they are now.
    pub(crate) fn hear(&mut self) {
        if self.session.has_font_changes() {
            carry::follow(self);
        }
    }

    /// Does `act` with the tabs that show. Whether anything is another now.
    pub(crate) fn tab(&mut self, act: TabAct) -> bool {
        // The session can be another one than the window began with.
        if self.view.tab_views.document().is_none_or(|doc| self.document(doc).is_none()) {
            tabs::follow_document(self);
        }
        self.view.tab_views.document().is_some_and(|doc| self.act(&Action::Tabs { doc, act }))
    }

    fn document(&self, id: DocId) -> Option<&DocState> {
        self.session.documents().iter().find(|doc| doc.id == id)
    }

    /// The number of the newest undo step of a font, 0 for none: where a step of the texts stands among the font's. A change that a
    /// place has open counts with the number it will have: it ends before anything else is done.
    pub(crate) fn font_step(&self, doc: &DocState) -> u64 {
        let front = self.session.active().is_some_and(|active| active.id == doc.id);
        let open = self.session.interaction_step().filter(|_| front && self.change_open);
        open.unwrap_or_else(|| doc.history.undo.last().map_or(0, |step| step.step))
    }
}

fn document(action: &Action) -> Option<DocId> {
    match action {
        Action::Opened { doc, .. }
        | Action::Closed { doc }
        | Action::Go { doc, .. }
        | Action::Glyph { doc, .. }
        | Action::Texts { doc, .. }
        | Action::Edit { doc, .. }
        | Action::Tabs { doc, .. }
        | Action::Changed { doc, .. } => Some(*doc),
        Action::Arranged { .. } | Action::EditGoesOver => None,
    }
}

fn tells_of_font(action: &Action) -> bool {
    matches!(action, Action::Opened { .. } | Action::Closed { .. } | Action::Changed { .. })
}

/// The state gets the fonts that were opened, and lets go of those that were closed. Gives the ones that are new: they are there as
/// they are now, so what became of them before is nothing to tell.
pub(super) fn meet(app: &mut GlyphCraftApp) -> Vec<DocId> {
    let open: Vec<DocId> = app.session.documents().iter().map(|doc| doc.id).collect();
    let closed: Vec<DocId> = app.view.state.documents().filter(|doc| !open.contains(doc)).collect();
    for doc in closed {
        app.act(&Action::Closed { doc });
    }
    let new: Vec<DocId> = open.into_iter().filter(|doc| app.view.state.doc(*doc).is_none()).collect();
    for doc in &new {
        app.act(&Action::Opened { doc: *doc, first: no_letter() });
    }
    new
}

/// The state hears what became of a font.
pub(crate) fn changed(app: &mut GlyphCraftApp, change: &FontChange) {
    let renames = change.renames.iter().map(|renamed| (renamed.from.to_string(), renamed.to.to_string())).collect();
    let change_of = Change {
        before: Arc::clone(&change.before),
        after: Arc::clone(&change.after),
        renames,
        open: change.kind == ChangeKind::Preview,
        first: no_letter(),
    };
    app.act(&Action::Changed { doc: change.document, change: change_of });
}

/// The letter that a side begins with is known once the font shows, which has its letters in order then
/// (`Places::first_letters`).
fn no_letter() -> Arc<str> {
    "".into()
}

#[cfg(test)]
#[path = "window_state_tests.rs"]
mod tests;
