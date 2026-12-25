//! Where each side of the window stands on the axes, and the letter it shows ([`Side`]).
//!
//! A side that shows Edit stands where its line in use does, and Edit itself is asked for that ([`Places::in_use`]). Every other
//! screen of a side stands at the side's own place, unless it is linked: then the place is that of the side [`Places::owner`]
//! names. The letter is always the side's own; linked sides follow each other by a call, never by comparing.
//!
//! | Wish | Call |
//! |---|---|
//! | The font where a side stands, and the letter there | [`Places::view_of`], [`Places::glyph_of`] |
//! | Another screen, link, arrangement: nobody's place jumps | [`Places::hand_over`] |
//! | Another place, for the strip and commands | [`Places::move_to`] |
//! | The canvas may have another line in use since | [`Places::note_line`] |

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use super::{EDIT, Places, Slot};
use crate::app::GlyphCraftApp;
use crate::places::edit::asked::{InUse, Wish};
use crate::places::shared::doc::Doc;
use crate::places::shared::scripts::first_letter;
use crate::places::shared::stand::Stand;
use crate::places::shared::store::View;

/// A number for going to a place on the axes. None is given twice.
pub(in crate::places) fn new_visit() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Where the screens of a side stand, and the letter they show. While Edit shows, both are what it said last
/// ([`Places::note_line`]).
#[derive(Clone, Debug)]
pub struct Side {
    /// Counts while the side owns its place ([`Places::owner`]).
    at: Stand,
    /// Which going to a place led there. Only [`Side::go`] changes either.
    visit: u64,
    pub glyph: Arc<str>,
    /// A person picked this one letter here, so that Edit opens it when one goes there by the bar.
    pub picked: bool,
}

impl Default for Side {
    fn default() -> Self {
        Side { at: Stand::default(), visit: new_visit(), glyph: "".into(), picked: false }
    }
}

impl Side {
    pub fn at(&self) -> &Stand {
        &self.at
    }

    /// The number of the going there ([`new_visit`]): somebody who goes elsewhere and back gets another one. A place that is
    /// carried along with a change of the font keeps it.
    pub fn visit(&self) -> u64 {
        self.visit
    }

    /// The side stands at `to`. `visit`: somebody went there; without it, the place was carried along.
    pub(in crate::places) fn go(&mut self, to: Stand, visit: Option<u64>) {
        (self.at, self.visit) = (to, visit.unwrap_or(self.visit));
    }

