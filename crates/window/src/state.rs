//! What a window shows of the open fonts ([`State`]), and the one function that changes it ([`reduce`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::GlyphData;
use serde_json::Value;

use crate::edit::{Edit, EditAct};
use crate::names::Names;
use crate::passed::{Passed, Places};
use crate::shared::Shared;
use crate::stand::Stand;
use crate::tabs::{TabAct, Tabs};
use crate::texts::{Ids, Stack, Text, With};

/// The font of a document, by the number the session gives it.
pub type DocId = u64;

/// Which side of the window: `true` for the second.
pub type Second = bool;

/// What a side shows, as far as it matters here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Edit,
    /// Any other screen.
    Screen,
}

/// What the window shows where. It is handed in and not kept. A window that has not begun has one side, with no Edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub first: Shown,
    /// `None` without a second side.
    pub second: Option<Shown>,
    pub linked: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Layout { first: Shown::Screen, second: None, linked: true }
    }
}

impl Layout {
    pub fn shown(&self, second: Second) -> Option<Shown> {
        if second { self.second } else { Some(self.first) }
    }

    pub(crate) fn edits(&self, second: Second) -> bool {
        self.shown(second) == Some(Shown::Edit)
    }

    /// The side whose place counts for what shows on a side. A side that shows Edit has its own, that of a line. Another one
    /// that is linked stands where the other side does if that shows Edit, else where the first one does.
    pub fn owner(&self, second: Second) -> Second {
        if self.second.is_none() {
            return false;
        }
        if !self.linked || self.edits(second) { second } else { self.edits(!second) && !second }
    }
}

/// One side of the window in one font.
#[derive(Clone, Debug, PartialEq)]
pub struct Desk {
    at: Stand,
    visit: u64,
    glyph: Arc<str>,
    picked: bool,
    edit: Option<Shared<Edit>>,
}

impl Desk {
    /// Where the side stands on the axes: while Edit shows, where its line in use does.
    pub fn at(&self) -> &Stand {
        &self.at
    }

    /// The number of the going there: each has another one, also of somebody who goes elsewhere and back. A place that is carried along with
    /// a change of the font keeps it.
    pub fn visit(&self) -> u64 {
        self.visit
    }

    /// The glyph of the side: while Edit shows, the held letter, or what is open inside that ([`Edit::glyph`]).
    pub fn glyph(&self) -> &Arc<str> {
        &self.glyph
    }

    /// A person picked this one letter here, so that Edit opens it when one goes there by the bar.
    pub fn picked(&self) -> bool {
        self.picked
    }

    /// Stands and shows the letter as the line in use does. Whether it stands elsewhere now.
    fn follow_line(&mut self) -> bool {
        let Some(edit) = self.edit.clone() else { return false };
        // What Edit holds is no pick of the screen after it.
        self.picked = false;
        if let Some(glyph) = edit.glyph() {
            self.glyph = Arc::clone(glyph);
        }
        let elsewhere = edit.stand().filter(|at| **at != self.at);
        if let Some(at) = elsewhere {
            self.at = at.clone();
        }
        elsewhere.is_some()
    }

    /// Somebody led the line in use somewhere, which is the going `visit`.
    fn go_with_line(&mut self, visit: u64) {
        self.follow_line();
        self.visit = visit;
    }

    /// What Edit has here, also while another screen shows. `None` before Edit showed in this font. The second side has it for as
    /// long as there is one, and longer only in a font that did not take its texts ([`Action::Arranged`]).
    pub fn edit(&self) -> Option<&Edit> {
        self.edit.as_deref()
    }

    /// [`Desk::edit`] to keep, by its address.
    pub fn share_edit(&self) -> Option<Shared<Edit>> {
        self.edit.clone()
    }
}

/// What the window shows of one font.
#[derive(Clone, Debug, PartialEq)]
pub struct DocState {
    desks: [Desk; 2],
    tabs: Shared<Tabs>,
    passed: Shared<Passed>,
}

impl DocState {
    pub fn desk(&self, second: Second) -> &Desk {
        let [first, other] = &self.desks;
        if second { other } else { first }
    }

    fn desk_mut(&mut self, second: Second) -> &mut Desk {
        let [first, other] = &mut self.desks;
        if second { other } else { first }
    }

    pub fn tabs(&self) -> &Tabs {
        &self.tabs
    }
}

