//! Where each side of the window stands on the axes, and the letter it shows ([`Side`]).
//!
//! A side that shows Edit stands where its line does. Every other screen of a side stands at the side's own place, unless it
//! is linked: then the place is that of the side [`Places::owner`] names. The letter is always the side's own; linked sides
//! follow each other by a call, never by comparing.
//!
//! | Wish | Call |
//! |---|---|
//! | The font where a side stands, and the letter there | [`Places::view_of`], [`Places::glyph_of`] |
//! | Another screen, link, arrangement: nobody's place jumps | [`Places::hand_over`] |
//! | Another place, for the strip and commands | [`Places::move_to`] |

use std::rc::Rc;
use std::sync::Arc;

use serde_json::Value;

use super::{Places, Slot};
use crate::app::GlyphCraftApp;
use crate::places::edit;
use crate::places::shared::doc::Doc;
use crate::places::shared::scripts::first_letter;
use crate::places::shared::stand::Stand;
use crate::places::shared::store::View;

/// Where the screens of a side stand, but for Edit, and the letter they show.
#[derive(Clone, Debug)]
pub struct Side {
    /// Counts while the side owns its place ([`Places::owner`]) and does not show Edit.
    pub at: Stand,
    pub glyph: Arc<str>,
    /// A person picked this one letter here, so that Edit opens it when one goes there by the bar.
    pub picked: bool,
}

impl Default for Side {
    fn default() -> Self {
        Side { at: Stand::default(), glyph: "".into(), picked: false }
    }
}

impl Side {
    /// The window read the font `doc` after `old`: the side stays inside it.
    pub fn read(&mut self, old: Option<&Rc<Doc>>, doc: &Doc) {
        match old.filter(|old| old.id == doc.id) {
            None => (self.at, self.picked) = (Stand::home(&doc.font), false),
            Some(old) if !Arc::ptr_eq(&old.font.masters, &doc.font.masters) || !Arc::ptr_eq(&old.font.axes, &doc.font.axes) => {
                self.at = self.at.carried(&old.font, &doc.font);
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

/// How a side stood before a change of the window.
struct Was {
    side: Side,
    edited: bool,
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
        self.slot(second).is_some_and(|slot| slot.place == edit::DEF.id)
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

    /// The font where a side stands. `None` while none is open.
    pub fn view_of(&self, second: bool) -> Option<View> {
        let owner = self.owner(second);
        let slot = self.slot(owner)?;
        if !self.edits(owner) {
            return self.view_at(&slot.side.at);
        }
        self.doc.as_ref().map(|_| slot.led.view(&self.store))
    }

    /// Whether a side goes to Edit from a screen to open the letter that was picked there, since `at` names nothing.
    pub(super) fn opens_pick(&self, second: bool, at: &Value) -> bool {
        let picked = self.slot(second).is_some_and(|slot| slot.place != edit::DEF.id && slot.side.picked);
        picked && !names(at) && !has(at, "line")
    }

    /// The font where a side stands once it shows `place` at `at` ([`Places::go_at`]) and nobody names a place on the axes. Edit
    /// goes on where it was left, unless it is to open something, or never showed in this font. A second side that is still to
    /// come begins where the first one stands.
    pub(in crate::places) fn view_there(&self, second: bool, place: &str, at: &Value) -> Option<View> {
        let doc = self.doc.as_ref()?;
        let Some(slot) = self.slot(second) else { return self.view_of(false) };
        let left = place == edit::DEF.id && slot.led.has_shown(doc) && !names(at) && !self.opens_pick(second, at);
        if left { Some(slot.led.view(&self.store)) } else { self.view_of(second) }
    }

    /// The place of a side on the axes.
    pub(in crate::places) fn stand_of(&self, second: bool) -> Option<Stand> {
        let owner = self.owner(second);
        if self.edits(owner) { self.view_of(second)?.weight().map(Stand::of) } else { Some(self.slot(owner)?.side.at.clone()) }
    }

    /// The letter of a side: in Edit the held one. That of the first side where there is no second.
    pub fn glyph_of(&self, second: bool) -> Arc<str> {
        let slot = self.slot(second).unwrap_or(&self.first);
        Arc::clone(if slot.place == edit::DEF.id { &slot.led.focus.glyph } else { &slot.side.glyph })
    }

    /// Makes a change of what the window shows where, and has every side stand and show the letter it did before. A side that is
    /// new begins as the first one was. An Edit keeps what it had, whatever the screen in its place showed.
    pub(in crate::places) fn hand_over<R>(&mut self, change: impl FnOnce(&mut Places) -> R) -> R {
        let was = |places: &Places, second: bool| {
            let slot = places.slot(second)?;
            let side = Side { at: places.stand_of(second)?, glyph: places.glyph_of(second), picked: slot.side.picked };
            Some(Was { side, edited: slot.place == edit::DEF.id })
        };
        let (first, other) = (was(self, false), was(self, true));
        let out = change(self);
        let (Some(doc), Some(first)) = (self.doc.clone(), first) else { return out };
        // By which side it is: an arrangement makes both anew.
        let sides = [(Some(&mut self.first), &first), (self.second.as_mut(), other.as_ref().unwrap_or(&first))];
        for (slot, own) in sides.into_iter().filter_map(|(slot, own)| Some((slot?, own))) {
            let edits = slot.place == edit::DEF.id;
            if slot.led.is_new() || (edits && !slot.led.has_shown(&doc)) {
                slot.led.begin(&doc, &own.side.glyph, &own.side.at);
            }
            if edits {
                slot.led.show(&doc);
            } else {
                // What Edit held is no pick of this screen's.
                slot.side = Side { picked: own.side.picked && !own.edited, ..own.side.clone() };
            }
        }
        out
    }

    /// Links the second side to the first one, or lets it stand by itself where it is.
    pub fn link(&mut self, on: bool) {
        self.hand_over(|places| {
            if let Some(setup) = &mut places.window.second {
                setup.linked = on;
            }
        });
        if !on || self.second.is_none() {
            return;
        }
        if self.edits(false) && self.edits(true) {
            self.join_lines();
            return;
        }
        for second in [false, true] {
            let owner = self.owner(second);
            if owner != second {
                self.pass_letter(owner);
            }
        }
    }

    /// The other side goes over to the letter that the side `from` shows, if it is linked to it and shows no Edit.
    pub(super) fn pass_letter(&mut self, from: bool) {
        if !self.linked() || self.edits(!from) {
            return;
        }
        let picked = !self.edits(from) && self.slot(from).is_some_and(|slot| slot.side.picked);
        let glyph = self.glyph_of(from);
        if let Some(other) = self.slot_mut(!from) {
            (other.side.glyph, other.side.picked) = (glyph, picked);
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
            slot.side.at = to;
        }
    }

    /// The strip or a key is about to lead the place of a side, which a linked one shares.
    pub(in crate::places) fn leads(&mut self, app: &mut GlyphCraftApp, second: bool) {
        self.with(app, second, |made, _| made.led());
        // An Edit has lines of its own.
        if self.linked() && !self.edits(!second) {
            self.with(app, !second, |made, _| made.led());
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
