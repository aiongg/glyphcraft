//! The window around the places: the menu bar, the top bar, the options row, two panes, the row of weights and the row at the
//! bottom (`docs/ui-places.md`).
//!
//! | Module | Holds |
//! |---|---|
//! | [`arrange`] | the arrangement as plain data, saved under names |
//! | [`work`] | the work kept on this computer, once for the window and outside every arrangement |
//! | [`menu_bar`] | every menu of the app in a row at the top, where the system has no menu bar |
//! | [`font_menu`] | the menu under the font's name: the open fonts |
//! | [`close_page`] | Close closes a page that lies over a place before the font |
//! | [`top`] | the top bar: the font and the other open ones, the places, save, undo, redo, panes, search |
//! | [`pane_switches`] | the panes on and off, from the bar, the keys and the View menu |
//! | [`slot`] | one place with its options row, panes and row of weights |
//! | [`notes`] | what the places noted about the fonts, on its way into them |
//! | [`weights_row`] | the strip of the axes: the held letter at the weights and at the drawings of every further axis |
//! | [`blend`] | the sign at a weight whose drawing does not blend |
//! | [`scales`] | the head and the track of an axis |
//! | [`search`] | going to a place, a letter or a command by typing |
//! | [`panels`] | today's panels, over the window or inside a place |
//!
//! The frame owns the state of the window and of every slot. It lends each place what it needs for a pass and carries
//! out what the place asked for after it.

pub mod arrange;
pub mod blend;
pub mod close_page;
pub mod finds;
pub mod font_menu;
pub mod menu_bar;
pub mod notes;
pub mod other_words;
pub mod own_print;
pub mod pane_switches;
pub mod panels;
pub mod said;
pub mod scales;
pub mod search;
pub mod slot;
pub mod top;
pub mod weights_row;
pub mod work;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::BodyCx;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WindowKey};
use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::runtime::keys;
use craft::ui::runtime::windows::WindowHost;
use craft::ui::shell::{AppShell, ShellDialogsCx as _, Slot as ShellSlot};
use craft_ext::ui::runtime::keys::gate::writes;
use egui::{Event, Id, Key, Modifiers, Rect, Ui, pos2, vec2};
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_model::axes;
use serde_json::{Value, json};

use self::arrange::{Arrangement, Beside, Setups, SlotSetup, Visits};
use super::edit::checks::repairs::Repairs;
use super::edit::frame::{self as edit_frame, Dock};
use super::edit::kern::groups::GoneWords;
use super::kit;
use super::shared::doc::Doc;
use super::shared::ink::Ink;
use super::shared::languages::Chosen;
use super::shared::pan::Move;
use super::shared::rows::Rows;
use super::shared::scripts::first_letter;
use super::shared::stand::Stand;
use super::shared::store::{Store, View};
use super::shared::weights::{self, nearest_along};
use super::tokens::{Look, gap, size};
use super::{Ask, Focus, Parts, Place, PlaceCx, PlaceDef, Press, Question, Reads, Why, def};
use super::{info, moved, used};
use crate::app::{GlyphCraftApp, Msg, Preview, timing};

craft::ui::words! {
    /// The words of the window.
    pub struct FrameWords {
        open_fonts: "glyphcraftFrame.openFonts" = "Open fonts";
        save: "glyphcraftFrame.save" = "Save";
        undo: "glyphcraftFrame.undo" = "Undo";
        /// On a message that tells of letters to draw: goes to them in Edit.
        open: "glyphcraftFrame.open" = "Open";
        redo: "glyphcraftFrame.redo" = "Redo";
        nothing_to_delete: "glyphcraftFrame.nothingToDelete" = "Nothing is selected to delete in the panel you used last";
        panes: "glyphcraftFrame.panes" = "Panes on or off";
        search: "glyphcraftFrame.search" = "Search";
        weights: "glyphcraftFrame.weights" = "Weights";
        /// The weights of a font that has no axes.
        axis: "glyphcraftFrame.axis" = "Weight";
        open_axis: "glyphcraftFrame.openAxis" = "Open Axis";
        reset: "glyphcraftFrame.reset" = "Reset";
        add_style: "glyphcraftFrame.addStyle" = "Add Style";
        animate: "glyphcraftFrame.animate" = "Animate Axes";
        width_left: "glyphcraftFrame.widthLeft" = "Width of the left pane";
        width_right: "glyphcraftFrame.widthRight" = "Width of the right pane";
        width_second: "glyphcraftFrame.widthSecond" = "Room of the second place";
        place: "glyphcraftFrame.place" = "Place";
        close: "glyphcraftFrame.close" = "Close this place";
        dismiss: "glyphcraftFrame.dismiss" = "Close this message";
        saving: "glyphcraftFrame.saving" = "Saving…";
        linked: "glyphcraftFrame.linked" = "Shows the same glyph and weight";
        paper: "glyphcraftFrame.paper" = "Paper";
        /// In the menu at the sign of a drawing that does not blend.
        hide_points: "glyphcraftFrame.hidePoints" = "Hide nodes";
        in_masters: "glyphcraftFrame.inMasters" = "Open in Masters";
        /// `{style}` can't be calculated, since the masters don't match; `{master}` is the one that differs, or a component.
        style_missing: template "glyphcraftFrame.styleMissing" = "{style} is unavailable: {master} doesn't match";
        /// `{place}` is a place, or several with commas.
        too_large: "glyphcraftFrame.tooLarge" = "{place} holds more than this computer keeps. Some of it will be missing after a restart.";
    }
}

/// The height of the line over the bottom, and of the notice about the file.
const NOTICE: f32 = 36.0;

/// One slot of the window: the place that shows, and the ones that showed before, each with its own state.
pub struct Slot {
    pub id: Id,
    pub place: &'static str,
    pub(in crate::places) made: BTreeMap<&'static str, Box<dyn Place>>,
    /// The letter and weight of a slot that is not linked to the first one.
    pub focus: Focus,
    /// What its place had beside the middle in the last pass.
    parts: Parts,
    /// Which drawings of the held letter do not blend.
    blend: blend::Blend,
}

impl Slot {
    /// The places of `setup` as they looked, each with its parts of the window's `work`.
    fn new(n: u64, setup: &SlotSetup, work: &work::Work) -> Slot {
        let place = def(&setup.place).map_or(super::edit::DEF.id, |d| d.id);
        let mut slot = Slot {
            id: Id::unique(("places.slot", n)),
            place,
            made: BTreeMap::new(),
            focus: Focus { glyph: "".into(), weight: 0, why: Why::Weight, asked: 0 },
            parts: Parts::ALL,
            blend: blend::Blend::default(),
        };
        for d in super::PLACES {
            if let Some(state) = setup.states.get(d.id) {
                let mut made = (d.make)();
                made.restore(state);
                slot.made.insert(d.id, made);
            }
        }
        for d in super::PLACES {
            for (part, value) in work.of(d.id) {
                slot.made.entry(d.id).or_insert_with(d.make).take_work(part, value);
            }
        }
        slot.show(place, work);
        slot
    }

    /// Shows the place `id`. One that never showed here is made, with its parts of the window's `work`.
    fn show(&mut self, id: &'static str, work: &work::Work) {
        if let Some(d) = def(id) {
            if self.place != d.id
                && let Some(left) = self.made.get_mut(self.place)
            {
                left.hidden();
            }
            self.place = d.id;
            self.made.entry(d.id).or_insert_with(|| {
                let mut made = (d.make)();
                work.of(d.id).for_each(|(part, value)| made.take_work(part, value));
                made
            });
        }
    }

    /// Takes over the places of `before` that go on as they are ([`Place::stays`]), unless one does so here already.
    fn keep(&mut self, before: &mut Slot) {
        for d in super::PLACES {
            if self.made.get(d.id).is_some_and(|place| place.stays()) {
                continue;
            }
            // What does not go on stays there: it has notes to give ([`Places::leave`]).
            if before.made.get(d.id).is_some_and(|place| place.stays())
                && let Some(place) = before.made.remove(d.id)
            {
                self.made.insert(d.id, place);
            }
        }
        if let Some(info) = before.made.remove(info::ID) {
            self.made.entry(info::ID).or_insert(info);
        }
    }

    pub fn def(&self) -> &'static PlaceDef {
        def(self.place).unwrap_or(&super::edit::DEF)
    }

    fn uses_old_models(&self) -> bool {
        self.made.get(self.place).is_some_and(|p| p.uses_old_models())
    }

    fn points_itself(&self) -> bool {
        self.made.get(self.place).is_some_and(|p| p.points_itself())
    }

    fn save_into(&self, setup: &mut SlotSetup) {
        setup.place = self.place.to_string();
        for (id, place) in &self.made {
            match place.save() {
                Value::Null => {}
                state => {
                    setup.states.insert((*id).to_string(), state);
                }
            }
        }
    }
}

/// The row of weights of one side of the window, where it is not that of the other.
struct Apart {
    beside: weights::Beside,
    doc: Rc<Doc>,
}

