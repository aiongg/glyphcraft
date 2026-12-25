//! Where each side of the window stands on the axes, and the letter it shows.
//!
//! The state of the window has both, for each font and side ([`Desk`]), and changes them by the actions that are sent from here
//! and from [`Places::with_place`]. Edit has its texts itself: what it says of its line in use ([`Places::in_use`]) is told to the
//! state each time it may have changed ([`Places::note_line`]).
//!
//! | Wish | Call |
//! |---|---|
//! | The font where a side stands, and the letter there | [`Places::view_of`], [`Places::glyph_of`] |
//! | Another screen, link, arrangement: nobody's place jumps | [`Places::hand_over`] |
//! | Another place, for the strip and commands | [`Places::move_to`] |
//! | The canvas may have another line in use since | [`Places::note_line`] |

use std::sync::Arc;

use glyphcraft_window::{Action, Desk, Layout, Shown, State};
use serde_json::Value;

use super::{EDIT, Places, Slot};
use crate::app::GlyphCraftApp;
use crate::places::edit::asked::{InUse, Wish};
use crate::places::shared::scripts::first_letter;
use crate::places::shared::stand::Stand;
use crate::places::shared::store::View;

fn has(at: &Value, key: &str) -> bool {
    at.get(key).is_some_and(|value| !value.is_null())
}

/// Whether `at` names what Edit is to open.
pub(super) fn names(at: &Value) -> bool {
    ["glyph", "pair", "glyphs"].into_iter().any(|key| has(at, key))
}

impl Places {
    pub(in crate::places) fn slot(&self, second: bool) -> Option<&Slot> {
        if second { self.second.as_ref() } else { Some(&self.first) }
    }

    pub(in crate::places) fn slot_mut(&mut self, second: bool) -> Option<&mut Slot> {
        if second { self.second.as_mut() } else { Some(&mut self.first) }
    }

    /// Whether a side shows Edit.
    pub(in crate::places) fn edits(&self, second: bool) -> bool {
        self.slot(second).is_some_and(|slot| slot.place == EDIT)
    }

    /// The side the keys go to, `true` for the second.
    pub fn active_side(&self) -> bool {
        self.on_second && self.second.is_some()
    }

    /// What the window shows where. A side that shows nowhere for the moment (`Arrangement::bare`) counts as well, so that nothing
    /// changes hands when it is hidden.
    pub(super) fn layout(&self) -> Layout {
        let shown = |slot: &Slot| if slot.place == EDIT { Shown::Edit } else { Shown::Screen };
        Layout { first: shown(&self.first), second: self.second.as_ref().map(shown), linked: self.linked() }
    }

    /// The side whose place counts for what shows on a side ([`Layout::owner`]), `true` for the second.
    pub fn owner(&self, second: bool) -> bool {
        self.layout().owner(second)
    }