/// What a window shows of the fonts that are open. It names things in them by their ids and names, holds nothing of a font or a
/// toolkit, and changes only by [`reduce`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    docs: BTreeMap<DocId, DocState>,
    ids: Ids,
}

impl State {
    pub fn doc(&self, doc: DocId) -> Option<&DocState> {
        self.docs.get(&doc)
    }

    /// The fonts it has something of.
    pub fn documents(&self) -> impl Iterator<Item = DocId> + '_ {
        self.docs.keys().copied()
    }

    /// The number the next text, tab or going to a place gets.
    pub fn next_id(&self) -> u64 {
        self.ids.next()
    }
}

/// What became of a font.
#[derive(Clone, Debug)]
pub struct Change {
    /// The font before, or, while a change is open and as it ends, the one that it began from.
    pub before: Arc<Font>,
    pub after: Arc<Font>,
    /// The glyphs with another name in `after`, the old one first.
    pub renames: Vec<(String, String)>,
    /// `after` is only shown: the change goes on, is kept or is withdrawn, and is told again then. Meanwhile only the places on
    /// the axes come along, each from where it was at the beginning.
    pub open: bool,
    /// The letter a side shows where its own is gone; empty while nobody knows one, as in [`Action::Opened`].
    pub first: Arc<str>,
}

/// What changes the state. It says for which font and side it is meant: one for a font that is closed by now does nothing.
#[derive(Clone, Debug)]
pub enum Action {
    /// A font is opened. `first`: the letter its sides show, or nothing until it shows and who shows it names one
    /// ([`Action::Glyph`]).
    Opened {
        doc: DocId,
        first: Arc<str>,
    },
    Closed {
        doc: DocId,
    },
    /// The window shows other things where ([`Facts::layout`] has it as it is now). A second side that is gone takes its Edit
    /// along in every font, so the fonts are given its texts before.
    Arranged {
        /// There was no second side: it begins as the first one is.
        second_is_new: bool,
        /// The sides are linked from now on.
        links: bool,
        /// The fonts that did not take the texts of the second side that is gone. They wait there for the next second side.
        refused: Vec<DocId>,
    },
    /// The Edit of the second side goes on in the first one, in each font in which it has texts. What the first one had there takes its
    /// place, and goes with the second side: [`Action::Arranged`] comes next.
    EditGoesOver,
    /// A side goes to a place on the axes, also to where it stands: that counts as well ([`Desk::visit`]). In Edit a line does
    /// ([`EditAct::Move`]).
    Go {
        doc: DocId,
        second: Second,
        to: Stand,
        /// The number of this going, where who goes has to know it before: one from [`State::next_id`] on.
        visit: Option<u64>,
    },
    /// A side shows a letter: that of another screen than Edit, or of an Edit whose line names no glyph the font has.
    Glyph {
        doc: DocId,
        second: Second,
        glyph: Arc<str>,
        /// A person picked this one.
        one: bool,
        /// The side that is linked to this one goes over to it.
        passes: bool,
    },
    /// Edit shows in this font for the first time, with these texts ([`Stack::opened`]).
    Texts {
        doc: DocId,
        second: Second,
        texts: Vec<Text>,
        own: Option<Value>,
        given: bool,
    },
    Edit {
        doc: DocId,
        second: Second,
        act: EditAct,
    },
    Tabs {
        doc: DocId,
        act: TabAct,
    },
    /// The font of a document changed, in front or not.
    Changed {
        doc: DocId,
        change: Change,
    },
}

/// What [`reduce`] has to know that the state does not keep.
#[derive(Clone, Copy, Debug)]
pub struct Facts<'a> {
    pub layout: Layout,
    /// The font the action is for, as it is now. Not needed for [`Action::Changed`].
    pub font: Option<&'a Font>,
    /// Its glyph data, which says whether a copy of a glyph opens in its letter: for [`Action::Edit`] and [`Action::Changed`].
    pub data: Option<&'a GlyphData>,
    /// The number of its newest undo step.
    pub font_step: u64,
}

/// The state after `action`; `None` where that changes nothing.
pub fn reduce(state: &State, action: &Action, facts: &Facts<'_>) -> Option<State> {
    let mut new = state.clone();
    new.apply(action, facts);
    // Numbers alone are no change: they are given again.
    (new.docs != state.docs).then_some(new)
}