/// The new window's state.
pub struct Places {
    pub window: Arrangement,
    pub setups: Setups,
    /// The work this computer keeps ([`Place::work`]).
    kept: RefCell<work::Kept>,
    /// The languages the person chose for each font.
    pub languages: Chosen,
    pub first: Slot,
    pub second: Option<Slot>,
    /// Slots that went away and whose places may have noted something ([`notes`]).
    leaving: Vec<Slot>,
    /// Which slot the keys go to: the second when `true`.
    pub on_second: bool,
    /// The font, with the row of weights of the first side and of a second one that is linked to it. Without a font the
    /// window shows Start. What is about the row of one side goes through [`Places::doc_of`].
    pub doc: Option<Rc<Doc>>,
    /// Where that row stands on the other axes of the font.
    beside: weights::Beside,
    /// The row of a second side that is not linked: what is held there moves nothing on the first one.
    apart: Option<Apart>,
    /// What Start reads in place of a font.
    nothing: Rc<Doc>,
    /// The place Start stands in for while no font is open.
    before: Option<&'static str>,
    /// The place each font file showed last.
    visits: Visits,
    /// The fonts the window has shown, by their documents.
    met: Vec<u64>,
    /// Where Escape leads from the places of the letters: the place one came from ([`Place::returns`]), and whether that
    /// was in the second slot.
    back: Option<(bool, &'static str)>,
    pub store: Rc<Store>,
    /// The font at each place that something in the window stands at ([`Places::view_at`]).
    rows: Rows,
    pub ink: Ink,
    pub search: search::Search,
    /// The window of New Glyph while it is open.
    pub new_glyph: Option<crate::places::glyphs::new::NewGlyph>,
    /// Today's panels that stand over the window.
    pub panels: panels::Floating,
    /// The window of Font Info.
    pub info: info::window::Window,
    /// The panels around the canvas of Edit.
    pub dock: Dock,
    /// The menu under the font's name shows.
    pub font_menu: bool,
    /// It was opened by the pointer: once it closes, the keyboard goes from the name to the place.
    leaves_name: bool,
    /// How wide the end of the row of the places is, where the row stands under the menus ([`top::row`]).
    top_end: f32,
    /// The passes since a menu of the menu bar closed ([`menu_bar`]).
    menu_closed: Option<u8>,
    /// What the line over the bottom says.
    said: Option<said::Said>,
    /// What a command did to the masters, on its way to [`Places::listen`].
    pub(crate) told: Option<crate::shell::every_master::Told>,
    /// Where the row of weights stands that ends lowest in this pass.
    pub(in crate::places) weights_row: Option<Rect>,
    /// The status text last shown, to notice a new one.
    status_seen: String,
    /// The change that is open, by the slot that began it.
    change: Option<Id>,
    /// The repairs one pressed for in Checks.
    pub(in crate::places) repairs: Repairs,
    /// Replies on their way to the places that asked.
    pub(crate) answers: Vec<(Question, Result<Value, String>)>,
    /// The view models of the old window are read by something that shows, or a command from outside the places ran.
    pub old_models_due: bool,
    slots_made: u64,
    /// How long the last passes took, newest last, in milliseconds (`ui.places.frameTimes`).
    pub times: std::collections::VecDeque<f32>,
}

/// Most pass times kept.
const TIMES: usize = 600;
/// How many of them `ui.inspect` lists one by one.
const NEWEST: usize = 200;

impl Default for Places {
    fn default() -> Self {
        Places::of(Arrangement::default(), Setups::default())
    }
}

impl Places {
    pub fn of(window: Arrangement, mut setups: Setups) -> Places {
        let mut languages = Chosen::default();
        languages.restore(&setups.languages);
        let work = std::mem::take(&mut setups.work);
        let mut places = Places {
            first: Slot::new(0, &window.first, &work),
            second: window.second.as_ref().map(|s| Slot::new(1, s, &work)),
            leaving: Vec::new(),
            window,
            visits: Visits::read(&setups.places),
            met: Vec::new(),
            kept: RefCell::new(work::Kept::new(work)),
            setups,
            languages,
            on_second: false,
            doc: None,
            beside: weights::Beside::default(),
            apart: None,
            nothing: Rc::new(Doc::none()),
            before: None,
            back: None,
            store: Rc::default(),
            rows: Rows::default(),
            ink: Ink::default(),
            search: Default::default(),
            new_glyph: None,
            panels: Default::default(),
            info: Default::default(),
            dock: Dock::default(),
            font_menu: false,
            leaves_name: false,
            top_end: 0.0,
            menu_closed: None,
            said: None,
            told: None,
            weights_row: None,
            status_seen: String::new(),
            change: None,
            repairs: Repairs::default(),
            answers: Vec::new(),
            old_models_due: true,
            slots_made: 2,
            times: Default::default(),
        };
        places.on_second = false;
        places.dock.take(places.window.dock.as_ref());
        let given = places.given_work();
        places.kept.borrow_mut().begin(given);
        places
    }

    /// Shows the place `id` on a side. One that is made for it has the work as it is now on both sides.
    pub(super) fn show(&mut self, second: bool, id: &'static str) {
        self.note_work();
        let slot = if second { self.second.as_mut() } else { Some(&mut self.first) };
        let Some(slot) = slot else { return };
        let mut kept = self.kept.borrow_mut();
        let new = !slot.made.contains_key(id);
        slot.show(id, &kept.work);
        if let Some(made) = slot.made.get(id).filter(|_| new) {
            kept.met(work::given(slot.id, id, made.as_ref()));
        }
    }

    /// The work every place of both sides has.
    fn given_work(&self) -> Vec<work::Given> {
        let slots = std::iter::once(&self.first).chain(self.second.as_ref());
        let mut given = Vec::new();
        for slot in slots {
            for (&id, place) in &slot.made {
                given.extend(work::given(slot.id, id, place.as_ref()));
            }
        }
        given
    }

    /// Notes what the places changed of the work since the last time.
    fn note_work(&self) {
        let given = self.given_work();
        self.kept.borrow_mut().follow(given);
    }

    /// Keeps the texts of the panel Scripts, which the whole window has in common (`app::script_texts`).
    pub fn keep_scripts(&self, texts: Value) {
        self.kept.borrow_mut().work.keep(work::SCRIPTS, texts);
    }

    /// Whether [`Places::too_large`] has something to say.
    pub fn work_too_large(&self) -> bool {
        self.kept.borrow().work.tells()
    }

    /// Says which places have more than this computer keeps, once until all of it fits again.
    fn too_large(&self, ui: &Ui) -> Option<String> {
        let untold = self.kept.borrow_mut().work.untold();
        let names: Vec<String> = untold.into_iter().filter_map(def).map(|d| (d.title)(ui)).collect();
        let words = Env::of(ui).words::<FrameWords>();
        (!names.is_empty()).then(|| words.too_large.as_str().replace("{place}", &names.join(", ")))
    }

    /// The window as it was left last.
    pub fn stored(app: &GlyphCraftApp) -> Places {
        let setups = app.kept_places.as_ref().map(Setups::read).unwrap_or_default();
        let window = setups.last.as_ref().map(Arrangement::read).unwrap_or_default();
        Places::of(window, setups)
    }

    /// What is kept of the window between runs: the setups, the arrangement as it is, and the work.
    pub fn stored_value(&self) -> Value {
        self.note_work();
        let (named, languages, places) = (self.setups.named.clone(), self.languages.save(), self.visits.save());
        let last = Some(self.arrangement().kept(arrange::MAX_LAST));
        Setups { last, named, work: self.kept.borrow().work.clone(), languages, places }.write()
    }

    /// Holds the weight at a place in the row.
    pub fn weight(&mut self, app: &mut GlyphCraftApp, second: bool, weight: usize) -> Result<(), String> {
        let count = self.doc_of(second).map_or(0, |d| d.weights.len());
        if weight >= count {
            return Err(format!("the row has {count} weights"));
        }
        self.settle(app);
        self.with(app, second, |_, cx| cx.choose_weight(weight));
        Ok(())
    }

    /// The font with the row of weights of a side.
    pub(in crate::places) fn doc_of(&self, second: bool) -> Option<&Rc<Doc>> {
        let own = self.apart.as_ref().filter(|_| second && !self.linked());
        own.map(|own| &own.doc).or(self.doc.as_ref())
    }

    /// [`Places::doc_of`] for the side that has the keys, whose letter and weight are those of [`Places::active`].
    pub(in crate::places) fn active_doc(&self) -> Option<&Rc<Doc>> {
        self.doc_of(self.on_second && self.second.is_some())
    }

    /// The font at any place on its axes ([`Rows::view`]). `None` while none is open.
    pub fn view_at(&self, app: &mut GlyphCraftApp, stand: &Stand) -> Option<View> {
        let session = RefCell::new(&mut app.session);
        Some(self.rows.view(self.doc.as_ref()?, &self.store, stand, || session.borrow_mut().designspace().ok()))
    }

    /// The side whose place counts for what shows on a side, `true` for the second. A side that shows Edit has its own, that of
    /// a line. Another one that is linked has none: it stands where the other side does if that shows Edit, else where the first
    /// one does. A side that shows nowhere for the moment (`Arrangement::bare`) counts as well, so that nothing changes hands
    /// when it is hidden.
    pub fn owner(&self, second: bool) -> bool {
        let edits = |slot: &Slot| slot.place == super::edit::DEF.id;
        let Some(beside) = &self.second else { return false };
        let (own, other) = if second { (beside, &self.first) } else { (&self.first, beside) };
        if !self.linked() || edits(own) { second } else { edits(other) && !second }
    }

