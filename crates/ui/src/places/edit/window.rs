//! What Edit follows until its lines own their places: a letter, and a place in a row of weights ([`Led`]).
//!
//! Every side of the window has one. That of a side which shows Edit says where the side stands, also for a screen that is
//! linked beside it; that of a side whose Edit is hidden stays as it was left. No other screen has any use for it: it stands at
//! its own [`crate::places::frame::sides::Side`], and all it does comes in here through [`PlaceCx::move_to`] and
//! [`PlaceCx::hold`]. This module goes once a line moves by its name alone.

use std::rc::Rc;
use std::sync::Arc;

use egui::Id;
use glyphcraft_model::axes;
use serde_json::Value;

use super::layers;
use crate::app::GlyphCraftApp;
use crate::places::frame::Places;
use crate::places::shared::doc::Doc;
use crate::places::shared::scripts::first_letter;
use crate::places::shared::stand::{Stand, same};
use crate::places::shared::store::{Store, View};
use crate::places::shared::weights::{self, Beside, nearest_along};
use crate::places::{Ask, PlaceCx, put};

/// The letter and the weight that Edit follows.
#[derive(Clone, Debug, PartialEq)]
pub struct Focus {
    pub glyph: Arc<str>,
    /// The place in the row of [`Led::doc`]. Another row has another weight there: what is remembered of the weight goes by
    /// [`View::key`].
    pub weight: usize,
    /// Why it holds this letter at this weight, for a canvas that has several lines to show it in.
    pub why: Why,
    /// Counts the times a letter was asked for or a line taken into use, also where it had both already.
    pub asked: u64,
}

/// What last led it to a letter or a weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// A letter was asked for, at the weight it has since: in the Edit of this slot, or outside Edit.
    Letter(Option<Id>),
    /// A weight was chosen and no letter with it: on the strip, in a list of masters, in a field for an axis.
    Weight,
    /// A line in Edit was taken into use, which stands there.
    Line,
}

/// Where the Edit of a side stands.
#[derive(Clone)]
pub struct Led {
    pub focus: Focus,
    /// The font with the row of weights it stands in.
    pub doc: Rc<Doc>,
    /// Where that row stands on the other axes of the font.
    beside: Beside,
    /// The font whose lines this Edit has: the one it showed last, by [`Doc::id`].
    shown: u64,
    /// How it was left in that font, while the window has another one that Edit has not shown yet.
    away: Option<Box<Led>>,
}

/// The font of `doc` with the row that goes through `to`, and the weight there: a master's where `to` has one.
fn row_at(doc: &Rc<Doc>, to: &Stand) -> Option<(Rc<Doc>, usize)> {
    let drawn = |doc: &Doc| doc.weights.iter().position(|w| to.master().is_some() && w.drawn.as_deref() == to.master());
    let Some(along) = doc.along else { return Some((Rc::clone(doc), drawn(doc)?)) };
    let (beside, there) = doc.stand_at(to.values(), |beside| doc.standing(beside, &[]))?;
    let there = if *there.stands() == beside { there } else { doc.standing(&beside, &[]) };
    let weight = drawn(&there).or_else(|| nearest_along(&there.weights, axes::design_value(to.values(), along), along))?;
    Some((there, weight))
}

impl Led {
    /// `nothing`: what stands for a font.
    pub fn new(nothing: Rc<Doc>) -> Led {
        Led {
            focus: Focus { glyph: "".into(), weight: 0, why: Why::Weight, asked: 0 },
            doc: nothing,
            beside: Beside::default(),
            shown: 0,
            away: None,
        }
    }

    /// Whether it never had a font.
    pub fn is_new(&self) -> bool {
        self.doc.id == 0
    }

    /// Whether the lines of Edit are those of this font: it stands where it was left. Else it stands nowhere of its own.
    pub fn has_shown(&self, doc: &Doc) -> bool {
        self.shown == doc.id
    }