    /// What the state has of a side in the font that shows: of the first one where there is no second. `None` while no font is open.
    pub(in crate::places) fn desk<'a>(&self, state: &'a State, second: bool) -> Option<&'a Desk> {
        Some(state.doc(self.doc.as_ref()?.id)?.desk(second && self.second.is_some()))
    }

    /// The line in use in the Edit of a side, also while that is hidden. `None` while it has no lines of this font.
    pub(in crate::places) fn in_use(&self, second: bool) -> Option<InUse> {
        self.slot(second)?.made.get(EDIT)?.line(self.doc.as_ref()?)
    }

    /// The font where a side stands. `None` while none is open.
    pub fn view_of(&self, state: &State, second: bool) -> Option<View> {
        self.view_at(&self.stand_of(state, second)?)
    }

    /// Whether a side goes to Edit from a screen to open the letter that was picked there, since `at` names nothing.
    pub(super) fn opens_pick(&self, state: &State, second: bool, at: &Value) -> bool {
        let screen = self.slot(second).is_some_and(|slot| slot.place != EDIT);
        screen && self.desk(state, second).is_some_and(Desk::picked) && !names(at) && !has(at, "line")
    }

    /// The font where a side stands once it shows `place` at `at` ([`Places::go_at`]) and nobody names a place on the axes. Edit
    /// goes on where it was left, unless it is to open something, or never showed in this font. A second side that is still to
    /// come begins where the first one stands.
    pub(in crate::places) fn view_there(&self, state: &State, second: bool, place: &str, at: &Value) -> Option<View> {
        if self.slot(second).is_none() {
            return self.view_of(state, false);
        }
        let left = self.in_use(second).filter(|_| place == EDIT && !names(at) && !self.opens_pick(state, second, at));
        left.map_or_else(|| self.view_of(state, second), |line| self.view_at(&line.at))
    }

    /// The place of a side on the axes.
    pub(in crate::places) fn stand_of(&self, state: &State, second: bool) -> Option<Stand> {
        let (at, font) = (self.desk(state, second)?.at(), &self.doc.as_ref()?.font);
        // The font that was read last can be from before a change that the state has heard of: a master is where it stands there.
        let there = at.master().and_then(|id| Stand::at_master(font, id));
        Some(there.unwrap_or_else(|| at.clone()))
    }

    /// The letter of a side: in Edit the held one. That of the first side where there is no second.
    pub fn glyph_of(&self, state: &State, second: bool) -> Arc<str> {
        self.desk(state, second).map_or_else(|| "".into(), |desk| Arc::clone(desk.glyph()))
    }

    /// The letter a side passes on to the one that is linked: in Edit the one in the line, also while another glyph is open inside
    /// it.
    fn letter_of(&self, state: &State, second: bool) -> Arc<str> {
        let line = self.in_use(second).filter(|_| self.edits(second));
        line.and_then(|line| line.letter).unwrap_or_else(|| self.glyph_of(state, second))
    }

    /// Tells the state what the Edit that a side shows says of its line in use.
    ///
    /// `visit`: the number that was given for this going already. `carried`: only the font changed since the last time.
    pub(super) fn note_line(&self, app: &mut GlyphCraftApp, second: bool, visit: Option<u64>, carried: bool) {
        let (Some(now), Some(doc)) = (self.in_use(second).filter(|_| self.edits(second)), &self.doc) else { return };
        app.act(&Action::Line { doc: doc.id, second, at: now.at, glyph: now.glyph, visit, carried });
    }

    /// Makes a change of what the window shows where, and has every side stand and show the letter it did before. A side that is
    /// new begins as the first one was. An Edit keeps what it had, whatever the screen in its place showed.
    pub(in crate::places) fn hand_over<R>(&mut self, app: &mut GlyphCraftApp, change: impl FnOnce(&mut Places) -> R) -> R {
        self.note_lines(app);
        let out = change(self);
        self.arranged(app, false);
        out
    }

    fn note_lines(&self, app: &mut GlyphCraftApp) {
        [false, true].into_iter().for_each(|second| self.note_line(app, second, None, false));
    }

    /// Tells the state what the window shows where now. This alone writes `app.view.layout`. `links`: somebody linked the sides.
    pub(super) fn arranged(&self, app: &mut GlyphCraftApp, links: bool) {
        let layout = self.layout();
        let before = std::mem::replace(&mut app.view.layout, layout);
        let second_is_new = before.second.is_none() && layout.second.is_some();
        app.act(&Action::Arranged { second_is_new, links });
        self.note_lines(app);
    }

    /// Links the second side to the first one, or lets it stand by itself where it is. A screen takes the letter of the side it
    /// is linked to. Of two that show Edit, [`Places::pass_letter`] leads the second one.
    pub fn link(&mut self, app: &mut GlyphCraftApp, on: bool) {
        self.note_lines(app);
        if let Some(setup) = &mut self.window.second {
            setup.linked = on;
        }
        self.arranged(app, on);
        // Of two sides the first one leads, unless the second alone shows Edit.
        let from = !self.edits(false) && self.edits(true);
        if on && self.second.is_some() && !self.edits(!from) {
            self.pass_letter(app, from);
        }
    }

    /// The other side goes over to the letter that the side `from` shows, if it is linked to it: an Edit where one of its lines
    /// has the letter.
    pub(super) fn pass_letter(&mut self, app: &mut GlyphCraftApp, from: bool) {
        if self.second.is_none() || !self.linked() {
            return;
        }
        let (Some(doc), Some(desk)) = (&self.doc, self.desk(&app.view.state, from)) else { return };
        let (doc, one, glyph) = (doc.id, desk.picked(), self.letter_of(&app.view.state, from));
        if self.edits(!from) {
            self.lead(app, !from, Wish::Follow(glyph));
        } else {
            app.act(&Action::Glyph { doc, second: !from, glyph, one, passes: false });
        }
    }

    /// A side whose letter the font does not have, as one of a font that shows for the first time, shows the first one.
    pub(super) fn first_letters(&self, app: &mut GlyphCraftApp) {
        let Some(doc) = &self.doc else { return };
        for second in [false, true] {
            let shows = app.view.state.doc(doc.id).is_some_and(|state| doc.font.glyph(state.desk(second).glyph()).is_some());
            if !shows && let Some(glyph) = first_letter(doc) {
                app.act(&Action::Glyph { doc: doc.id, second, glyph, one: false, passes: false });
            }
        }
    }

    /// The place of a side is `to` from now on. A line of Edit stays where it is.
    pub(super) fn stand_side(&self, app: &mut GlyphCraftApp, second: bool, to: Stand) {
        let owner = self.owner(second);
        if let Some(doc) = self.doc.as_ref().filter(|_| !self.edits(owner)) {
            app.act(&Action::Go { doc: doc.id, second: owner, to, visit: None });
        }
    }

    /// A side goes to another place on the axes: the line in use where the place is that of one.
    pub fn move_to(&mut self, app: &mut GlyphCraftApp, second: bool, to: Stand) {
        self.settle(app);
        self.with(app, second, |_, cx| cx.move_to(to));
    }
}

#[cfg(test)]
mod tests;
