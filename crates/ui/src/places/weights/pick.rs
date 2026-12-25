//! What is selected in Masters: a master, a style, or a drawing of the glyph.
//!
//! What the window marks, what Properties writes to, what Open opens and what Delete, Duplicate, Rename and Calculate act on
//! are one thing. That is so because [`Chosen`] is the one place it is kept in, and because the functions here are the only
//! ones that read it:
//!
//! | Wish | Call |
//! |---|---|
//! | The row of the list in front that is marked, for all that acts on a row | [`Weights::marked`] |
//! | What Properties shows and writes to | [`Weights::shown`] |
//! | Where that row lies, for opening it | [`Weights::place_of_row`] |
//! | The drawing that is selected in the views of a glyph and of a word | [`Weights::chosen_drawing`], by way of [`super::selected`] |
//! | Select a row and go there, or keep the marked one | [`Weights::pick_row`], [`Weights::keep`] |
//!
//! A pick names the thing itself. It counts in the font it was made in, and until one goes to another place on the axes
//! ([`PlaceCx::visit`]): who comes back later has picked nothing. Beside an Edit that this screen is linked to one can pick a
//! thing without going there, so it need not lie where one stands. With nothing picked it is what lies where one stands
//! ([`standing`]).

use std::sync::Arc;

use glyphcraft_model::{Font, Instance};

use super::lists::{Listing, Pick, Tab};
use super::{Mode, Weights, family};
use crate::places::PlaceCx;
use crate::places::properties::Thing;
use crate::places::shared::doc::Doc;
use crate::places::shared::stand::Stand;
use crate::places::shared::weights::Weight;

/// What a person picked.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum What {
    /// A master, by its id.
    Master(String),
    /// A style, by its place among the instances of the font it is read with. [`Chosen::carry`] goes along with it from one
    /// state of the font to the next, so it is never the place it had before.
    Style(usize),
    /// A drawing in the views of a glyph and of a word. The place says which one it is, so it stays selected when one draws or
    /// deletes it. `layer` is what it had then, for a glyph that has two drawings of its own at one place.
    Drawing { place: Stand, layer: Option<String> },
}

impl What {
    fn of(row: &Pick) -> What {
        match row {
            Pick::Master(id) => What::Master(id.clone()),
            Pick::Style(i) => What::Style(*i),
        }
    }

    /// The same thing once the font `before` became `now`. `None` when it is gone, or nothing tells which one it is.
    fn carried(&self, before: &Font, now: &Font) -> Option<What> {
        match self {
            What::Master(id) => now.master(id).is_ok().then(|| self.clone()),
            What::Style(i) => followed(&before.instances, &now.instances, *i).map(What::Style),
            What::Drawing { place, layer } => Some(What::Drawing { place: place.carried(before, now), layer: layer.clone() }),
        }
    }
}