    /// Edit shows in this font.
    pub fn show(&mut self, doc: &Doc) {
        (self.shown, self.away) = (doc.id, None);
    }

    /// Begins at a letter and a place of the font `doc`.
    pub fn begin(&mut self, doc: &Rc<Doc>, glyph: &Arc<str>, at: &Stand) {
        self.focus.glyph = Arc::clone(glyph);
        let (there, weight) = row_at(doc, at).unwrap_or_else(|| (Rc::clone(doc), doc.start));
        self.focus.weight = weight;
        self.turn(there);
    }

    /// No font is open any more.
    pub fn forget(&mut self, nothing: &Rc<Doc>) {
        self.turn(Rc::clone(nothing));
        (self.focus.weight, self.away) = (0, None);
    }

    pub fn view(&self, store: &Rc<Store>) -> View {
        View { doc: Rc::clone(&self.doc), weight: self.focus.weight, store: Rc::clone(store) }
    }

    /// Goes to the row of `doc`.
    fn turn(&mut self, doc: Rc<Doc>) {
        (self.beside, self.doc) = (doc.stands().clone(), doc);
    }

    /// Takes the weight in passing ([`Doc::passing`]) out of the row once it is not held.
    pub fn pass(&mut self) {
        if Some(self.focus.weight) != self.doc.passing
            && let Some(axis) = self.doc.along.and_then(|along| self.doc.font.axes.get(along))
        {
            self.beside.remove(&axis.tag);
        }
    }

    /// The window read the font `now`: the held letter and weight stay inside it. An Edit that is hidden while other fonts
    /// come and go is as it was left once its own one is back.
    pub fn read(&mut self, now: &Rc<Doc>) {
        if self.doc.id != now.id {
            let left = self.away.take().or_else(|| (self.shown == self.doc.id).then(|| Box::new(self.clone())));
            match left {
                Some(left) if left.doc.id == now.id => *self = *left,
                left => self.away = left,
            }
        }
        let old = Rc::clone(&self.doc);
        if old.id != now.id {
            self.beside.clear();
        } else if let Some(beside) = self.moved(now) {
            // The drawing one holds went to another width: the row goes along.
            self.beside = beside;
        }
        self.doc = now.standing(&self.beside, std::slice::from_ref(&old));
        self.go_on(&old);
    }

    /// Where the row is to stand when the drawing held in it moved on the other axes.
    fn moved(&self, now: &Doc) -> Option<Beside> {
        let (old, font) = (&self.doc, &now.font);
        if Arc::ptr_eq(&old.font.masters, &font.masters) || !Arc::ptr_eq(&old.font.axes, &font.axes) {
            return None;
        }
        let id = old.weights.get(self.focus.weight)?.drawn.as_ref()?;
        let (was, now) = (old.font.master(id).ok()?, font.master(id).ok()?);
        let elsewhere = |i: usize| Some(i) != old.along && (axes::design_value(&was.location, i) - axes::design_value(&now.location, i)).abs() > 1e-6;
        (0..font.axes.len()).any(elsewhere).then(|| weights::beside(font, old.along, &now.location))
    }

    /// What was held in the row of `old` goes on being held in the new one, wherever the weight stands now. In a font that was
    /// opened it is the weight that begins.
    fn go_on(&mut self, old: &Doc) {
        let (doc, focus) = (&self.doc, &mut self.focus);
        if old.id != doc.id {
            focus.weight = doc.start;
        } else if !Rc::ptr_eq(&old.weights, &doc.weights)
            && let Some(held) = old.weights.get(focus.weight)
        {
            let as_heavy = if doc.stands_as(old) { None } else { held.across(&doc.weights, doc.along) };
            let drawn = doc.weights.iter().position(|w| w.drawn.is_some() && w.drawn == held.drawn);
            focus.weight = drawn.or(as_heavy).or_else(|| held.again(&doc.weights)).unwrap_or(doc.start);
        }
        focus.weight = focus.weight.min(doc.weights.len().saturating_sub(1));
        if doc.font.glyph(&focus.glyph).is_none() {
            focus.glyph = first_letter(doc).unwrap_or_else(|| "".into());
        }
    }
}

