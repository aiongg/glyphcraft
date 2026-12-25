//! What the old window shows, and how Edit goes along when a command or a tool goes elsewhere in it.
//!
//! The canvas one draws on is that of the old window, which has a letter and a master of its own. The places write both
//! ([`super::point`]) and never read them to learn where they stand themselves. What somebody else does there comes back at one
//! place: around each message the app applies ([`watch`], [`go_along`]). A difference is one going to a letter or a place, for the
//! side that has the canvas. What the places write meanwhile is none ([`note`]), and neither is another font in front.

use std::sync::Arc;

use glyphcraft_window::State;

use super::Places;
use crate::app::GlyphCraftApp;
use crate::places::shared::stand::Stand;
use crate::places::shared::store::View;
use crate::shell::masters;

/// What the old window shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    doc: Option<u64>,
    /// Font View is in front, and no letter.
    pub(super) font_view: bool,
    glyph: Option<String>,
    master: Option<String>,
}

impl Shown {
    pub(in crate::places) fn of(app: &GlyphCraftApp) -> Shown {
        Shown {
            doc: app.session.active().map(|doc| doc.id),
            font_view: app.view.tabs().font_view_shows(),
            glyph: app.session.font().ok().and_then(|font| masters::shown_glyph(font, &app.view)).map(|glyph| glyph.name.clone()),
            master: app.view.tab().master.clone(),
        }
    }

    /// Whether the letter `glyph` shows, in the master `master`.
    pub(in crate::places) fn is(&self, glyph: &str, master: Option<&str>) -> bool {
        !self.font_view && self.glyph.as_deref() == Some(glyph) && self.master.as_deref() == master
    }
}

/// A message is about to be applied. `false` inside another one: the outermost looks for all of them.
pub(crate) fn watch(app: &mut GlyphCraftApp) -> bool {
    if app.places.is_none() || app.watched.is_some() {
        return false;
    }
    app.watched = Some(Shown::of(app));
    true
}

/// A place wrote what the old window shows: that is nothing to go along with.
pub(in crate::places) fn note(app: &mut GlyphCraftApp) {
    if app.watched.is_some() {
        app.watched = Some(Shown::of(app));
    }
}

/// The message is over. `watches`: what [`watch`] said before it.
pub(crate) fn go_along(app: &mut GlyphCraftApp, watches: bool) {
    if watches {
        let _ = go(app);
    }
}

/// Edit goes to what the message brought to the old window. `false` when it did not: another font came to the front, Font View did,
/// or no Edit was at the letter before.
fn go(app: &mut GlyphCraftApp) -> bool {
    let (Some(before), now) = (app.watched.take(), Shown::of(app)) else { return true };
    if now == before {
        return true;
    }
    if now.doc != before.doc || now.font_view {
        return false;
    }
    let Some(mut places) = app.places.take() else {
        log::warn!("the old window went to {now:?} while the places were lent out");
        return false;
    };
    places.read(app);
    let went = places.follow_canvas(app, &before, &now);
    app.places = Some(places);
    went
}

/// Has Edit go along now with what the message that runs did so far, for the rest of it ([`go`]).
pub(super) fn catch_up(app: &mut GlyphCraftApp) -> bool {
    if app.watched.is_none() {
        return true;
    }
    let went = go(app);
    app.watched = Some(Shown::of(app));
    went
}

impl Places {
    /// The side one draws in: of two that show Edit the one used last, which has the canvas.
    pub(super) fn side_that_draws(&self) -> Option<bool> {
        let active = self.active_side();
        let draws = |second: &bool| self.slot(*second).and_then(|slot| slot.made.get(slot.place)).is_some_and(|place| place.follows_canvas());
        [active, !active].into_iter().find(draws)
    }

    /// The side whose Edit goes to a letter that a command opens, and has the view in numbers: the one that has the keys, else the
    /// one beside.
    pub(super) fn side_that_edits(&self) -> Option<bool> {
        let active = self.active_side();
        if self.edits(active) { Some(active) } else { (self.other(active) == Some(super::EDIT)).then_some(!active) }
    }

    /// Whether the canvas was pointed at what a side shows. Else it is behind, and what a command did there says nothing.
    fn was_pointed(&self, state: &State, second: bool, shown: &Shown) -> bool {
        let view = self.view_of(state, second);
        let Some(weight) = view.as_ref().and_then(View::weight) else { return false };
        // Between two masters any may be there.
        shown.is(&self.glyph_of(state, second), weight.drawn.as_deref().or(shown.master.as_deref()))
    }

    /// A command took the canvas from `before` to `now`: Edit goes to the letter, whatever tool is on, and while one draws to the
    /// master that are others now. It may have begun at the letter chosen in the place beside Edit ([`super::take_old_window`]) or
    /// in Font View. `false` when Edit has no part in it.
    fn follow_canvas(&mut self, app: &mut GlyphCraftApp, before: &Shown, now: &Shown) -> bool {
        let Some(second) = self.side_that_edits() else { return false };
        if !before.font_view && ![second, self.active_side()].into_iter().any(|side| self.was_pointed(&app.view.state, side, before)) {
            return false;
        }
        let (Some(view), held) = (self.view_of(&app.view.state, second), self.glyph_of(&app.view.state, second)) else { return false };
        let Some(weight) = view.weight() else { return false };
        let draws = self.side_that_draws() == Some(second);
        let font = Arc::clone(&view.doc.font);
        // The canvas goes to something else by itself when its letter or master is taken out.
        let left = before.font_view || (now.glyph != before.glyph && before.glyph.as_deref().is_some_and(|name| font.glyph(name).is_some()));
        let glyph = now.glyph.as_deref().filter(|name| left && **name != *held && font.glyph(name).is_some());
        let left = draws && now.master != before.master && before.master.as_deref().is_none_or(|id| font.master(id).is_ok());
        let master = now.master.as_deref().filter(|id| left && weight.drawn.is_some() && weight.drawn.as_deref() != Some(*id));
        let to = master.and_then(|id| Stand::at_master(&font, id));
        self.with(app, second, |_, cx| match (glyph, to) {
            (Some(name), Some(to)) => cx.hold_at(&Arc::from(name), to),
            (Some(name), None) => cx.hold(name),
            (None, Some(to)) => cx.move_to(to),
            (None, None) => {}
        });
        true
    }
}

#[cfg(test)]
mod tests;