    /// A second side that is not linked gets a row of its own, which begins where that of the first one stands. One that is
    /// linked again holds what the first one holds.
    fn part_rows(&mut self) {
        if self.linked() {
            if self.apart.take().is_some()
                && let Some(second) = &mut self.second
            {
                // Its lines go nowhere for this. Each side counted for itself.
                let asked = self.first.focus.asked.max(second.focus.asked).wrapping_add(1);
                (self.first.focus.why, self.first.focus.asked) = (Why::Line, asked);
                second.focus = self.first.focus.clone();
            }
        } else if self.apart.is_none() {
            self.apart = self.doc.clone().map(|doc| Apart { beside: self.beside.clone(), doc });
        }
    }

    /// The row of weights of a side is that of `doc` from now on.
    fn turn_to(&mut self, second: bool, doc: Rc<Doc>) {
        let beside = doc.stands().clone();
        match self.apart.as_mut().filter(|_| second) {
            Some(own) => *own = Apart { beside, doc },
            None => (self.beside, self.doc) = (beside, Some(doc)),
        }
    }

    /// Has the row of weights of a side stand at `location`, a place on every axis in design units, and holds the weight there.
    /// One between the others is in the row while it is held.
    pub fn stand(&mut self, app: &mut GlyphCraftApp, second: bool, location: &[f64]) {
        self.settle(app);
        self.read(app);
        self.part_rows();
        let Some(doc) = self.doc_of(second).cloned() else { return };
        let Some(along) = doc.along else { return };
        let mut row = |beside: &weights::Beside| {
            let session = &mut app.session;
            doc.standing(beside, &[], || session.designspace().ok())
        };
        let Some((beside, there)) = doc.stand_at(location, &mut row) else { return };
        let there = if *there.stands() == beside { there } else { row(&beside) };
        let Some(weight) = nearest_along(&there.weights, axes::design_value(location, along), along) else { return };
        let view = View { doc: there, weight, store: Rc::clone(&self.store) };
        self.with(app, second, |_, cx| cx.hold_view(&view));
    }

    /// Has the row stand at `location` before a place opens at `at`, which then says the weight that is held there.
    fn stand_for(&mut self, app: &mut GlyphCraftApp, second: bool, location: &Value, at: &mut Value) {
        let Ok(location) = serde_json::from_value::<Vec<f64>>(location.clone()) else { return };
        self.stand(app, second, &location);
        let slot = if second { self.second.as_ref() } else { Some(&self.first) };
        if let (Some(slot), Some(at)) = (slot, at.as_object_mut()) {
            at.insert("weight".into(), json!(slot.focus.weight));
        }
    }

    /// The arrangement as it is now, with how each place looks and nothing of the work.
    pub fn arrangement(&self) -> Arrangement {
        let mut window = self.window.clone();
        window.dock = self.dock.stored();
        self.first.save_into(&mut window.first);
        if let Some(before) = self.before {
            window.first.place = before.to_string();
        }
        match (&self.second, window.second.as_mut()) {
            (Some(slot), Some(setup)) => slot.save_into(setup),
            _ => window.second = None,
        }
        window
    }

    /// The arrangement as `ui.inspect` gives it: every place has its work in it too.
    fn arrangement_and_work(&self) -> Arrangement {
        let mut window = self.arrangement();
        let second = self.second.as_ref().zip(window.second.as_mut());
        for (slot, setup) in std::iter::once((&self.first, &mut window.first)).chain(second) {
            for (id, place) in &slot.made {
                match work::whole(id, place.as_ref()) {
                    Value::Null => {}
                    state => {
                        setup.states.insert((*id).to_string(), state);
                    }
                }
            }
        }
        window
    }

    /// Takes an arrangement: every slot is made anew from it. The work stays as it is; what `window` has of it inside is
    /// taken only where there is none yet, or joined.
    pub fn arrange(&mut self, mut window: Arrangement) {
        self.note_work();
        self.kept.borrow_mut().work.take_over(work::inside_roots(work::lift(&mut window)));
        let focus = self.first.focus.clone();
        self.apart = None;
        let n = self.slots_made;
        self.slots_made += 2;
        let (first, second) = {
            let work = &self.kept.borrow().work;
            (Slot::new(n, &window.first, work), window.second.as_ref().map(|s| Slot::new(n + 1, s, work)))
        };
        let mut before = std::mem::replace(&mut self.first, first);
        let mut beside = std::mem::replace(&mut self.second, second);
        self.first.keep(&mut before);
        self.first.focus = focus.clone();
        self.leave(before);
        if let Some(beside) = &mut beside {
            // Without a second side, what goes on there goes on in the first one, if nothing does so there.
            self.second.as_mut().unwrap_or(&mut self.first).keep(beside);
        }
        if let Some(second) = &mut self.second {
            second.focus = focus;
        }
        if let Some(beside) = beside {
            self.leave(beside);
        }
        self.dock.take(window.dock.as_ref());
        self.window = window;
        self.on_second = false;
        self.old_models_due = true;
        let given = self.given_work();
        self.kept.borrow_mut().begin(given);
    }

    /// Puts the place `id` beside the first one, or takes the second one away.
    pub fn beside(&mut self, place: Option<(&'static str, Beside)>) {
        self.on_second = false;
        self.apart = None;
        self.note_work();
        if let Some(gone) = self.second.take() {
            self.leave(gone);
        }
        let Some((id, beside)) = place else {
            self.window.second = None;
            return;
        };
        self.window.beside = beside;
        let closed = |width| arrange::Pane { open: false, width };
        let setup = SlotSetup { place: id.to_string(), left: closed(size::LEFT), right: closed(size::RIGHT), ..SlotSetup::default() };
        let mut slot = Slot::new(self.slots_made, &setup, &self.kept.borrow().work);
        self.slots_made += 1;
        slot.focus = self.first.focus.clone();
        self.second = Some(slot);
        self.window.second = Some(setup);
        self.old_models_due = true;
        let given = self.given_work();
        self.kept.borrow_mut().begin(given);
    }

    /// The places the bar shows: with no font open only Start.
    pub fn shown(&self) -> impl Iterator<Item = &'static PlaceDef> + '_ {
        let start = super::start::DEF.id;
        let some = self.doc.is_some();
        super::PLACES.iter().filter(move |d| if some { d.shows } else { d.id == start })
    }

    /// Whether the first slot shows Edit, which has a dock around its canvas.
    pub fn docks(&self) -> bool {
        self.first.place == super::edit::DEF.id && self.doc.is_some()
    }

    /// Whether the app's old view models must follow the font now. They rest while a panel is dragged: the font stays as
    /// it is until the button comes up.
    pub fn wants_old_models(&self) -> bool {
        if self.dock.moving {
            return false;
        }
        self.old_models_due
            || self.panels.any
            || edit_frame::wants_old_models(&self.dock)
            || self.first.uses_old_models()
            || self.second.as_ref().is_some_and(Slot::uses_old_models)
    }

    /// The slot the keys go to.
    pub fn active(&self) -> &Slot {
        self.second.as_ref().filter(|_| self.on_second).unwrap_or(&self.first)
    }

    /// The tool that is on in the place that has the keys; empty where it has none.
    pub fn held_tool(&self) -> &'static str {
        let slot = self.active();
        slot.made.get(slot.place).map_or("", |made| made.held_tool())
    }

    /// Whether the place that has the keys takes something back itself, whatever the font has to undo.
    fn undoes(&self) -> bool {
        let slot = self.active();
        slot.made.get(slot.place).is_some_and(|made| made.undoes())
    }

    /// Whether it has something of its own to do again.
    fn redoes(&self) -> bool {
        let slot = self.active();
        slot.made.get(slot.place).is_some_and(|made| made.redoes())
    }

    /// Whether both slots show.
    fn two(&self) -> bool {
        self.second.is_some() && !self.window.bare && self.doc.is_some()
    }

    /// The place that shows beside the one in a slot.
    fn other(&self, second: bool) -> Option<&'static str> {
        let slot = if second { Some(&self.first) } else { self.second.as_ref() };
        slot.filter(|_| self.two()).map(|s| s.place)
    }

    pub(in crate::places) fn linked(&self) -> bool {
        self.window.second.as_ref().is_none_or(|s| s.linked)
    }

    /// Shows the glyph that New Glyph made or found: in Edit in a line of its own, else chosen in Glyphs.
    pub fn show_new(&mut self, app: &mut GlyphCraftApp, name: &Arc<str>) {
        self.read(app);
        let second = self.on_second && self.second.is_some();
        let edit = super::edit::DEF.id;
        if self.active().place == edit {
            self.go(app, second, edit, &serde_json::json!({ "glyph": &**name, "line": super::edit::NEW_LINE }));
        } else {
            self.go(app, second, super::glyphs::DEF.id, &serde_json::json!({ "glyph": &**name }));
        }
    }