impl PlaceCx<'_> {
    /// [`PlaceCx::hold`] of a letter where Edit stands beside this screen or is it.
    pub(in crate::places) fn lead_letter(&mut self, name: &str) {
        self.note(Why::Letter((self.place == super::DEF.id).then_some(self.slot)));
        if *self.focus.glyph != *name {
            self.end();
            self.focus.glyph = name.into();
        }
        if self.edits {
            self.glyph = Arc::clone(&self.focus.glyph);
        }
    }

    /// [`PlaceCx::move_to`] where the place is that of a line. A place outside of the row is gone to after this call.
    pub(in crate::places) fn lead_line(&mut self, to: Stand) {
        let row = Rc::clone(&self.view.doc.weights);
        let drawn = || row.iter().position(|w| to.master().is_some() && w.drawn.as_deref() == to.master());
        let there = || row.iter().position(|w| !w.location.is_empty() && same(&w.location, to.values()));
        if let Some(weight) = drawn().or_else(there) {
            self.hold_weight(weight);
        } else if !to.values().is_empty() {
            self.end();
            self.asks.push(Ask::Stand(to));
        }
    }

    fn note(&mut self, why: Why) {
        (self.focus.why, self.focus.asked) = (why, self.focus.asked.wrapping_add(1));
    }

    /// [`PlaceCx::hold_view`] of a line in Edit that is taken into use: nobody asked for the held letter there or chose the
    /// weight for another line.
    pub(in crate::places::edit) fn hold_line(&mut self, view: &View) {
        self.note(Why::Line);
        self.hold_view(view);
    }

    /// Holds a weight of the row, by its place there. [`PlaceCx::view`] is at that weight from then on.
    pub(in crate::places::edit) fn hold_weight(&mut self, weight: usize) {
        if self.focus.weight != weight && weight < self.view.doc.weights.len() {
            self.end();
            (self.focus.weight, self.view.weight) = (weight, weight);
        }
    }

    /// The font with its row of weights at `beside` ([`Doc::standing`]), the row taken from one of `known` where it can be.
    pub(in crate::places::edit) fn standing(&self, beside: &Beside, known: &[Rc<Doc>]) -> Rc<Doc> {
        self.view.doc.standing(beside, known)
    }

    /// Holds the weight of `view`, whose row may stand at another place on the axes: the row of the window goes there at once.
    /// What is read and changed through [`PlaceCx::view`] from then on is of that weight, in the same pass too. It takes no view
    /// of [`PlaceCx::view_at`], whose row can have a place that no other has.
    pub(in crate::places::edit) fn hold_view(&mut self, view: &View) {
        if view.doc.id != self.view.doc.id {
            return;
        }
        let doc = self.standing(view.doc.stands(), std::slice::from_ref(&view.doc));
        // A place in the row is one of that row only.
        let same = Rc::ptr_eq(&doc.weights, &view.doc.weights).then_some(view.weight);
        let weight = same.or_else(|| view.weight()?.again(&doc.weights)).unwrap_or(doc.start);
        if doc.stands_as(&self.view.doc) {
            return self.hold_weight(weight);
        }
        self.end();
        self.view.doc = doc;
        (self.focus.weight, self.view.weight) = (weight, weight);
    }

    /// [`PlaceCx::hold_view`] of a weight the person chose: a drawn one shows its own drawing of the letter, and none between
    /// the weights.
    pub(in crate::places::edit) fn choose_view(&mut self, view: &View) {
        if let Some(id) = view.weight().and_then(|weight| weight.drawn.clone()) {
            layers::show_own(self, &id);
        }
        self.hold_view(view);
    }
}

