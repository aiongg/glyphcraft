//! Where each side of the window stands on the axes, and the letter it shows.
//!
//! The state of the window has both, for each font and side ([`Desk`]), and changes them by the actions that are sent from here
//! and from [`Places::with_place`]. While a side shows Edit, they are those of its line in use, which the state has as well.
//!
//! | Wish | Call |
//! |---|---|
//! | The font where a side stands, and the letter there | [`Places::view_of`], [`Places::glyph_of`] |
//! | Another screen, link, arrangement: nobody's place jumps | [`Places::arranged`] after it |
//! | Another place, for the strip and commands | [`Places::move_to`] |
//! | The Edit of a linked side holds the letter that was picked on the other one | [`Places::go_with_linked`] |

use std::sync::Arc;

use glyphcraft_window::edit::{Edit, Waits};
use glyphcraft_window::{Action, Desk, Layout, Shown, State};
use serde_json::Value;

use super::{EDIT, GLYPHS, Places, Slot, notes};
use crate::app::GlyphCraftApp;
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

    /// The font where a side stands. `None` while none is open.
    pub fn view_of(&self, state: &State, second: bool) -> Option<View> {
        self.view_at(&self.stand_of(state, second)?)
    }

    /// Whether a side goes to Edit from a screen to open the letter that was picked there, since `at` names nothing.
    pub(super) fn opens_pick(&self, state: &State, second: bool, at: &Value) -> bool {
        let screen = self.slot(second).is_some_and(|slot| slot.place != EDIT);
        screen && self.desk(state, second).is_some_and(Desk::picked) && !names(at) && !has(at, "line")
    }

    /// The letter Edit opens as one comes from Glyphs to the panel Batch Edit: the panel is about all that is selected there only
    /// while Edit holds one of them. It is the letter that shows there, else the last one selected. `None` where `at` is for
    /// something else or names a letter itself.
    pub(super) fn leads_selection(&self, app: &GlyphCraftApp, at: &Value) -> Option<Arc<str>> {
        let asks = at.get("batch").and_then(Value::as_bool) == Some(true) && !names(at);
        if !asks || self.active().place != GLYPHS {
            return None;
        }
        let shown = self.glyph_of(&app.view.state, self.active_side());
        let selected = app.view.tabs().selected();
        selected.iter().find(|name| ***name == *shown).or(selected.last()).map(|name| Arc::from(name.as_str()))
    }

    /// The font where a side stands once it shows `place` at `at` ([`Places::go_at`]) and nobody names a place on the axes. Edit
    /// goes on where it was left, unless it is to open something, or never showed in this font. A second side that is still to
    /// come begins where the first one stands.
    pub(in crate::places) fn view_there(&self, state: &State, second: bool, place: &str, at: &Value) -> Option<View> {
        if self.slot(second).is_none() {
            return self.view_of(state, false);
        }
        let left = self.desk(state, second).and_then(Desk::edit).filter(|_| place == EDIT && !names(at) && !self.opens_pick(state, second, at));
        left.and_then(Edit::stand).map_or_else(|| self.view_of(state, second), |at| self.view_at(at))
    }

    /// The place of a side on the axes.
    pub fn stand_of(&self, state: &State, second: bool) -> Option<Stand> {
        let (at, font) = (self.desk(state, second)?.at(), &self.doc.as_ref()?.font);
        // The font that was read last can be from before a change that the state has heard of: a master is where it stands there.
        let there = at.master().and_then(|id| Stand::at_master(font, id));
        Some(there.unwrap_or_else(|| at.clone()))
    }

    /// The letter of a side: in Edit the held one. That of the first side where there is no second.
    pub fn glyph_of(&self, state: &State, second: bool) -> Arc<str> {
        self.desk(state, second).map_or_else(|| "".into(), |desk| Arc::clone(desk.glyph()))
    }

    /// Makes a change of what the window shows where, and has every side stand and show the letter it did before. A side that is
    /// new begins as the first one was. An Edit keeps what it had, whatever the screen in its place showed.
    pub(in crate::places) fn hand_over<R>(&mut self, app: &mut GlyphCraftApp, change: impl FnOnce(&mut Places) -> R) -> R {
        let out = change(self);
        self.arranged(app, false);
        out
    }

    /// Tells the state what the window shows where now. This alone writes `app.view.layout`. `links`: somebody linked the sides.
    pub(super) fn arranged(&mut self, app: &mut GlyphCraftApp, links: bool) {
        let layout = self.layout();
        let before = std::mem::replace(&mut app.view.layout, layout);
        let second_is_new = before.second.is_none() && layout.second.is_some();
        // The state lets go of the texts of a second side that is gone, but for those that a font refuses. That is said as the side goes
        // and before each save, and not whenever something else shows.
        let (refused, told) = if layout.second.is_none() { notes::give_second(app) } else { (Vec::new(), None) };
        if let Some(told) = told.filter(|_| before.second.is_some()) {
            notes::say(app, told);
        }
        app.act(&Action::Arranged { second_is_new, links, refused });
    }

    /// Links the second side to the first one, or lets it stand by itself where it is. The second side takes the letter of the first
    /// one, unless it alone shows Edit: then the first one takes its letter.
    pub fn link(&mut self, app: &mut GlyphCraftApp, on: bool) {
        if let Some(setup) = &mut self.window.second {
            setup.linked = on;
        }
        self.arranged(app, on);
        if on {
            [false, true].into_iter().for_each(|second| self.go_with_linked(app, second, None));
        }
    }

    /// The side that is linked to the screen `from` goes over to the letter that was picked there. Edit passes on its own letter by
    /// itself.
    pub(super) fn pass_letter(&self, app: &mut GlyphCraftApp, from: bool) {
        let (Some(doc), Some(desk)) = (&self.doc, self.desk(&app.view.state, from)) else { return };
        let action = Action::Glyph { doc: doc.id, second: from, glyph: Arc::clone(desk.glyph()), one: desk.picked(), passes: true };
        app.act(&action);
    }

    /// The letter of the linked side that waits for the texts of the Edit that a side shows.
    pub(super) fn letter_for(&self, state: &State, second: bool) -> Option<Arc<str>> {
        let edit = self.desk(state, second).filter(|_| self.edits(second))?.edit()?;
        if let Some(Waits::Letter(name)) = edit.waits() { Some(Arc::clone(name)) } else { None }
    }

    /// Has the Edit of a side hold the letter that waits there, where its texts are shaped, unless it is the one that waited `before`.
    pub(super) fn go_with_linked(&mut self, app: &mut GlyphCraftApp, second: bool, before: Option<Arc<str>>) {
        let waits = self.letter_for(&app.view.state, second);
        if waits.is_some() && waits != before {
            self.with_place(app, second, EDIT, |made, cx| made.go_with_linked(cx));
        }
    }

    /// A side whose letter the font does not have, as one of a font that shows for the first time, shows the first one. An Edit that
    /// has a letter says itself what it shows.
    pub(super) fn first_letters(&self, app: &mut GlyphCraftApp) {
        let Some(doc) = &self.doc else { return };
        for second in [false, true] {
            let Some(desk) = app.view.state.doc(doc.id).map(|state| state.desk(second)) else { continue };
            let named = self.edits(second) && desk.edit().and_then(Edit::glyph).is_some();
            if !named
                && doc.font.glyph(desk.glyph()).is_none()
                && let Some(glyph) = first_letter(doc)
            {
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