impl State {
    fn apply(&mut self, action: &Action, facts: &Facts<'_>) {
        let State { docs, ids } = self;
        let layout = &facts.layout;
        match action {
            Action::Opened { doc, first } => {
                let Some(font) = facts.font.filter(|_| !docs.contains_key(doc)) else { return };
                let desk = Desk { at: Stand::home(font), visit: ids.give(), glyph: Arc::clone(first), picked: false, edit: None };
                let other = Desk { visit: ids.give(), ..desk.clone() };
                let (tabs, passed) = (Shared::new(Tabs::new(font)), Shared::new(Passed::new(font)));
                let mut new = DocState { desks: [desk, other], tabs, passed };
                new.follow(layout, ids, true);
                docs.insert(*doc, new);
            }
            Action::Closed { doc } => {
                docs.remove(doc);
            }
            Action::Arranged { second_is_new, links, refused } => {
                for (id, doc) in docs.iter_mut() {
                    let [first, other] = &mut doc.desks;
                    if *second_is_new {
                        *other = Desk { edit: other.edit.take(), ..first.clone() };
                    }
                    if layout.second.is_none() && !refused.contains(id) {
                        other.edit = None;
                    }
                    doc.follow(layout, ids, true);
                    if *links && layout.linked && layout.second.is_some() {
                        // The first side leads, unless the second alone shows Edit.
                        doc.pass_letter(layout, !layout.edits(false) && layout.edits(true));
                    }
                }
            }
            Action::EditGoesOver => {
                for doc in docs.values_mut() {
                    let [first, other] = &mut doc.desks;
                    if other.edit.is_some() {
                        std::mem::swap(&mut first.edit, &mut other.edit);
                    }
                    doc.follow(layout, ids, true);
                }
            }
            Action::Go { doc, second, to, visit } => {
                let (Some(doc), Some(font)) = (docs.get_mut(doc), facts.font) else { return };
                let owner = layout.owner(*second);
                let to = to.clone().settled(font);
                if !doc.has_line(layout, owner) {
                    let desk = doc.desk_mut(owner);
                    (desk.at, desk.visit) = (to, ids.give_as(*visit));
                }
                doc.follow(layout, ids, true);
            }
            Action::Glyph { doc, second, glyph, one, passes } => {
                let (Some(doc), Some(font)) = (docs.get_mut(doc), facts.font) else { return };
                let has_line = doc.has_line(layout, *second);
                let desk = doc.desk_mut(*second);
                let named = has_line && desk.edit().and_then(Edit::glyph).is_some();
                if named || font.glyph(glyph).is_none() {
                    return;
                }
                (desk.glyph, desk.picked) = (Arc::clone(glyph), *one && !has_line);
                if *passes {
                    doc.pass_letter(layout, *second);
                }
            }
            Action::Texts { doc, second, texts, own, given } => {
                let (Some(doc), Some(font)) = (docs.get_mut(doc), facts.font) else { return };
                let desk = doc.desk_mut(*second);
                let stack = Stack::opened(&mut With { ids: &mut *ids, font, font_step: facts.font_step }, texts, own.as_ref(), *given);
                desk.edit = Some(Shared::new(Edit::new(stack, &desk.glyph, font)));
                doc.follow(layout, ids, true);
            }
            Action::Edit { doc, second, act } => {
                let (Some(doc), Some(font)) = (docs.get_mut(doc), facts.font) else { return };
                let Some(edit) = &mut doc.desk_mut(*second).edit else { return };
                let before = Shared::clone(edit);
                let goes = edit.goes(act);
                Shared::make_mut(edit).act(act, &mut With { ids: &mut *ids, font, font_step: facts.font_step }, facts.data);
                let passes = edit.leads(&before, act);
                if !layout.edits(*second) {
                    return;
                }
                if let Some(visit) = goes {
                    let visit = ids.give_as(visit);
                    doc.desk_mut(*second).go_with_line(visit);
                }
                doc.follow(layout, ids, true);
                if passes {
                    doc.pass_letter(layout, *second);
                }
            }
            Action::Tabs { doc, act } => {
                let (Some(doc), Some(font)) = (docs.get_mut(doc), facts.font) else { return };
                Shared::make_mut(&mut doc.tabs).act(act, font, ids);
            }
            Action::Changed { doc, change } => {
                let Some(doc) = docs.get_mut(doc) else { return };
                doc.carry(change, facts.data);
                doc.follow(layout, ids, false);
            }
        }
    }
}