    /// Shows `place` in a slot, at a thing.
    pub fn go(&mut self, app: &mut GlyphCraftApp, second: bool, place: &'static str, at: &Value) {
        if self.doc.is_none() {
            // Everything but Start waits for a font.
            return;
        }
        self.settle(app);
        let slot = if second { self.second.as_mut() } else { Some(&mut self.first) };
        let Some(slot) = slot else { return };
        let led = if place == super::edit::DEF.id && at.is_null() { slot.made.get(slot.place).map(|p| p.leads()) } else { None };
        let at = led.as_ref().unwrap_or(at);
        self.languages.renew();
        if place != super::edit::DEF.id || slot.place != place {
            // Edit leads back only from what was pressed in a place ([`Ask::Go`]).
            self.back = None;
        }
        self.show(second, place);
        self.old_models_due |= if second { self.second.as_ref() } else { Some(&self.first) }.is_some_and(Slot::uses_old_models);
        self.with(app, second, |made, cx| {
            if let Some(name) = at.get("glyph").and_then(Value::as_str) {
                cx.hold(name);
            }
            made.open(at, cx);
        });
    }

    /// Whether Escape can lead back to `place` in a slot.
    fn returns_to(&self, second: bool, place: &str) -> bool {
        let slot = if second { self.second.as_ref() } else { Some(&self.first) };
        slot.and_then(|slot| slot.made.get(place)).is_some_and(|made| made.returns())
    }