/// The place in `list` of the one that `is` says, if there is one only.
fn only(list: &[Instance], is: impl Fn(&Instance) -> bool) -> Option<usize> {
    let mut found = list.iter().enumerate().filter(|(_, one)| is(one)).map(|(i, _)| i);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// Where the style at the place `i` of `before` stands in `now`. Few formats give a style an id. Without one it is, in this
/// order: the one at the same place, where no other style changed; the only equal one; the only one with its name. `None`
/// when none of these tells which one it is.
fn followed(before: &Arc<Vec<Instance>>, now: &Arc<Vec<Instance>>, i: usize) -> Option<usize> {
    let own = before.get(i)?;
    if Arc::ptr_eq(before, now) {
        return Some(i);
    }
    // One that is like another says nothing, in either font.
    let known = |is: &dyn Fn(&Instance) -> bool| only(before, is).and_then(|_| only(now, is));
    if own.id.is_some() && only(before, |one| one.id == own.id).is_some() {
        return only(now, |one| one.id == own.id);
    }
    let others_stay = before.len() == now.len() && before.iter().zip(now.iter()).enumerate().all(|(nth, (a, b))| nth == i || a == b);
    if others_stay {
        return Some(i);
    }
    known(&|one| one == own).or_else(|| known(&|one| !own.name.trim().is_empty() && one.name == own.name))
}

/// The one thing that is picked, if there is one. Only [`Chosen::set`] picks, and only [`Chosen::now`] says what is picked.
#[derive(Default)]
pub(super) struct Chosen {
    one: Option<One>,
}

struct One {
    doc: u64,
    /// The going to a place on the axes it was picked in.
    visit: u64,
    /// The font once no change was open, and what was picked as that font has it. Each preview of a change starts from there.
    began: (Arc<Font>, What),
    /// The font that was read last, and the thing as that one has it.
    now: (Arc<Font>, Option<What>),
}

impl Chosen {
    /// `what` of the font that shows is picked, where one stands. Whoever goes somewhere with it goes there first.
    pub(super) fn set(&mut self, what: What, cx: &PlaceCx<'_>) {
        let (doc, font) = (&cx.view.doc, &cx.view.doc.font);
        self.one = Some(One { doc: doc.id, visit: cx.visit(), began: (Arc::clone(font), what.clone()), now: (Arc::clone(font), Some(what)) });
    }

    /// What is picked, while it counts: in its font, and as long as one stays where it was picked.
    pub(super) fn now(&self, cx: &PlaceCx<'_>) -> Option<&What> {
        let one = self.one.as_ref()?;
        let doc = &cx.view.doc;
        let counts = one.doc == doc.id && one.visit == cx.visit() && Arc::ptr_eq(&one.now.0, &doc.font);
        one.now.1.as_ref().filter(|_| counts)
    }

    /// The window read the font `doc`: the pick goes along with its thing. One that is gone, or is no longer told from others,
    /// is no pick when Undo brings it back. While a change is `open`, the next preview may bring it back.
    pub(super) fn carry(&mut self, doc: &Doc, open: bool) {
        let Some(mut one) = self.one.take().filter(|one| one.doc == doc.id) else { return };
        if !Arc::ptr_eq(&one.now.0, &doc.font) {
            one.now = (Arc::clone(&doc.font), one.began.1.carried(&one.began.0, &doc.font));
        }
        if !open {
            let Some(what) = one.now.1.clone() else { return };
            one.began = (Arc::clone(&doc.font), what);
        }
        self.one = Some(one);
    }
}

/// Whether what lies at `row` is what one looks at while `held` is held.
fn lies_at(row: &Weight, held: &Weight) -> bool {
    if held.location.is_empty() { row.drawn.is_some() && row.drawn == held.drawn } else { family::same(&row.location, &held.location) }
}

/// The row of a list that is marked while nothing is picked in it: the master one stands at, or the first style there. Between
/// them no row is marked, and Rename, Duplicate and Delete are off. This is the only place that says so.
fn standing(tab: Tab, cx: &PlaceCx<'_>, listing: &Listing) -> Option<Pick> {
    let held = cx.view.weight()?;
    let row = match tab {
        Tab::Masters => listing.masters.iter().find(|row| row.weight.drawn.is_some() && row.weight.drawn == held.drawn),
        Tab::Styles => listing.styles.iter().find(|row| lies_at(&row.weight, held)),
        Tab::Axes => None,
    };
    row.map(|row| row.pick.clone())
}

impl Weights {
    /// The row of the list in front that a person picked. One picked in another list or view is none here.
    fn picked(&self, cx: &PlaceCx<'_>, listing: &Listing) -> Option<Pick> {
        let row = match (self.lists.tab, self.chosen.now(cx)?) {
            (Tab::Masters, What::Master(id)) => Pick::Master(id.clone()),
            (Tab::Styles, What::Style(i)) => Pick::Style(*i),
            _ => return None,
        };
        listing.of(&row).map(|row| row.pick.clone())
    }

    /// The row of the list in front that is marked, and that all commands on a row are for. `None` also for the axes, which
    /// have no place.
    pub(super) fn marked(&self, cx: &PlaceCx<'_>, listing: &Listing) -> Option<Pick> {
        self.picked(cx, listing).or_else(|| standing(self.lists.tab, cx, listing))
    }

    /// Where the marked row lies. `None` where one stands at it, and where no row is marked: then it is the place that counts.
    pub(super) fn place_of_row(&self, cx: &PlaceCx<'_>, listing: &Listing) -> Option<Stand> {
        let marked = self.marked(cx, listing)?;
        // One who was carried to where a master is drawn stands at none by name.
        let stands = match &marked {
            Pick::Master(id) => cx.stand().master() == Some(id.as_str()),
            Pick::Style(_) => true,
        };
        if stands && self.picked(cx, listing).is_none() {
            return None;
        }
        listing.of(&marked).map(|row| Stand::of(&row.weight).settled(&cx.view.doc.font))
    }

    /// What Properties shows and writes to, and where on the axes when that need not be where one stands. Between masters it has
    /// the calculated values of the place, and writes to no master.
    pub(super) fn shown(&self, cx: &PlaceCx<'_>, listing: &Listing) -> Option<(Thing, Option<Stand>)> {
        match (self.lists.tab, self.marked(cx, listing)) {
            (Tab::Masters, _) => Some((Thing::Master, self.place_of_row(cx, listing))),
            (Tab::Styles, Some(Pick::Style(i))) => Some((Thing::Style(i), None)),
            (Tab::Styles, _) => None,
            (Tab::Axes, _) => cx.view.doc.font.axes.get(self.lists.axis).map(|_| (Thing::Axis(self.lists.axis), None)),
        }
    }

    /// The id of the drawing that is selected, whatever shows: that of the marked master or of the held column, else the one
    /// where one stands.
    pub(super) fn held_drawing(&self, cx: &PlaceCx<'_>, listing: &Listing) -> Option<String> {
        if self.mode != Mode::Masters {
            return self.held_column(cx)?.layer().map(str::to_string);
        }
        match self.marked(cx, listing) {
            Some(Pick::Master(id)) => Some(id),
            _ => cx.view.weight().and_then(|weight| weight.drawn.clone()),
        }
    }

    /// The drawing that is picked for the views of a glyph and of a word: its place and its layer. A master that was picked in
    /// its list is its drawing there; a drawing picked in a view is no row of the lists.
    pub(super) fn chosen_drawing(&self, cx: &PlaceCx<'_>) -> Option<(Stand, Option<&str>)> {
        if self.mode == Mode::Masters {
            return None;
        }
        let font = &cx.view.doc.font;
        match self.chosen.now(cx)? {
            // A master may stand there by now, or none any more.
            What::Drawing { place, layer } => Some((place.clone().settled(font), layer.as_deref())),
            What::Master(id) => Some((Stand::at_master(font, id)?, Some(id.as_str()))),
            What::Style(_) => None,
        }
    }

    /// Selects a master or a style, whose list comes to the front, and goes to its place.
    pub(super) fn pick_row(&mut self, row: &Pick, cx: &mut PlaceCx<'_>, listing: &Listing) {
        self.lists.tab = if let Pick::Master(_) = row { Tab::Masters } else { Tab::Styles };
        let Some(listed) = listing.of(row) else { return };
        cx.move_to(Stand::of(&listed.weight));
        self.chosen.set(What::of(row), cx);
    }

    /// The marked row `row` stays selected through a change of its place, or of the place where one stands.
    pub(super) fn keep(&mut self, row: Option<&Pick>, cx: &PlaceCx<'_>) {
        if let Some(what) = row.map(What::of)
            && self.chosen.now(cx) != Some(&what)
        {
            self.chosen.set(what, cx);
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