impl DocState {
    /// Brings each side in line with what it shows: with Edit it stands and shows the letter as the line in use does, and a screen
    /// that is linked stands where the other side does. So [`Desk::at`] and [`Desk::glyph`] are what a side shows whatever that
    /// is, and stay as they are when something else takes its place. `went`: somebody went there, and the font did not change.
    ///
    /// The place of a line counts before that of the desk, which has it from there.
    fn follow(&mut self, layout: &Layout, ids: &mut Ids, went: bool) {
        for second in [false, true] {
            let desk = self.desk_mut(second);
            if layout.edits(second) && desk.follow_line() && went {
                desk.visit = ids.give();
            }
        }
        for second in [false, true] {
            let owner = layout.owner(second);
            if layout.shown(second).is_some() && owner != second {
                let (at, visit) = (self.desk(owner).at.clone(), self.desk(owner).visit);
                let desk = self.desk_mut(second);
                (desk.at, desk.visit) = (at, visit);
            }
        }
    }

    /// Whether a side shows a line of Edit: then its place and letter are those of the line. An Edit that has no texts here has a
    /// place and a letter as any other screen does.
    fn has_line(&self, layout: &Layout, second: Second) -> bool {
        layout.edits(second) && self.desk(second).edit.is_some()
    }

    /// The other side goes over to the letter that the side `from` shows, if it is linked to it: an Edit where one of its lines
    /// has the letter, as soon as that can be told.
    fn pass_letter(&mut self, layout: &Layout, from: Second) {
        if !layout.linked || layout.second.is_none() {
            return;
        }
        let desk = self.desk(from);
        // The letter of the line, also while another glyph is open inside it.
        let letter = desk.edit.as_deref().filter(|_| layout.edits(from)).and_then(Edit::letter);
        let (glyph, picked) = (Arc::clone(letter.unwrap_or(&desk.glyph)), desk.picked);
        if glyph.is_empty() {
            // That of the side is gone, or was never there, and nobody named another one yet.
            return;
        }
        let other = self.desk_mut(!from);
        if !layout.edits(!from) {
            (other.glyph, other.picked) = (glyph, picked);
        } else if let Some(edit) = &mut other.edit {
            Shared::make_mut(edit).lead(&glyph);
        }
    }

    /// Brings all that is of the font in line with it. This is the one place that does.
    fn carry(&mut self, change: &Change, data: Option<&GlyphData>) {
        let (after, names) = (&*change.after, Names::of(change));
        // A drag remembers its text as it was, with the places and the names of the font from before.
        if self.passed.differs(after) || !(change.open || names.is_empty()) {
            for edit in self.desks.iter_mut().filter_map(|desk| desk.edit.as_mut()) {
                if edit.texts().dragged().is_some() {
                    Shared::make_mut(edit).settle();
                }
            }
        }
        self.carry_places(after, change.open);
        if change.open {
            // A name that `after` does not have may come back: nothing is dropped before the change is kept.
            Shared::make_mut(&mut self.tabs).show_change(change, &names);
            return;
        }
        for desk in &mut self.desks {
            match names.follow(Arc::clone(&desk.glyph)).filter(|name| after.glyph(name).is_some()) {
                Some(name) => desk.glyph = name,
                None => (desk.glyph, desk.picked) = (Arc::clone(&change.first), false),
            }
            if let Some(edit) = &mut desk.edit {
                let edit = Shared::make_mut(edit);
                if !names.is_empty() {
                    edit.rename(&names);
                }
                edit.drop_gone(after, data);
            }
        }
        Shared::make_mut(&mut self.tabs).carry(change, &names);
    }

    fn carry_places(&mut self, font: &Font, open: bool) {
        // Each preview of a node that is dragged comes here. The states before share what is changed below.
        if self.passed.rests(font, open) {
            return;
        }
        let desks = &self.desks;
        let places = || {
            let mut places = Places::default();
            for (second, desk) in [false, true].into_iter().zip(desks) {
                places.sides.insert((second, desk.visit), desk.at.clone());
                if let Some(edit) = &desk.edit {
                    edit.texts().note_places(&mut places);
                }
            }
            places
        };
        let Some(way) = Shared::make_mut(&mut self.passed).go(font, open, places) else { return };
        for (second, desk) in [false, true].into_iter().zip(&mut self.desks) {
            let noted = way.known().and_then(|places| places.sides.get(&(second, desk.visit)));
            desk.at = way.there(font, noted, &desk.at);
            if let Some(edit) = &mut desk.edit {
                Shared::make_mut(edit).texts_mut().carry_places(way.known(), |noted, at| way.there(font, noted, at));
            }
        }
    }
}