    /// The place Escape leads to from the one that has the keys, when it is not the letters.
    pub(super) fn back(&self) -> Option<&'static PlaceDef> {
        let second = self.on_second && self.second.is_some();
        self.back.filter(|(slot, place)| *slot == second && self.active().place != *place).and_then(|(_, place)| def(place))
    }

    /// Says something for a moment.
    pub fn say(&mut self, app: &GlyphCraftApp, now: f64, words: String) {
        self.tell(app, said::Said::passing(words, now));
    }

    /// Commits the change a place has open, before something else touches the font.
    pub fn settle(&mut self, app: &mut GlyphCraftApp) {
        if self.change.take().is_some() {
            app.sent.push(Msg::Change(Preview::Commit));
        }
        self.forget();
    }

    /// Tells the places that no change is open any more.
    fn forget(&mut self) {
        self.change = None;
        for slot in std::iter::once(&mut self.first).chain(self.second.as_mut()) {
            if let Some(place) = slot.made.get_mut(slot.place) {
                place.settle();
            }
        }
    }

    /// Shows what the app says: a notice, or why something failed ([`said`]).
    fn listen(&mut self, app: &mut GlyphCraftApp) {
        let failed = std::mem::take(&mut app.status_failed);
        if let Some(told) = self.told.take().filter(|told| !failed && told.words == app.status) {
            self.status_seen.clone_from(&app.status);
            let now = app.window.as_ref().map_or(0.0, |ctx| ctx.input(|i| i.time));
            self.tell(app, said::Said::of_masters(told, said::step_of(app), now));
            return;
        }
        if app.status == self.status_seen && !failed {
            return;
        }
        self.status_seen.clone_from(&app.status);
        // What came with opening the font stands above the places, with a button for the rest of it.
        if !failed && crate::app::open_report::first_warning(app).is_some_and(|w| app.status.starts_with(w)) {
            return;
        }
        let words = crate::app::plain_text::status(&app.status);
        let words = app.session.font().map_or_else(|_| words.to_string(), |font| crate::app::plain_text::with_names(&words, font).into_owned());
        // A message begins with the label of its command.
        let words = match words.split_once(": ") {
            Some((head, rest)) => format!("{}: {rest}", crate::app::names::step(head)),
            None => words,
        };
        let now = app.window.as_ref().map_or(0.0, |ctx| ctx.input(|i| i.time));
        if words.is_empty() {
            self.said = None;
        } else {
            self.tell(app, said::Said::status(&app.status, words, failed, now));
        }
    }

    /// Hands the replies that came to the places that asked for them.
    fn deliver(&mut self, app: &mut GlyphCraftApp, ui: &Ui) {
        for (question, out) in std::mem::take(&mut self.answers) {
            if let Some(gone) = question.gone {
                if out.is_ok() {
                    let words = gone.told(&Env::of(ui).words::<GoneWords>());
                    self.tell(app, said::Said::undoable(words, said::step_of(app), ui.input(|i| i.time)));
                }
                continue;
            }
            let second = self.second.as_ref().is_some_and(|s| s.id == question.slot);
            if second || self.first.id == question.slot {
                self.with_place(app, second, question.place, |made, cx| made.answer(question.tag, &out, cx));
            }
        }
    }

    /// The menus are opening, or Search, which lists their rows: what they say must be true of the font and the letter as
    /// they are.
    pub fn menus_open(&mut self, app: &mut GlyphCraftApp) {
        self.settle(app);
        self.point(app);
        self.old_models_due = true;
    }

    /// The name of the weight one holds when it lies between masters and has no drawing that is open.
    pub fn between(&self) -> Option<String> {
        let weight = self.active_doc()?.weights.get(self.active().focus.weight)?;
        weight.drawn.is_none().then(|| weight.name.clone())
    }

    /// Points the old window at the letter and weight one holds: commands of the menus take their targets from it.
    /// Edit while one draws, and Glyphs, keep it there themselves; beside Edit, Glyphs takes it only for the command.
    pub fn point(&self, app: &mut GlyphCraftApp) {
        let slot = self.active();
        app.view.between = self.between();
        let Some(doc) = self.active_doc() else { return };
        let master = doc.weights.get(slot.focus.weight).and_then(|w| w.nearest());
        if !slot.points_itself() {
            point(app, &slot.focus.glyph, master);
        } else if slot.place == super::glyphs::DEF.id && self.other(self.on_second) == Some(super::edit::DEF.id) {
            super::glyphs::take_menus(app, master);
        }
    }

    /// Lends the place of a slot what it needs. `None` without a document.
    pub fn with<R>(&mut self, app: &mut GlyphCraftApp, second: bool, f: impl FnOnce(&mut dyn Place, &mut PlaceCx<'_>) -> R) -> Option<R> {
        let place = if second { self.second.as_ref()?.place } else { self.first.place };
        self.with_place(app, second, place, f)
    }

    /// [`Places::with`] for a place that need not be the one the slot shows.
    pub(in crate::places) fn with_place<R>(
        &mut self,
        app: &mut GlyphCraftApp,
        second: bool,
        place: &'static str,
        f: impl FnOnce(&mut dyn Place, &mut PlaceCx<'_>) -> R,
    ) -> Option<R> {
        self.part_rows();
        let doc = match self.doc_of(second) {
            Some(doc) => Rc::clone(doc),
            None if place == super::start::DEF.id => Rc::clone(&self.nothing),
            None => return None,
        };
        let linked = self.linked();
        let active = self.on_second == second;
        let other = self.other(second);
        let back = self.back.filter(|(slot, from)| *slot == second && *from != place).map(|(_, from)| from);
        let slot = if second { self.second.as_mut()? } else { &mut self.first };
        let id = slot.id;
        let mut made = slot.made.remove(place)?;
        // A linked second place reads and changes the first one's letter and weight.
        let mut focus = if second && linked { self.first.focus.clone() } else { slot.focus.clone() };
        let (asked, weight) = (focus.asked, focus.weight);
        let mut asks = Vec::new();
        let mut change = self.change;
        let (out, ended, doc) = {
            let window = &self.window;
            let folded = |section: &str| window.is_folded(place, section);
            let view = View { doc, weight: focus.weight, store: Rc::clone(&self.store) };
            let ink = &self.ink;
            let mut cx = PlaceCx {
                place,
                slot: id,
                second,
                view,
                focus: &mut focus,
                ink,
                rows: &self.rows,
                languages: &mut self.languages,
                active,
                other,
                back,
                asks: &mut asks,
                folded: &folded,
                change: &mut change,
                repairs: &mut self.repairs,
                ended: false,
                app: &mut *app,
            };
            let out = f(made.as_mut(), &mut cx);
            (out, cx.ended, cx.view.doc)
        };
        self.change = change;
        // The place took hold of a weight of another row.
        let turned = self.doc_of(second).is_some_and(|now| !now.stands_as(&doc));
        if focus.asked == asked && (turned || focus.weight != weight) {
            focus.why = Why::Weight;
        }
        // A letter that was asked for in this call is asked for where the row goes after it.
        let letter = Some(focus.why).filter(|why| focus.asked != asked && matches!(why, Why::Letter(_)));
        let slot = if second { self.second.as_mut()? } else { &mut self.first };
        slot.made.insert(place, made);
        slot.focus = focus.clone();
        if turned {
            self.turn_to(second, doc);
        }
        if ended {
            // A change the place began after that goes on.
            let open = self.change;
            self.forget();
            self.change = open;
        }
        if second && linked {
            self.first.focus = focus.clone();
        }
        if !second
            && linked
            && let Some(second) = &mut self.second
        {
            second.focus = focus;
        }
        for ask in asks {
            match ask {
                Ask::Go { place: to, mut at } => {
                    if place == super::info::ID {
                        // What Font Info leads to shows in the window under it.
                        self.info = super::info::window::Window::default();
                    }
                    // A place that shows beside this one is not shown twice: the letter opens there.
                    let beside = to != place && self.other(second) == Some(to);
                    if beside {
                        self.on_second = !second;
                    }
                    // The place of a weight in this row says nothing in the row of the other side.
                    let asked = at.get("weight").and_then(Value::as_u64).and_then(|weight| usize::try_from(weight).ok());
                    if beside
                        && !self.linked()
                        && at.get(super::STAND).is_none()
                        && let Some(weight) = asked.and_then(|asked| self.doc_of(second)?.weights.get(asked)).filter(|w| !w.location.is_empty())
                    {
                        let stand = json!(weight.location);
                        super::put(&mut at, super::STAND, stand);
                    }
                    if let Some(stand) = at.as_object_mut().and_then(|at| at.remove(super::STAND)) {
                        self.stand_for(app, second != beside, &stand, &mut at);
                    }
                    self.go(app, second != beside, to, &at);
                    if to == super::edit::DEF.id && to != place && !beside && self.returns_to(second, place) {
                        self.back = Some((second, place));
                    }
                }
                Ask::Stand(location) => {
                    self.stand(app, second, &location);
                    if let Some(letter) = letter {
                        let linked = self.linked();
                        let sides = std::iter::once((false, &mut self.first)).chain(self.second.as_mut().map(|slot| (true, slot)));
                        sides.filter(|(side, _)| linked || *side == second).for_each(|(_, slot)| slot.focus.why = letter);
                    }
                }
                Ask::Say(words) => {
                    let now = app.window.as_ref().map_or(0.0, |ctx| ctx.input(|i| i.time));
                    self.say(app, now, words);
                }
                Ask::SayUndo(words) => {
                    let now = app.window.as_ref().map_or(0.0, |ctx| ctx.input(|i| i.time));
                    self.tell(app, said::Said::undoable(words, said::step_of(app), now));
                }
                Ask::SayOpen(words, letters) => {
                    let now = app.window.as_ref().map_or(0.0, |ctx| ctx.input(|i| i.time));
                    self.tell(app, said::Said::opening(words, letters, now));
                }
                Ask::SayDo(words, button, command) => {
                    let now = app.window.as_ref().map_or(0.0, |ctx| ctx.input(|i| i.time));
                    self.tell(app, said::Said::doing(words, said::Does { button, command, step: said::step_of(app) }, now));
                }
                Ask::Fire(command) => fire(self, app, command),
                Ask::Fold { section, folded } => self.window.fold(place, section, folded),
            }
        }
        Some(out)
    }

    /// Without a font the window shows Start. A font that opens, `other` than the one before, shows in the place its
    /// `file` showed last, else in Edit, or in Glyphs while none of its characters is drawn. Going over to a font that was
    /// here before leaves the place.
    fn start_or_go_on(&mut self, other: bool, file: Option<&str>) {
        let start = super::start::DEF.id;
        let Some(doc) = &self.doc else {
            if self.first.place != start {
                self.before = Some(self.first.place);
                self.show(false, start);
            }
            self.on_second = false;
            return;
        };
        let new = other && !self.met.contains(&doc.id);
        if new {
            self.met.push(doc.id);
        }
        if new || (other && self.first.place == start) {
            let kept = file.and_then(|file| self.visits.of(file)).and_then(def).filter(|d| d.shows);
            let drawn = doc.font.glyphs.iter().any(|g| !g.unicodes.is_empty() && g.layers.iter().any(|l| !l.shapes.is_empty()));
            let first = if drawn { super::edit::DEF.id } else { super::glyphs::DEF.id };
            let place = kept.map_or(first, |d| d.id);
            // It is not shown twice: beside the same place the first one stays.
            if self.first.place == start || self.other(false) != Some(place) {
                self.show(false, place);
            }
            self.back = None;
            self.old_models_due = true;
        }
        self.before = None;
        // Change and Compare show for a job, and Start for no font: none of them is where one works on this one.
        let works = self.first.place != start && self.first.def().shows;
        if let Some(file) = file.filter(|_| works) {
            self.visits.note(file, self.first.place);
        }
    }

    /// The glyph and the weight one looks at in the place that has the keys.
    fn looks(&self) -> used::Looks {
        let focus = &self.active().focus;
        let weight = self.active_doc().and_then(|doc| doc.weights.get(focus.weight));
        let (place, drawn) = weight.map(|weight| (weight.location.clone(), weight.drawn.clone())).unwrap_or_default();
        used::Looks { glyph: Arc::clone(&focus.glyph), place, drawn }
    }

    /// Takes the weight in passing ([`Doc::passing`]) out of a row once no side holds it.
    fn pass(&mut self) {
        self.part_rows();
        let tag = |doc: &Doc| Some(doc.font.axes.get(doc.along?)?.tag.clone());
        let holds = |doc: &Doc, slot: &Slot| Some(slot.focus.weight) == doc.passing;
        if let Some(doc) = &self.doc {
            let other = self.second.as_ref().filter(|_| self.apart.is_none());
            if !holds(doc, &self.first)
                && !other.is_some_and(|slot| holds(doc, slot))
                && let Some(tag) = tag(doc)
            {
                self.beside.remove(&tag);
            }
        }
        if let (Some(own), Some(slot)) = (&mut self.apart, &self.second)
            && !holds(&own.doc, slot)
            && let Some(tag) = tag(&own.doc)
        {
            own.beside.remove(&tag);
        }
    }

    /// Reads the font again when it changed, and keeps the held letter and weight inside it.
    pub fn read(&mut self, app: &mut GlyphCraftApp) {
        self.part_rows();
        let other = self.doc.as_ref().map(|d| d.id) != app.session.active().map(|d| d.id);
        if other {
            self.beside.clear();
            self.apart = None;
        }
        // The drawing one holds went to another width: its row goes along.
        let first = self.doc.as_ref().and_then(|old| moved(old, &self.active_on_row().focus, app));
        self.beside = first.unwrap_or_else(|| std::mem::take(&mut self.beside));
        if let (Some(own), Some(slot)) = (&mut self.apart, &self.second)
            && let Some(moved) = moved(&own.doc, &slot.focus, app)
        {
            own.beside = moved;
        }
        let doc = Doc::read_at(&mut app.session, self.doc.as_ref(), &self.beside);
        if let (Some(doc), Some(window)) = (&doc, &app.window) {
            doc.window.get_or_init(|| window.clone());
        }
        let old = std::mem::replace(&mut self.doc, doc);
        let file = app.session.active().and_then(|d| d.path.as_ref()).map(|p| p.to_string_lossy().into_owned());
        self.start_or_go_on(other, file.as_deref());
        let Some(doc) = self.doc.clone() else {
            self.rows = Rows::default();
            return;
        };
        if other {
            self.store = Rc::default();
        }
        self.languages.show(doc.id, file);
        let own = self.apart.take().map(|Apart { beside, doc: old }| {
            let session = &mut app.session;
            let doc = doc.standing(&beside, std::slice::from_ref(&old), || session.designspace().ok());
            (Apart { beside, doc }, old)
        });
        go_on(&mut self.first.focus, old.as_ref(), &doc);
        if let Some(second) = &mut self.second {
            match &own {
                Some((own, old)) => go_on(&mut second.focus, Some(old), &own.doc),
                None => go_on(&mut second.focus, old.as_ref(), &doc),
            }
        }
        self.apart = own.map(|(own, _)| own);
        self.part_rows();
        self.bring(app, &doc);
    }

    /// Tells the places that show of the font that was read ([`Place::read`]).
    fn bring(&mut self, app: &GlyphCraftApp, doc: &Rc<Doc>) {
        self.rows.go_on(doc);
        let with = Reads { settings: app.session.settings(), languages: self.languages.now(), weight: doc.weights.get(doc.start) };
        let two = self.two();
        for slot in std::iter::once(&mut self.first).chain(self.second.as_mut().filter(|_| two)) {
            if let Some(place) = slot.made.get_mut(slot.place) {
                place.read(doc, &with);
            }
        }
    }

    /// The slot whose weight the first row follows: the one that has the keys, where both have that row.
    fn active_on_row(&self) -> &Slot {
        if self.linked() { self.active() } else { &self.first }
    }
}

/// Where the row of `old` is to stand when the drawing held in it moved on the other axes since the last pass.
fn moved(old: &Doc, focus: &Focus, app: &GlyphCraftApp) -> Option<weights::Beside> {
    let font = &app.session.active()?.font;
    if Arc::ptr_eq(&old.font.masters, &font.masters) || !Arc::ptr_eq(&old.font.axes, &font.axes) {
        return None;
    }
    let id = old.weights.get(focus.weight)?.drawn.as_ref()?;
    let (was, now) = (old.font.master(id).ok()?, font.master(id).ok()?);
    let elsewhere = |i: usize| Some(i) != old.along && (axes::design_value(&was.location, i) - axes::design_value(&now.location, i)).abs() > 1e-6;
    (0..font.axes.len()).any(elsewhere).then(|| weights::beside(font, old.along, &now.location))
}

/// What a side held in the row of `old` it goes on holding in that of `doc`, wherever the weight stands now. In a font that
/// was opened it is the weight that begins.
fn go_on(focus: &mut Focus, old: Option<&Rc<Doc>>, doc: &Doc) {
    match old.filter(|old| old.id == doc.id) {
        None => focus.weight = doc.start,
        Some(old) if !Rc::ptr_eq(&old.weights, &doc.weights) => {
            if let Some(held) = old.weights.get(focus.weight) {
                let as_heavy = if doc.stands_as(old) { None } else { held.across(&doc.weights, doc.along) };
                let drawn = doc.weights.iter().position(|w| w.drawn.is_some() && w.drawn == held.drawn);
                focus.weight = drawn.or(as_heavy).or_else(|| held.again(&doc.weights)).unwrap_or(doc.start);
            }
        }
        Some(_) => {}
    }
    focus.weight = focus.weight.min(doc.weights.len().saturating_sub(1));
    if doc.font.glyph(&focus.glyph).is_none() {
        focus.glyph = first_letter(doc).unwrap_or_else(|| "".into());
    }
}

impl Places {
    /// The place on the axes of the weight each slot holds.
    fn held_places(&self) -> Vec<Vec<f64>> {
        let sides = std::iter::once((false, &self.first)).chain(self.second.as_ref().map(|slot| (true, slot)));
        let at = |(second, slot): (bool, &Slot)| Some(self.doc_of(second)?.weights.get(slot.focus.weight)?.location.clone());
        sides.map(|side| at(side).unwrap_or_default()).collect()
    }
}

/// Shows the window for one frame. The state is taken out of the app for the pass, so places can be lent both.
pub fn show(app: &mut GlyphCraftApp, ui: &mut Ui) {
    let Some(mut places) = app.places.take() else { return };
    app.view.between = places.between();
    let begun = timing::clock();
    // Before a place reads the font.
    places.give_left(app);
    let repaired = timing::time("repairs", || places.repairs.poll(app, ui));
    places.pass();
    timing::time("read", || places.read(app));
    timing::time("renew", || places.store.renew(&mut app.session, places.held_places()));
    // What a place says of a command it asked for stands in the place of the command's own notice; a failure is said as the
    // window words it.
    if app.status_failed {
        places.deliver(app, ui);
        places.listen(app);
    } else {
        places.listen(app);
        places.deliver(app, ui);
    }
    if let Some(words) = repaired {
        places.say(app, ui.input(|i| i.time), words);
    }
    if let Some(words) = places.too_large(ui) {
        places.say(app, ui.input(|i| i.time), words);
    }
    places.ink.begin();
    let searching = places.search.open;
    let now = used::Begin {
        slot: places.active().id,
        place: places.active().place,
        font: app.session.active().map(|doc| (doc.id, doc.revision)),
        looks: places.looks(),
        ran: app.sent.is_empty(),
        waits: searching,
    };
    if used::begin(ui.ctx(), now) {
        let words = Env::of(ui).words::<FrameWords>();
        places.say(app, ui.input(|i| i.time), words.nothing_to_delete.as_str().to_string());
    }
    edit_frame::begin(&mut places, app);
    app.places = Some(places);
    panels::begin(app);
    if searching {
        crate::dialogs::windows::note_search(ui.ctx());
    }
    crate::dialogs::windows::note_popups(ui.ctx());
    // The menus are the title bar and the places a row under it, else the places are the title bar. Both rows have a
    // fixed height: a slot as high as its content would run it twice in a pass, and each of its buttons with it.
    let menus = menu_bar::drawn(app);
    AppShell::new(WindowKey::main())
        .title_bar(
            |_: &GlyphCraftApp| None,
            move |ui, _, app: &mut GlyphCraftApp| {
                timing::time("top", || {
                    lent(app, |places, app| if menus { menu_bar::show(ui, places, app) } else { top::title_bar(ui, places, app) })
                });
            },
        )
        .top(
            ShellSlot::new("glyphcraft.places").visible(menus),
            |_: &GlyphCraftApp| None,
            |ui, cx, app: &mut GlyphCraftApp| timing::time("top", || lent(app, |places, app| top::row(ui, cx.rect, places, app))),
        )
        .body(|ui: &mut Ui, cx: &mut BodyCx<'_>, app: &mut GlyphCraftApp| {
            lent(app, |places, app| body(ui, places, app));
            lent(app, |places, app| panels::show(ui, places, app));
            lent(app, |places, app| info::window::show(ui, places, app));
            lent(app, |places, app| after(ui, places, app));
            crate::shell::command_palette::show(ui, cx, app);
            crate::shell::context_menu::show(ui, cx, app);
            crate::canvas::text::edit::shell_pass(ui, cx, app);
            if let Some(dialogs) = cx.dialogs() {
                dialogs.with(|host| crate::dialogs::run(host, app));
            }
        })
        .show(ui, app);
    let Some(mut places) = app.places.take() else { return };
    let ctx = ui.ctx().clone();
    // Letters between the masters that came into view are made now, and the pass runs again with them.
    if timing::time("between", || places.store.fulfil(&mut app.session)) {
        ctx.request_discard("letters of a weight between masters");
        ctx.request_repaint();
    }
    if !app.sent.is_empty() {
        ctx.request_repaint();
    }
    if let (Some(a), Some(b)) = (begun, timing::clock()) {
        places.times.push_back(((b - a) * 1000.0) as f32);
        while places.times.len() > TIMES {
            places.times.pop_front();
        }
    }
    app.places = Some(places);
}