/// How Edit was led before a call ([`Places::led_back`]).
pub(in crate::places) struct Before {
    asked: u64,
    weight: usize,
    glyph: Arc<str>,
}

impl Before {
    pub fn of(focus: &Focus) -> Before {
        Before { asked: focus.asked, weight: focus.weight, glyph: Arc::clone(&focus.glyph) }
    }
}

/// What a call left behind ([`Places::led_back`]).
pub(in crate::places) struct After {
    /// The letter that was asked for in it, which is asked for where the row goes after it.
    pub letter: Option<Why>,
    /// Edit holds another letter, or one that was asked for: another place alone is no news for a linked screen.
    pub held: bool,
}

impl Places {
    /// A call in the side `second`, or in a screen linked beside it, led its Edit to `focus` in the row of `doc`.
    pub(in crate::places) fn led_back(&mut self, second: bool, mut focus: Focus, doc: Rc<Doc>, before: &Before) -> After {
        let Some(slot) = self.slot_mut(second) else { return After { letter: None, held: false } };
        let turned = !slot.led.doc.stands_as(&doc);
        let weighed = turned || focus.weight != before.weight;
        let asked = focus.asked != before.asked;
        if weighed && !asked {
            focus.why = Why::Weight;
        }
        // A letter that was asked for in this call is asked for where the row goes after it.
        let letter = Some(focus.why).filter(|why| asked && matches!(why, Why::Letter(_)));
        let held = asked || focus.glyph != before.glyph;
        slot.led.focus = focus;
        if turned {
            slot.led.turn(doc);
        }
        if weighed || held {
            self.share_line(second);
        }
        After { letter, held }
    }

    /// Two Edits that are linked follow one letter and weight: the other one takes those of the side `second`.
    fn share_line(&mut self, second: bool) {
        if !self.linked() || !self.edits(second) || !self.edits(!second) {
            return;
        }
        let Some(led) = self.slot(second).map(|slot| slot.led.clone()) else { return };
        if let Some(other) = self.slot_mut(!second) {
            other.led = Led { shown: other.led.shown, away: other.led.away.take(), ..led };
        }
    }

    /// Two Edits were linked: the second one follows what the first one holds. Its lines go nowhere for this.
    pub(in crate::places) fn join_lines(&mut self) {
        // Each side counted for itself.
        let counted = self.second.as_ref().map_or(0, |slot| slot.led.focus.asked);
        let focus = &mut self.first.led.focus;
        (focus.why, focus.asked) = (Why::Line, focus.asked.max(counted).wrapping_add(1));
        self.share_line(false);
    }

    /// Has the row that the Edit of a side stands in go to `to`, and holds the weight there. One between the others is in the
    /// row while it is held. `letter`: the letter was asked for there.
    pub(in crate::places) fn stand(&mut self, app: &mut GlyphCraftApp, second: bool, to: &Stand, letter: Option<Why>) {
        self.settle(app);
        self.read(app);
        let Some(slot) = self.slot_mut(second) else { return };
        let led = &mut slot.led;
        let to = to.clone().settled(&led.doc.font);
        let Some((there, weight)) = row_at(&led.doc, &to) else { return };
        if !there.stands_as(&led.doc) || weight != led.focus.weight {
            (led.focus.weight, led.focus.why) = (weight, Why::Weight);
            led.turn(there);
        }
        if let Some(why) = letter {
            led.focus.why = why;
        }
        self.share_line(second);
    }

    /// Has the Edit of a side stand at `to` before it opens at `at`, which then says the weight that is held there.
    pub(in crate::places) fn stand_for(&mut self, app: &mut GlyphCraftApp, second: bool, to: &Stand, at: &mut Value) {
        self.stand(app, second, to, None);
        if let Some(slot) = self.slot(second) {
            put(at, "weight", slot.led.focus.weight);
        }
    }
}