    /// The window read the font `doc` after `old`: the side stays inside it.
    pub fn read(&mut self, old: Option<&Rc<Doc>>, doc: &Doc) {
        match old.filter(|old| old.id == doc.id) {
            None => {
                self.go(Stand::home(&doc.font), Some(new_visit()));
                self.picked = false;
            }
            Some(old) if !Arc::ptr_eq(&old.font.masters, &doc.font.masters) || !old.font.axes.shares(&doc.font.axes) => {
                self.go(self.at.carried(&old.font, &doc.font), None);
            }
            Some(_) => {}
        }
        if doc.font.glyph(&self.glyph).is_none() {
            (self.glyph, self.picked) = (first_letter(doc).unwrap_or_else(|| "".into()), false);
        }
    }
}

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

    /// The side whose place counts for what shows on a side, `true` for the second. A side that shows Edit has its own, that of
    /// a line. Another one that is linked has none: it stands where the other side does if that shows Edit, else where the first
    /// one does. A side that shows nowhere for the moment (`Arrangement::bare`) counts as well, so that nothing changes hands
    /// when it is hidden.
    pub fn owner(&self, second: bool) -> bool {
        if self.second.is_none() {
            return false;
        }
        if !self.linked() || self.edits(second) { second } else { self.edits(!second) && !second }
    }

    /// The line in use in the Edit of a side, also while that is hidden. `None` while it has no lines of this font.
    pub(in crate::places) fn in_use(&self, second: bool) -> Option<InUse> {
        self.slot(second)?.made.get(EDIT)?.line(self.doc.as_ref()?)
    }

    /// The line whose place a side has.
    fn shown_line(&self, second: bool) -> Option<InUse> {
        self.in_use(second).filter(|_| self.edits(second))
    }

    /// The font where a side stands. `None` while none is open.
    pub fn view_of(&self, second: bool) -> Option<View> {
        self.view_at(&self.stand_of(second)?)
    }

    /// Whether a side goes to Edit from a screen to open the letter that was picked there, since `at` names nothing.
    pub(super) fn opens_pick(&self, second: bool, at: &Value) -> bool {
        let picked = self.slot(second).is_some_and(|slot| slot.place != EDIT && slot.side.picked);
        picked && !names(at) && !has(at, "line")
    }

    /// The font where a side stands once it shows `place` at `at` ([`Places::go_at`]) and nobody names a place on the axes. Edit
    /// goes on where it was left, unless it is to open something, or never showed in this font. A second side that is still to
    /// come begins where the first one stands.
    pub(in crate::places) fn view_there(&self, second: bool, place: &str, at: &Value) -> Option<View> {
        if self.slot(second).is_none() {
            return self.view_of(false);
        }
        let left = self.in_use(second).filter(|_| place == EDIT && !names(at) && !self.opens_pick(second, at));
        left.map_or_else(|| self.view_of(second), |line| self.view_at(&line.at))
    }

    /// The place of a side on the axes.
    pub(in crate::places) fn stand_of(&self, second: bool) -> Option<Stand> {
        let owner = self.owner(second);
        let line = self.shown_line(owner).map(|line| line.at);
        line.or_else(|| Some(self.slot(owner)?.side.at.clone()))
    }

    /// The letter of a side: in Edit the held one. That of the first side where there is no second.
    pub fn glyph_of(&self, second: bool) -> Arc<str> {
        let line = self.shown_line(second).and_then(|line| line.glyph);
        line.unwrap_or_else(|| Arc::clone(&self.slot(second).unwrap_or(&self.first).side.glyph))
    }

    /// The letter a side passes on to the one that is linked: in Edit the one in the line, also while another glyph is open inside
    /// it.
    fn letter_of(&self, second: bool) -> Arc<str> {
        self.shown_line(second).and_then(|line| line.letter).unwrap_or_else(|| self.glyph_of(second))
    }

    /// Notes what the Edit of a side says of its line in use. The side has that once another screen takes the place of Edit, and
    /// learns here that somebody went to another place, by its number.
    ///
    /// `visit`: the number that was given for this going already. `carried`: only the font changed since the last time.
    pub(super) fn note_line(&mut self, second: bool, visit: Option<u64>, carried: bool) {
        let Some(now) = self.shown_line(second) else { return };
        let Some(slot) = self.slot_mut(second) else { return };
        let visit = visit.or_else(|| (!carried && now.at != slot.side.at).then(new_visit));
        slot.side.go(now.at, visit);
        if let Some(glyph) = now.glyph {
            slot.side.glyph = glyph;
        }
    }

    /// Makes a change of what the window shows where, and has every side stand and show the letter it did before. A side that is
    /// new begins as the first one was. An Edit keeps what it had, whatever the screen in its place showed.
    pub(in crate::places) fn hand_over<R>(&mut self, change: impl FnOnce(&mut Places) -> R) -> R {
        let was = |places: &Places, second: bool| {
            let slot = places.slot(second)?;
            let visit = places.slot(places.owner(second))?.side.visit;
            // What Edit held is no pick of the screen after it.
            let picked = slot.side.picked && slot.place != EDIT;
            Some(Side { at: places.stand_of(second)?, visit, glyph: places.glyph_of(second), picked })
        };
        let (first, other) = (was(self, false), was(self, true));
        let out = change(self);
        let Some(first) = first.filter(|_| self.doc.is_some()) else { return out };
        // By which side it is: an arrangement makes both anew.
        if let Some(slot) = &mut self.second {
            slot.side = other.unwrap_or_else(|| first.clone());
        }
        self.first.side = first;
        for second in [false, true] {
            self.note_line(second, None, false);
        }
        out
    }

    /// Links the second side to the first one, or lets it stand by itself where it is. A screen takes the letter of the side it
    /// is linked to. Of two that show Edit, [`Places::pass_letter`] leads the second one.
    pub fn link(&mut self, on: bool) {
        self.hand_over(|places| {
            if let Some(setup) = &mut places.window.second {
                setup.linked = on;
            }
        });
        if on && self.second.is_some() {
            self.pass_to_screen(!self.edits(false) && self.edits(true));
        }
    }

    /// The screen on the other side goes over to the letter that the side `from` shows ([`Places::letter_of`]). `false` where that side shows Edit.
    fn pass_to_screen(&mut self, from: bool) -> bool {
        if self.edits(!from) {
            return false;
        }
        let picked = !self.edits(from) && self.slot(from).is_some_and(|slot| slot.side.picked);
        let glyph = self.letter_of(from);
        if let Some(other) = self.slot_mut(!from) {
            (other.side.glyph, other.side.picked) = (glyph, picked);
        }
        true
    }

    /// The other side goes over to the letter that the side `from` shows, if it is linked to it: an Edit where one of its lines
    /// has the letter.
    pub(super) fn pass_letter(&mut self, app: &mut GlyphCraftApp, from: bool) {
        if self.second.is_some() && self.linked() && !self.pass_to_screen(from) {
            self.lead(app, !from, Wish::Follow(self.letter_of(from)));
        }
    }

    /// The place of a side is `to` from now on. A line of Edit stays where it is.
    pub(super) fn stand_side(&mut self, second: bool, to: Stand) {
        let owner = self.owner(second);
        let to = match &self.doc {
            Some(doc) if !self.edits(owner) => to.settled(&doc.font),
            _ => return,
        };
        if let Some(slot) = self.slot_mut(owner) {
            slot.side.go(to, Some(new_visit()));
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