/// Lends the window's state beside the app.
fn lent<R: Default>(app: &mut GlyphCraftApp, f: impl FnOnce(&mut Places, &mut GlyphCraftApp) -> R) -> R {
    let Some(mut places) = app.places.take() else { return R::default() };
    let out = f(&mut places, app);
    app.places = Some(places);
    out
}

fn body(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    let look = Look::of(ui);
    let whole = ui.max_rect();
    ui.painter().rect_filled(whole, 0.0, look.pane);
    // As it was before the pass: what a place does in it shows in the next one.
    let has_foot = foot_of(places);
    let (mut rest, row) = split_bottom(whole, if has_foot.is_some() { size::foot() } else { 0.0 });
    places.weights_row = None;
    if let Some(notice) = crate::app::open_report::notice(app) {
        let (row, below) = split_top(rest, NOTICE);
        rest = below;
        kit::part(ui, row, "notice", egui::Layout::top_down(egui::Align::Min), |ui| crate::shell::bars::notice(ui, &notice, &mut app.sent));
    }
    if places.two() {
        let (first, second) = divide(rest, places.window.beside, places.window.share);
        slot::show(ui, first, places, app, false);
        slot::show(ui, second, places, app, true);
        divider(ui, rest, second, places);
    } else {
        slot::show(ui, rest, places, app, false);
    }
    // After the places, so that what they took is gone.
    window_keys(ui, places, app);
    if foot_of(places) != has_foot {
        ui.ctx().request_repaint();
    } else if let Some(second) = has_foot {
        timing::time("foot", || foot(ui, row, places, app, second));
        // Its fields come after the keys of the window.
        if !places.search.open && !crate::dialogs::windows::modal_open(ui.ctx()) {
            gives_back(ui.ctx(), places);
        }
    }
    search::show(ui, places, app);
    crate::places::glyphs::new::show(ui, places, app);
    let above = said::show(ui, whole.with_max_y(row.top()), places, app);
    crate::shell::disk_watch::show(ui, whole, above, app);
}

/// Tells the places that every field was drawn.
fn after(ui: &Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    for second in [false, true] {
        places.with(app, second, |made, cx| made.after(ui, cx));
    }
}

/// The room of the two places.
fn divide(rect: Rect, beside: Beside, share: f32) -> (Rect, Rect) {
    match beside {
        Beside::Right => {
            let at = (rect.right() - rect.width() * share).round();
            (Rect::from_min_max(rect.min, pos2(at, rect.bottom())), Rect::from_min_max(pos2(at, rect.top()), rect.max))
        }
        Beside::Below => {
            let at = (rect.bottom() - rect.height() * share).round();
            (Rect::from_min_max(rect.min, pos2(rect.right(), at)), Rect::from_min_max(pos2(rect.left(), at), rect.max))
        }
    }
}

/// The line between two places, which one can drag.
fn divider(ui: &mut Ui, rest: Rect, second: Rect, places: &mut Places) {
    let words = Env::of(ui).words::<FrameWords>();
    let look = Look::of(ui);
    let across = places.window.beside == Beside::Right;
    let edge = if across {
        ui.painter().vline(second.left() + 0.5, second.y_range(), egui::Stroke::new(1.0, look.split))
    } else {
        ui.painter().hline(second.x_range(), second.top() + 0.5, egui::Stroke::new(1.0, look.split))
    };
    let _ = edge;
    let (grip, cursor) = if across {
        (Rect::from_x_y_ranges(second.left() - 5.0..=second.left() + 3.0, second.y_range()), egui::CursorIcon::ResizeColumn)
    } else {
        (Rect::from_x_y_ranges(second.x_range(), second.top() - 4.0..=second.top() + 5.0), egui::CursorIcon::ResizeRow)
    };
    if let Some(at) = slot::grip(ui, grip, "second", words.width_second.as_str(), cursor) {
        let share = if across { (rest.right() - at.x) / rest.width().max(1.0) } else { (rest.bottom() - at.y) / rest.height().max(1.0) };
        places.window.share = share.clamp(0.2, 0.8);
    }
}

pub(super) fn split_bottom(rect: Rect, height: f32) -> (Rect, Rect) {
    let at = (rect.bottom() - height).max(rect.top());
    (Rect::from_min_max(rect.min, pos2(rect.right(), at)), Rect::from_min_max(pos2(rect.left(), at), rect.max))
}

pub(super) fn split_top(rect: Rect, height: f32) -> (Rect, Rect) {
    let at = (rect.top() + height).min(rect.bottom());
    (Rect::from_min_max(rect.min, pos2(rect.right(), at)), Rect::from_min_max(pos2(rect.left(), at), rect.max))
}

/// The keys a field edits its text with. The framework leaves them in the window's input while one types, so without this
/// Delete would also ask to take out a letter of the font, and an arrow would go to the next one.
const EDITING: [Key; 11] = [
    Key::Enter,
    Key::Backspace,
    Key::Delete,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::ArrowUp,
    Key::ArrowDown,
    Key::Home,
    Key::End,
    Key::PageUp,
    Key::PageDown,
];

/// Gives the keyboard to the canvas after Enter in a field, or a pick in a menu with the pointer, in this pass.
fn gives_back(ctx: &egui::Context, places: &Places) {
    if kit::menu_left(ctx) || (WindowHost::of(ctx).typing() && kit::typing_ended(ctx)) {
        let _ = focus::request(ctx, FocusTarget::Id(places.active().id.with("canvas")));
    }
}

/// A key or a text that nothing took.
struct Came {
    event: Event,
    /// Whether Delete goes on to what was used last from the window it came in.
    reaches: bool,
    /// As in [`Press::handed`].
    handed: bool,
}

/// Whether a text without a key goes to the place. A control that has the keyboard, such as an open menu, may have read it;
/// for a caret on the canvas it is left over all the same, as the letters with their keys are.
fn is_for_place(ctx: &egui::Context, places: &Places) -> bool {
    let slot = places.active();
    let caret = || slot.made.get(slot.place).is_some_and(|made| made.takes_text());
    let covered = || used::menu_open(ctx) || (places.info.open && places.info.front);
    focus::document_focused(ctx) || !focus::has_any(ctx) || (caret() && !covered())
}

/// The keys that nothing took: the place's first, then the window's.
fn window_keys(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    let ctx = ui.ctx().clone();
    // What came in the windows of floating panels and nothing there took is for the window too, and the keys of the search
    // and of Undo and Redo from every window one works beside.
    let mut floating = std::mem::take(&mut places.dock.keys);
    floating.extend(crate::dialogs::windows::passed_on(&ctx).into_iter().map(|event| (event, false)));
    let floating = floating.into_iter().map(|(event, reaches)| Came { event, reaches, handed: true });
    if places.search.open || crate::dialogs::windows::modal_open(&ctx) {
        return;
    }
    let second = places.on_second && places.second.is_some();
    // Whether a field had the keyboard when these keys came.
    let typing = WindowHost::of(&ctx).typing();
    gives_back(&ctx, places);
    let canvas = places.active().id.with("canvas");
    // The menu under the font's name gives the keyboard back to the name, in a pass after the one it closes in.
    if places.leaves_name && !places.font_menu {
        let on_name = ctx.memory(|m| m.focused()) == Some(top::font_name());
        if on_name {
            let _ = focus::request(&ctx, FocusTarget::Id(canvas));
        }
        places.leaves_name = !on_name && !focus::document_focused(&ctx);
    }
    // A button that has the keyboard, as the opener of a menu that was closed: Enter and Space press it.
    let on_canvas = focus::document_focused(&ctx) || crate::canvas::text::text_mode(&app.view);
    let focused = ctx.memory(|m| m.focused()).filter(|id| !typing && !on_canvas && !kit::keeps_keys(&ctx, *id));
    let button = focused.and_then(|id| ctx.read_response(id)).filter(|response| response.sense.senses_click());
    let own = keys::unclaimed_events(&ctx).into_iter().map(|event| Came { event, reaches: true, handed: false });
    let mut events = own.chain(floating).peekable();
    while let Some(Came { event, reaches, handed }) = events.next() {
        let (key, repeat, modifiers) = match event {
            Event::Key { key, pressed: true, repeat, modifiers, .. } => (key, repeat, modifiers),
            Event::Text(text) if is_for_place(&ctx, places) => {
                let _ = places.with(app, second, |made, cx| made.typed(ui, &text, handed, cx));
                continue;
            }
            _ => continue,
        };
        // What a key types comes right after it.
        let text = events.next_if(|came| came.handed == handed && matches!(came.event, Event::Text(_)));
        if typing && (EDITING.contains(&key) || writes(key, modifiers)) {
            continue;
        }
        if matches!(key, Key::Enter | Key::Space) && button.as_ref().is_some_and(egui::Response::clicked) {
            continue;
        }
        let text = text.and_then(|came| if let Event::Text(text) = came.event { Some(text) } else { None });
        let press = Press { key, mods: modifiers, repeat, text: text.as_deref().and_then(one), handed };
        if panels::key(places, app, press) || info::window::key(places, press) {
            continue;
        }
        if used::is_delete(key) && !is_for_middle(&ctx, places, press, reaches) {
            continue;
        }
        let mut taken = places.with(app, second, |made, cx| made.key(ui, press, cx)).unwrap_or(false);
        // Several characters, as a dead key leaves them that does not go with the letter after it.
        if let Some(text) = text.filter(|_| press.text.is_none()) {
            taken |= places.with(app, second, |made, cx| made.typed(ui, &text, handed, cx)).unwrap_or(false);
        }
        if !taken {
            // What is dragged goes on: no key leads to another place or weight until the pointer is let go.
            let drags = ctx.input(|i| i.pointer.any_down());
            window_key(places, app, second, press, drags);
        } else if button.is_some() {
            // The person goes on in the place, and so does the keyboard.
            let _ = focus::request(&ctx, FocusTarget::Id(canvas));
        }
    }
}

/// Whether Delete goes on to the middle of the place. Used last was another part, that one's trash can gets it instead, once
/// for a key that is held; with other keys held and during a drag it does nothing. Neither does it from a floating window
/// while a part outside of that window is what was used last (`reaches` is false), nor while a menu or popover is open, which is what one uses then.
fn is_for_middle(ctx: &egui::Context, places: &Places, press: Press, reaches: bool) -> bool {
    if !reaches || used::menu_open(ctx) {
        return false;
    }
    let slot = places.active();
    if used::is_middle(ctx, slot.id, slot.place) {
        return true;
    }
    if press.mods == Modifiers::NONE && !press.repeat && !ctx.input(|i| i.pointer.any_down()) {
        used::give(ctx, false);
    }
    false
}

/// The character `text` is, when it is one.
pub(super) fn one(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

fn window_key(places: &mut Places, app: &mut GlyphCraftApp, second: bool, press: Press, drags: bool) {
    let bare = press.mods == Modifiers::NONE;
    if search::is_key(press.key, press.mods) {
        places.menus_open(app);
        places.font_menu = false;
        places.search.begin();
        return;
    }
    // The menus' own undo is off until there is a step; a change still open, and what a place takes back itself, goes all
    // the same. A step of the font comes here when a window beside the font has the keyboard: craft keeps Undo
    // and Redo from a button or a list there.
    let refused = |id: &str, can: fn(&Doc) -> bool| places.doc.as_ref().is_some_and(|doc| can(doc)) && app.catalog.custom().get(id).is_none();
    let undoes = app.session.interaction().is_some() || places.undoes() || refused("edit.undo", |doc| doc.can_undo);
    let redoes = places.redoes() || refused("edit.redo", |doc| doc.can_redo);
    if press.mods.command && press.key == Key::Z && !press.mods.shift && !press.mods.alt && undoes {
        fire(places, app, CommandRef::new("edit.undo"));
        return;
    }
    if press.mods.command && press.key == Key::Z && press.mods.shift && !press.mods.alt && redoes {
        fire(places, app, CommandRef::new("edit.redo"));
        return;
    }
    if !bare || press.repeat || drags {
        return;
    }
    match press.key {
        Key::Backslash => places.show_panes(None),
        Key::Escape => {
            let to = places.back().unwrap_or(&super::glyphs::DEF);
            places.go(app, second, to.id, &Value::Null);
        }
        key => {
            let to = places.shown().find(|d| d.key == Some(key)).map(|d| d.id);
            if let Some(to) = to {
                places.go(app, second, to, &Value::Null);
            } else if let Some(tool) = moved::tool_of_key(key) {
                // Along with what one looks at in this place.
                let slot = places.active();
                let leads = slot.made.get(slot.place).map(|made| made.leads());
                let mut at = leads.filter(Value::is_object).unwrap_or_else(|| json!({}));
                super::put(&mut at, "tool", tool);
                places.go(app, second, super::edit::DEF.id, &at);
            }
        }
    }
}

/// Whether the row at the bottom is there, and whether it is the second place's: the one with the keyboard comes first.
fn foot_of(places: &Places) -> Option<bool> {
    let has = |second: bool| {
        let slot = if second { places.second.as_ref() } else { Some(&places.first) };
        slot.and_then(|slot| slot.made.get(slot.place)).is_some_and(|made| made.has_foot())
    };
    let active = places.on_second && places.second.is_some();
    [active, !active].into_iter().find(|second| places.doc.is_some() && has(*second))
}

/// The row at the bottom, which a place fills.
fn foot(ui: &mut Ui, row: Rect, places: &mut Places, app: &mut GlyphCraftApp, second: bool) {
    let look = Look::of(ui);
    ui.painter().rect_filled(row, 0.0, look.frame);
    ui.painter().hline(row.x_range(), row.top() + 0.5, look.rule());
    let inside = Rect::from_min_max(row.min + vec2(gap::S, 1.0), row.max - vec2(gap::S, 0.0));
    places.with(app, second, |made, cx| {
        if !made.clean() {
            kit::part(ui, inside, "foot", egui::Layout::left_to_right(egui::Align::Center), |ui| made.foot(ui, cx));
        }
    });
}

/// The app committed the change a place had open, or it could not begin.
pub fn change_ended(app: &mut GlyphCraftApp) {
    if let Some(places) = &mut app.places {
        places.forget();
    }
}

/// A command made the letter `name` for one to draw: Edit goes to it when it has the keys.
pub(crate) fn go_to_made(app: &mut GlyphCraftApp, name: &str) {
    let Some(places) = &mut app.places else { return };
    let slot = places.second.as_mut().filter(|_| places.on_second).unwrap_or(&mut places.first);
    if slot.place == super::edit::DEF.id {
        slot.focus.glyph = name.into();
    }
}

/// Letters came into the font from outside the places, and are chosen: Glyphs shows them, or Font View in the window with
/// panels.
pub(crate) fn show_letters(app: &mut GlyphCraftApp) {
    let command = match &app.places {
        None if app.font_view_shows() => return,
        None => CommandRef::new("fontView.show"),
        Some(places) => {
            let glyphs = super::glyphs::DEF.id;
            if places.first.place == glyphs || places.second.as_ref().is_some_and(|slot| slot.place == glyphs) {
                return;
            }
            CommandRef::with_params("places.go", json!({ "place": glyphs, "second": places.on_second && places.second.is_some() }))
        }
    };
    app.sent.push(Msg::Shell(command));
}

/// Something from outside the places is about to run (a menu, a shortcut, the control channel, a dialog). What the
/// places have under way ends first, in the queue before it, and the old window's models follow once, since dialogs
/// read them.
pub fn outside_command(app: &mut GlyphCraftApp) {
    let Some(mut places) = app.places.take() else { return };
    places.settle(app);
    places.point(app);
    places.old_models_due = true;
    app.places = Some(places);
}

/// `read` with the old window at the letter and weight one holds (a macro being recorded reads the choice from it).
/// What the places have under way goes on, and Edit beside the place that has the keys gets the old window back.
pub(crate) fn at_held<R>(app: &mut GlyphCraftApp, read: impl FnOnce(&GlyphCraftApp) -> R) -> R {
    let Some(mut places) = app.places.take() else { return read(app) };
    let before = old_window(app);
    places.point(app);
    let now = old_window(app);
    let moved = now != before;
    places.old_models_due |= moved;
    let beside = edit_beside(&places);
    app.places = Some(places);
    let out = read(app);
    if moved && beside {
        give_back(app, Some(now));
    }
    out
}

/// Whether Edit shows beside the place that has the keys, which is another one.
fn edit_beside(places: &Places) -> bool {
    places.active().place != super::edit::DEF.id && places.other(places.on_second) == Some(super::edit::DEF.id)
}

/// The menu rows are read without a menu that opens (`ui.menu.list`): brings them up to date with the letter and the
/// panes that show. A change under way goes on.
pub fn menus_read(app: &mut GlyphCraftApp) {
    let Some(mut places) = app.places.take() else { return };
    places.point(app);
    places.old_models_due = true;
    app.places = Some(places);
    app.drain();
}

/// What the old window shows: whether Font View is in front, the glyph and the master.
type Shown = (bool, Option<String>, Option<String>);

fn old_window(app: &GlyphCraftApp) -> Shown {
    (app.view.tabs.font_view_shows(), app.view.glyph.clone(), app.view.layers.master.clone())
}

/// Commands are about to run. While Edit shows beside the place that has the keys, the old window shows Edit's letter;
/// for the commands it shows what that other place has chosen. What it shows then, when that took a change.
pub(crate) fn take_old_window(app: &mut GlyphCraftApp) -> Option<Shown> {
    if !app.sent.iter().any(|msg| msg.command_id().is_some()) {
        return None;
    }
    let places = app.places.take()?;
    let before = old_window(app);
    if edit_beside(&places) {
        places.point(app);
    }
    app.places = Some(places);
    let now = old_window(app);
    (now != before).then_some(now)
}

/// Hands the old window back to Edit after [`take_old_window`]. When a command went elsewhere in it, Edit finds that in
/// its next pass and goes along.
pub(crate) fn give_back(app: &mut GlyphCraftApp, taken: Option<Shown>) {
    if taken.is_none_or(|taken| taken != old_window(app)) {
        return;
    }
    let Some(places) = app.places.take() else { return };
    let beside = if places.on_second { Some(&places.first) } else { places.second.as_ref() };
    if let (Some(slot), Some(doc)) = (beside, places.doc_of(!places.on_second))
        && app.session.active().is_some_and(|d| d.id == doc.id && d.font.glyph(&slot.focus.glyph).is_some())
    {
        point(app, &slot.focus.glyph, doc.weights.get(slot.focus.weight).and_then(|w| w.nearest()));
    }
    app.places = Some(places);
}

/// Whether a letter is open to draw in: in Edit. The window with panels says so by its tabs.
pub fn letter_open(app: &GlyphCraftApp) -> bool {
    app.places.as_ref().is_none_or(|places| places.active().place == super::edit::DEF.id)
}

/// Hands a view command of the menus to the place that has the keys. `false` when it is for the canvas of the window with
/// panels.
pub fn view(app: &mut GlyphCraftApp, what: Move) -> bool {
    let Some(mut places) = app.places.take() else { return false };
    let second = places.on_second && places.second.is_some();
    places.with(app, second, |made, cx| made.view(what, cx));
    app.places = Some(places);
    true
}

/// The key `places` of `ui.inspect`, while the window with places shows.
pub fn inspect(app: &GlyphCraftApp, state: &mut serde_json::Map<String, Value>) {
    if let Some(places) = &app.places {
        state.insert("places".into(), describe(places, app));
    }
}

/// What `ui.inspect` reports of the window: what stands where, and how long its passes took.
fn describe(places: &Places, app: &GlyphCraftApp) -> Value {
    let slot = |slot: &Slot| json!({ "place": slot.place, "glyph": &*slot.focus.glyph, "weight": slot.focus.weight });
    let mut times: Vec<f32> = places.times.iter().copied().collect();
    times.sort_by(f32::total_cmp);
    let part = |p: f32| times.get(((times.len().saturating_sub(1)) as f32 * p) as usize);
    json!({
        "axes": places.doc.as_ref().map(|doc| doc.scales.iter().map(|s| (s.tag.clone(), json!(s.at))).collect::<serde_json::Map<_, _>>()),
        "first": slot(&places.first),
        "second": places.second.as_ref().map(slot),
        "window": places.arrangement_and_work().write(),
        "setups": places.setups.named.iter().map(|s| s.name.clone()).collect::<Vec<_>>(),
        "said": places.said_words(app),
        "passes": { "count": times.len(), "medianMs": part(0.5), "p95Ms": part(0.95), "maxMs": times.last(), "newestMs": places.times.iter().rev().take(NEWEST).collect::<Vec<_>>() },
    })
}

/// Shows `glyph` in the old window's edit view, in the master `master`.
pub(super) fn point(app: &mut GlyphCraftApp, glyph: &str, master: Option<&str>) {
    let shows = !app.view.tabs.font_view_shows() && app.view.glyph.as_deref() == Some(glyph);
    let drawn = master.is_none() || app.view.layers.master.as_deref() == master;
    if shows && drawn {
        return;
    }
    if !shows && let Err(error) = crate::shell::tabs::show_glyph(app, glyph.to_string()) {
        log::warn!("{error}");
    }
    if !drawn && let Err(error) = crate::shell::masters::select_master(app, &json!({ "master": master })) {
        log::warn!("{error}");
    }
    app.view_changed();
}

/// Fires `command` the way a click in the window does.
pub(super) fn fire(places: &mut Places, app: &mut GlyphCraftApp, command: CommandRef) {
    // The state is lent out for the pass, so `outside_command` does not see it.
    places.settle(app);
    if super::commands::compares(&command) {
        run(places, app, super::edit::panels::compare::command());
        return;
    }
    if matches!(command.id.as_str(), "edit.undo" | "edit.redo") {
        let (second, redo) = (places.on_second && places.second.is_some(), command.id == "edit.redo");
        if places.with(app, second, |place, cx| place.undo(redo, cx)).unwrap_or(false) {
            return;
        }
    }
    if super::commands::by_place(places, app, &command) {
        return;
    }
    run(places, app, command);
}

/// The rest of [`fire`], past what the places would do with `command` themselves. Commit an open change first.
fn run(places: &mut Places, app: &mut GlyphCraftApp, command: CommandRef) {
    places.point(app);
    places.old_models_due = true;
    app.fire(command);
}

#[cfg(test)]
mod keys_tests;
#[cfg(test)]
mod menu_bar_tests;
#[cfg(test)]
mod tests;
