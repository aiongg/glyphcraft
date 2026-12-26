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
//! | [`covered`] | no key and no menu row changes the glyph under what lies over a place |
//! | [`top`] | the top bar: the font and the other open ones, the places, save, undo, redo, panes, search |
//! | [`pane_switches`] | the panes on and off, from the bar, the keys and the View menu |
//! | [`sides`] | where each side stands on the axes, and the letter it shows |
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
pub mod covered;
pub mod finds;
pub mod font_menu;
pub mod menu_bar;
pub mod notes;
pub(crate) mod old_window;
pub mod other_words;
pub mod own_print;
pub mod pane_switches;
pub mod panels;
pub mod said;
pub mod scales;
pub mod search;
pub mod sides;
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
use glyphcraft_engine::font_changes::{ChangeKind, FontChange};
use glyphcraft_model::Font;
use glyphcraft_tools::ViewChange;
use glyphcraft_window::edit::Edit;
use glyphcraft_window::{Action, Desk, State};
use serde_json::{Value, json};

use self::arrange::{Arrangement, Beside, Setups, SlotSetup, Visits};
use self::old_window::Shown;
use super::edit::asked::Wish;
use super::edit::checks::noted::Noted;
use super::edit::checks::repairs::Repairs;
use super::edit::frame::{self as edit_frame, Dock, Handed};
use super::edit::kern::groups::RegroupWords;
use super::edit::part::PartAt;
use super::follow::Answer;
use super::kit::{self, Way, field};
use super::shared::doc::Doc;
use super::shared::ink::Ink;
use super::shared::languages::Chosen;
use super::shared::pan::{Move, Off};
use super::shared::rows::Rows;
use super::shared::stand::Stand;
use super::shared::store::{Store, View};
use super::tokens::{Look, gap, part, size};
use super::{Ask, Parts, Place, PlaceCx, PlaceDef, Press, Reads, def};
use super::{info, moved, used};
use crate::app::about::About;
use crate::app::{GlyphCraftApp, Msg, Preview, timing};
use crate::app::{plain_text, window_state};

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
        panes: "glyphcraftFrame.panes" = "Show or Hide Panels";
        hide_panels: "glyphcraftFrame.hidePanels" = "Hide Panels";
        show_panels: "glyphcraftFrame.showPanels" = "Show Panels";
        search: "glyphcraftFrame.search" = "Search";
        weights: "glyphcraftFrame.weights" = "Masters";
        /// The weights of a font that has no axes.
        axis: "glyphcraftFrame.axis" = "Weight";
        open_axis: "glyphcraftFrame.openAxis" = "Open Axis";
        reset: "glyphcraftFrame.reset" = "Reset";
        add_style: "glyphcraftFrame.addStyle" = "Add Instance";
        animate: "glyphcraftFrame.animate" = "Animate Axes";
        width_left: "glyphcraftFrame.widthLeft" = "Width of the left pane";
        width_right: "glyphcraftFrame.widthRight" = "Width of the right pane";
        width_second: "glyphcraftFrame.widthSecond" = "Divider";
        place: "glyphcraftFrame.place" = "Screen";
        close: "glyphcraftFrame.close" = "Close This Screen";
        dismiss: "glyphcraftFrame.dismiss" = "Close this message";
        saving: "glyphcraftFrame.saving" = "Saving…";
        linked: "glyphcraftFrame.linked" = "Shows the same glyph and master";
        paper: "glyphcraftFrame.paper" = "Paper";
        /// In the menu at the sign of a drawing that does not blend.
        hide_points: "glyphcraftFrame.hidePoints" = "Hide nodes";
        in_masters: "glyphcraftFrame.inMasters" = "Open in Masters";
        /// `{style}` can't be calculated, since the masters don't match; `{master}` is the one that differs, or a component.
        style_missing: template "glyphcraftFrame.styleMissing" = "{style} is unavailable: {master} doesn’t match";
        style_unpoled: template "glyphcraftFrame.styleUnpoled" = "{style} is unavailable: {part} has no drawings for its properties in {masters}";
        /// What of a place is too large to keep, after the place's name in `tooLarge`.
        large_scripts: "glyphcraftFrame.largeScripts" = "unsaved scripts";
        large_own: "glyphcraftFrame.largeOwn" = "your sample texts";
        large_canvas: "glyphcraftFrame.largeCanvas" = "texts on the canvas";
        large_proof: "glyphcraftFrame.largeProof" = "proof texts";
        large_recipe: "glyphcraftFrame.largeRecipe" = "Batch Edit recipe";
        large_checked: "glyphcraftFrame.largeChecked" = "checked kerning pairs";
        /// `{place}` is a place, or several with commas.
        too_large: template "glyphcraftFrame.tooLarge" = "{place} has more texts and settings than can be remembered. Some will be gone after a restart. The font is not affected.";
    }
}

const EDIT: &str = super::edit::DEF.id;
const GLYPHS: &str = super::glyphs::DEF.id;

/// The height of the line over the bottom, and of the notice about the file.
const NOTICE: f32 = 36.0;

/// One slot of the window: the place that shows, and the ones that showed before, each with its own state.
pub struct Slot {
    pub id: Id,
    pub place: &'static str,
    pub(in crate::places) made: BTreeMap<&'static str, Box<dyn Place>>,
    /// What its place had beside the middle in the last pass.
    parts: Parts,
    /// Which drawings of the held letter do not blend.
    blend: blend::Blend,
}

impl Slot {
    /// The places of `setup` as they looked, each with its parts of the window's `work`.
    fn new(n: u64, setup: &SlotSetup, work: &work::Work) -> Slot {
        let place = def(&setup.place).map_or(super::edit::DEF.id, |d| d.id);
        let mut slot = Slot { id: Id::unique(("places.slot", n)), place, made: BTreeMap::new(), parts: Parts::ALL, blend: blend::Blend::default() };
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
    /// The font, with its row of weights where it starts from. Without a font the window shows Start. Where a side stands is
    /// what [`Places::view_of`] says.
    pub doc: Option<Rc<Doc>>,
    /// The font the places were told of last, and its document.
    carried: Option<(u64, Arc<Font>)>,
    /// What Start reads in place of a font.
    nothing: Rc<Doc>,
    /// The place Start stands in for while no font is open.
    before: Option<&'static str>,
    /// The place each font file showed last.
    visits: Visits,
    /// The fonts the window has shown, by their documents.
    met: Vec<u64>,
    /// Where Escape leads from the places of the letters: the place one came from ([`Place::returns`]), and the
    /// slot it was in. Another arrangement has other slots, which lead nowhere.
    back: Option<(Id, &'static str)>,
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
    /// What Checks found last in each font.
    pub(in crate::places) noted: Noted,
    /// Replies on their way to the places that asked.
    pub(crate) answers: Vec<Answer>,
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
            carried: None,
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
            noted: Noted::default(),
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

    /// Shows the place `id` on a side, where that side stands. One that is made for it has the work as it is now on both sides.
    pub(super) fn show(&mut self, app: &mut GlyphCraftApp, second: bool, id: &'static str) {
        self.hand_over(app, |places| places.show_there(second, id));
    }

    fn show_there(&mut self, second: bool, id: &'static str) {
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

    /// The part `name` of the work, as the places have it now.
    pub fn kept_work(&self, name: &str) -> Value {
        self.note_work();
        self.kept.borrow().work.get(name).cloned().unwrap_or_default()
    }

    /// Keeps `value` as the part `name` of `place`, which has it on both sides from here on.
    pub fn keep_work(&mut self, place: &'static str, name: &'static str, value: Value) {
        for made in self.slots_mut().filter_map(|slot| slot.made.get_mut(place)) {
            made.take_work(name, &value);
        }
        self.note_work();
        self.kept.borrow_mut().work.keep(name, value);
    }

    /// Keeps the texts of the panel Scripts, which the whole window has in common (`app::script_texts`).
    pub fn keep_scripts(&self, texts: Value) {
        self.kept.borrow_mut().work.keep(work::SCRIPTS, texts);
    }

    /// Whether [`Places::too_large`] has something to say.
    pub fn work_too_large(&self) -> bool {
        self.kept.borrow().work.tells()
    }

    /// Says what is more than this computer keeps, once until all of it fits again.
    fn too_large(&self, ui: &Ui) -> Option<String> {
        let untold = self.kept.borrow_mut().work.untold();
        let words = Env::of(ui).words::<FrameWords>();
        let name = |part: &str| {
            let place = (def(work::place_of(part)?)?.title)(ui);
            let what = match part {
                work::SCRIPTS => words.large_scripts.as_str(),
                "edit.own" => words.large_own.as_str(),
                "edit.texts" => words.large_canvas.as_str(),
                "proof.texts" => words.large_proof.as_str(),
                "edit.batch" => words.large_recipe.as_str(),
                "kern.seen" => words.large_checked.as_str(),
                _ => return Some(place),
            };
            Some(format!("{place} ({what})"))
        };
        let names: Vec<String> = untold.into_iter().filter_map(name).collect();
        (!names.is_empty()).then(|| words.too_large.fill(&[("place", names.join(", ").as_str())]))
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

    /// The font at any place on its axes ([`Rows::view`]). `None` while none is open.
    pub fn view_at(&self, stand: &Stand) -> Option<View> {
        let doc = self.doc.as_ref()?;
        Some(self.rows.view(doc, &self.store, stand, || doc.space()))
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
    pub fn arrange(&mut self, app: &mut GlyphCraftApp, window: Arrangement) {
        if self.arrange_there(window) {
            app.act(&Action::EditGoesOver);
        }
        self.arranged(app, false);
    }

    /// Whether the Edit of the second side goes on in the first one now.
    pub(in crate::places) fn arrange_there(&mut self, mut window: Arrangement) -> bool {
        self.note_work();
        self.kept.borrow_mut().work.take_over(work::inside_roots(work::lift(&mut window)));
        let n = self.slots_made;
        self.slots_made += 2;
        let (first, second) = {
            let work = &self.kept.borrow().work;
            (Slot::new(n, &window.first, work), window.second.as_ref().map(|s| Slot::new(n + 1, s, work)))
        };
        let mut before = std::mem::replace(&mut self.first, first);
        let mut beside = std::mem::replace(&mut self.second, second);
        self.first.keep(&mut before);
        self.leave(before);
        let goes_on = |slot: &Slot| slot.made.get(EDIT).is_some_and(|place| place.stays());
        let over = self.second.is_none() && !goes_on(&self.first) && beside.as_ref().is_some_and(goes_on);
        if let Some(beside) = &mut beside {
            // Without a second side, what goes on there goes on in the first one, if nothing does so there.
            self.second.as_mut().unwrap_or(&mut self.first).keep(beside);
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
        over
    }

    /// Puts the place `id` beside the first one, or takes the second one away.
    pub fn beside(&mut self, app: &mut GlyphCraftApp, place: Option<(&'static str, Beside)>) {
        self.hand_over(app, |places| places.beside_there(place));
    }

    fn beside_there(&mut self, place: Option<(&'static str, Beside)>) {
        self.on_second = false;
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
        let slot = Slot::new(self.slots_made, &setup, &self.kept.borrow().work);
        self.slots_made += 1;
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

    /// Whether the place that has the keys shows one glyph of a line alone; `None` where it shows no lines.
    pub fn one_glyph(&self) -> Option<bool> {
        let slot = self.active();
        slot.made.get(slot.place)?.one_glyph()
    }

    /// Whether that place has a glyph after (`next`) or before the held one in the line.
    pub fn has_in_line(&self, next: bool) -> bool {
        let slot = self.active();
        slot.made.get(slot.place).is_some_and(|made| made.has_in_line(next))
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
        self.go_at(app, second, place, at, None);
    }

    /// [`Places::go`] at the place `to` on the axes, else where the side stands. Edit opens what `at` names there, else the one
    /// letter that was picked on the screen one comes from ([`Desk::picked`]) or, for Batch Edit, one of those selected in Glyphs
    /// ([`Places::leads_selection`]), else it shows as it was left. No line moves.
    pub fn go_at(&mut self, app: &mut GlyphCraftApp, second: bool, place: &'static str, at: &Value, to: Option<&Stand>) {
        if self.doc.is_none() {
            // Everything but Start waits for a font.
            return;
        }
        self.settle(app);
        let Some(slot) = self.slot(second) else { return };
        let enters = slot.place != place;
        self.languages.renew();
        if place != EDIT || enters {
            // Edit leads back only from what was pressed in a place ([`Ask::Go`]).
            self.back = None;
        }
        let mut at = at.clone();
        let mut to = to.cloned();
        if place == EDIT && enters {
            let picked = || self.opens_pick(&app.view.state, second, &at).then(|| self.glyph_of(&app.view.state, second));
            if let Some(letter) = self.leads_selection(app, &at).or_else(picked) {
                if !at.is_object() {
                    at = json!({});
                }
                super::put(&mut at, "glyph", &*letter);
                super::put(&mut at, "fit", false);
            }
            if sides::names(&at) {
                to = to.or_else(|| self.stand_of(&app.view.state, second));
            }
        }
        self.show(app, second, place);
        self.old_models_due |= self.slot(second).is_some_and(Slot::uses_old_models);
        if place == EDIT {
            // Its lines may not have come from the font yet.
            self.bring_to(app, second);
            self.with(app, second, |made, cx| {
                cx.asked = to;
                made.open(&at, cx);
            });
            return;
        }
        if let Some(to) = to {
            self.stand_side(app, second, to);
        }
        self.with(app, second, |made, cx| {
            if let Some(name) = at.get("glyph").and_then(Value::as_str) {
                // The letter that showed already is no pick by being named again.
                let before = (*cx.glyph == *name).then_some(cx.picked);
                cx.hold(name);
                cx.picked = before.unwrap_or(cx.picked);
            }
            made.open(&at, cx);
        });
    }

    /// Whether Escape can lead back to `place` in a slot.
    fn returns_to(&self, second: bool, place: &str) -> bool {
        let slot = if second { self.second.as_ref() } else { Some(&self.first) };
        slot.and_then(|slot| slot.made.get(place)).is_some_and(|made| made.returns())
    }

    /// The place Escape leads to from the one that has the keys, when it is not the letters.
    pub(super) fn back(&self) -> Option<&'static PlaceDef> {
        let active = self.active();
        self.back.filter(|(slot, place)| *slot == active.id && active.place != *place).and_then(|(_, place)| def(place))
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
        crate::control::note_status(app);
        let failed = std::mem::take(&mut app.status_failed);
        if let Some(told) = self.told.take().filter(|told| !failed && told.words == app.status) {
            self.status_seen.clone_from(&app.status);
            let now = app.window.as_ref().map_or(0.0, |ctx| ctx.input(|i| i.time));
            let words = plain_text::drawn_status(&told.words, app.session.font().ok());
            let mut said = said::Said::of_masters(told, said::step_of(app), now);
            said.words = words;
            self.tell(app, said);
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
        let words = plain_text::drawn_status(&app.status, app.session.font().ok());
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

    /// The font `doc` can't be shown: the replies over it count as refusals.
    fn give_up(&mut self, doc: Option<u64>) {
        for answer in self.answers.iter_mut().filter(|answer| answer.doc() == doc) {
            (answer.ran, answer.out) = (None, Err(GONE.into()));
        }
    }

    /// Hands the replies that came to the places that asked for them. One over another font waits until that shows
    /// ([`left_behind`]): what it names is chosen, opened or undone there. Once that font is closed the reply counts as a
    /// refusal, so that nothing waits for it. What was to follow a command is done with its reply: nothing of that outlives
    /// the reply ([`super::follow`]).
    fn deliver(&mut self, app: &mut GlyphCraftApp, ui: &Ui) {
        let shown = self.doc.as_ref().map(|doc| doc.id);
        let elsewhere = |answer: &Answer| answer.doc().is_some() && answer.doc() != shown;
        let is_open = |id: Option<u64>| app.session.documents().iter().any(|doc| Some(doc.id) == id);
        let (later, now): (Vec<Answer>, Vec<Answer>) =
            std::mem::take(&mut self.answers).into_iter().partition(|answer| elsewhere(answer) && is_open(answer.doc()));
        self.answers = later;
        for answer in now {
            let gone = elsewhere(&answer);
            let Answer { question, out, ran } = answer;
            let out = if gone { Err(GONE.into()) } else { out };
            if let Some(regrouped) = question.regrouped {
                if out.is_ok() {
                    let words = regrouped.told(&Env::of(ui).words::<RegroupWords>(), &app.tongue);
                    self.tell(app, said::Said::undoable(words, said::step_of(app), ui.input(|i| i.time)));
                }
                continue;
            }
            let second = self.second.as_ref().is_some_and(|s| s.id == question.slot);
            // Font Info goes on in the first slot when the slots are made anew, and its answers with it: it counts them.
            if !second && self.first.id != question.slot && question.place != info::ID {
                continue;
            }
            if !question.tag.is_empty() {
                self.with_place(app, second, question.place, |made, cx| made.answer(question.tag, &out, cx));
            }
            let (Some(then), Ok(reply)) = (question.then, &out) else { continue };
            // The font that shows is the one the command left, and nobody has gone elsewhere.
            let as_left = ran
                .is_some_and(|(id, font)| id == question.doc && self.doc.as_ref().is_some_and(|doc| doc.id == id && Arc::ptr_eq(&doc.font, &font)));
            let shows = self.slot(second).is_some_and(|slot| slot.place == question.place);
            if as_left
                && shows
                && let Some(what) = then.made(&question.command, reply)
            {
                self.with_place(app, second, question.place, |made, cx| made.follow(then, &what, reply, cx));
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
    pub fn between(&self, state: &State) -> Option<String> {
        let view = self.view_of(state, self.active_side())?;
        let weight = view.weight()?;
        weight.drawn.is_none().then(|| weight.name.clone())
    }

    /// Points the old window at the letter and weight one holds: commands of the menus take their targets from it.
    /// Edit while one draws, and Glyphs, keep it there themselves; beside Edit, Glyphs takes it only for the command.
    pub fn point(&self, app: &mut GlyphCraftApp) {
        let slot = self.active();
        app.view.between = self.between(&app.view.state);
        let side = self.active_side();
        let Some(view) = self.view_of(&app.view.state, side) else { return };
        let master = view.weight().and_then(|w| w.nearest());
        if !slot.points_itself() {
            let glyph = self.glyph_of(&app.view.state, side);
            point(app, &glyph, master);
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
        if self.doc.is_none() && place != super::start::DEF.id {
            return None;
        }
        // An answer goes to a place that may be hidden, and Font Info stands in the first slot, whatever that shows.
        let edits = place == EDIT || self.edits(second);
        let owner = if edits { second } else { self.owner(second) };
        // The Edit that says where the place stands, also one that does not show.
        let edit = self.desk(&app.view.state, owner).and_then(Desk::edit).filter(|_| edits || self.edits(owner));
        let line = edit.and_then(Edit::line_in_use);
        let at = match edit.and_then(Edit::stand) {
            Some(at) => at.clone(),
            None => self.stand_of(&app.view.state, owner).unwrap_or_default(),
        };
        let has = |name: &&Arc<str>| self.doc.as_ref().is_some_and(|doc| doc.font.glyph(name).is_some());
        let held = edit.filter(|_| edits).and_then(Edit::glyph).filter(has).cloned();
        let visit = self.desk(&app.view.state, owner).map_or(0, Desk::visit);
        let picked = self.desk(&app.view.state, second).is_some_and(Desk::picked);
        let glyph = held.unwrap_or_else(|| self.glyph_of(&app.view.state, second));
        let waited = self.letter_for(&app.view.state, !second);
        let view = match self.view_at(&at) {
            Some(view) => view,
            None => View { doc: Rc::clone(&self.nothing), weight: 0, store: Rc::clone(&self.store) },
        };
        // Proof shows what comes out of the font, and nothing is drawn in it.
        let (view, drawing) = if place == super::proof::DEF.id { (view.finished(), Some(view)) } else { (view, None) };
        let active = self.on_second == second;
        let other = self.other(second);
        let id = self.slot(second)?.id;
        let back = self.back.filter(|(slot, from)| *slot == id && *from != place).map(|(_, from)| from);
        let mut made = self.slot_mut(second)?.made.remove(place)?;
        made.see(&app.view.state, second);
        let before = (Arc::clone(&glyph), picked, visit);
        let mut asks = Vec::new();
        let mut change = self.change;
        let (out, ended, now) = {
            let window = &self.window;
            let folded = |section: &str| window.is_folded(place, section);
            let ink = &self.ink;
            let mut cx = PlaceCx {
                place,
                slot: id,
                second,
                view,
                drawing,
                glyph,
                line,
                at,
                visit,
                asked: None,
                picked,
                passes: false,
                edits,
                ink,
                rows: &self.rows,
                languages: &mut self.languages,
                active,
                other,
                back,
                asks: &mut asks,
                folded: &folded,
                folding: None,
                change: &mut change,
                repairs: &mut self.repairs,
                noted: &mut self.noted,
                ended: false,
                app: &mut *app,
            };
            let out = f(made.as_mut(), &mut cx);
            (out, cx.ended, Now { led: cx.line.is_some(), glyph: cx.glyph, at: cx.at, visit: cx.visit, picked: cx.picked, passes: cx.passes })
        };
        self.change = change;
        self.slot_mut(second)?.made.insert(place, made);
        let open = self.doc.as_ref().map(|doc| doc.id);
        if let Some(doc) = open {
            if !edits && (&before.0, before.1) != (&now.glyph, now.picked) {
                app.act(&Action::Glyph { doc, second, glyph: now.glyph, one: now.picked, passes: false });
            }
            if !now.led && now.visit != before.2 {
                app.act(&Action::Go { doc, second: owner, to: now.at, visit: Some(now.visit) });
            }
        }
        if ended {
            // A change the place began after that goes on.
            let open = self.change;
            self.forget();
            self.change = open;
        }
        for ask in asks {
            match ask {
                Ask::Go { place: to, at, stand } => {
                    if place == super::info::ID {
                        // What Font Info leads to shows in the window under it.
                        self.info = super::info::window::Window::default();
                    }
                    // A place that shows beside this one is not shown twice: the letter opens there.
                    let beside = to != place && self.other(second) == Some(to);
                    if beside {
                        self.on_second = !second;
                    }
                    self.go_at(app, second != beside, to, &at, stand.as_ref());
                    if to == super::edit::DEF.id && to != place && !beside && self.returns_to(second, place) {
                        self.back = self.slot(second).map(|slot| (slot.id, place));
                    }
                }
                Ask::Lead(wish) => self.lead(app, owner, wish),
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
        if now.passes && open.is_some() {
            self.pass_letter(app, second);
        }
        self.go_with_linked(app, !second, waited);
        Some(out)
    }

    /// Asks the Edit of a side for a place or a letter, right away.
    fn lead(&mut self, app: &mut GlyphCraftApp, second: bool, wish: Wish) {
        self.with_place(app, second, EDIT, |made, cx| made.lead(wish, cx));
    }

    /// Without a font the window shows Start. A font that opens, `other` than the one before, shows in the place its
    /// `file` showed last, else in Edit, or in Glyphs while none of its characters is drawn. Going over to a font that was
    /// here before leaves the place.
    fn start_or_go_on(&mut self, app: &mut GlyphCraftApp, other: bool, file: Option<&str>) {
        let start = super::start::DEF.id;
        let Some(doc) = self.doc.clone() else {
            if self.first.place != start {
                self.before = Some(self.first.place);
                self.show(app, false, start);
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
                self.show(app, false, place);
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
    fn looks(&self, state: &State) -> used::Looks {
        let side = self.active_side();
        let view = self.view_of(state, side);
        let weight = view.as_ref().and_then(View::weight);
        let (place, drawn) = weight.map(|weight| (weight.location.clone(), weight.drawn.clone())).unwrap_or_default();
        used::Looks { glyph: self.glyph_of(state, side), place, drawn }
    }

    fn slots_mut(&mut self) -> impl Iterator<Item = &mut Slot> {
        std::iter::once(&mut self.first).chain(self.second.as_mut())
    }

    /// Has the search and every place let go of what is of the font before.
    fn another_font(&mut self) {
        self.search.another_font();
        for place in self.slots_mut().flat_map(|slot| slot.made.values_mut()) {
            place.settle();
            place.another_font();
        }
    }

    /// Tells the places of a change of the font they show. One of a font behind it is none of theirs: what they pick is let go of
    /// when another font comes to the front.
    pub(crate) fn carry(&mut self, app: &mut GlyphCraftApp, change: &FontChange) {
        self.noted.carry(change);
        if self.doc.as_ref().map(|doc| doc.id) != Some(change.document) {
            return;
        }
        for (second, slot) in [false, true].into_iter().zip(self.slots_mut()) {
            for place in slot.made.values_mut() {
                place.see(&app.view.state, second);
                place.carry(change);
            }
        }
        self.carried = Some((change.document, Arc::clone(&change.after)));
    }

    /// Has the places at the font `doc`, which was read, where what brought it was not told: it came to the front, or only
    /// something no place shows was written into it.
    fn catch_up(&mut self, app: &mut GlyphCraftApp, doc: &Doc) {
        let known = self.carried.take_if(|(id, font)| *id != doc.id || !Arc::ptr_eq(font, &doc.font));
        if self.carried.is_some() {
            return;
        }
        let before = known.filter(|(id, _)| *id == doc.id).map_or_else(|| Arc::clone(&doc.font), |(_, font)| font);
        let kind = if app.session.interaction().is_some() { ChangeKind::Preview } else { ChangeKind::Edit };
        let after = Arc::clone(&doc.font);
        let change = FontChange { document: doc.id, before, after, renames: Arc::default(), one_edit: false, steps: Vec::new(), kind };
        window_state::changed(app, &change);
        self.carry(app, &change);
    }

    /// Reads the font again when it changed. Where every side stands goes along with it, before anything asks for that.
    pub fn read(&mut self, app: &mut GlyphCraftApp) {
        if app.view.layout != self.layout() {
            // Another window than the one the state was told of, as when the app begins.
            self.arranged(app, false);
        }
        // Of the font that was read last.
        crate::app::carry::follow(app);
        for change in std::mem::take(&mut app.for_places) {
            self.carry(app, &change);
        }
        let other = self.doc.as_ref().map(|d| d.id) != app.session.active().map(|d| d.id);
        let doc = Doc::read(&mut app.session, self.doc.as_ref());
        if let (Some(doc), Some(window)) = (&doc, &app.window) {
            doc.window.get_or_init(|| window.clone());
        }
        let old = std::mem::replace(&mut self.doc, doc);
        if other {
            self.store = Rc::default();
            if old.is_some() {
                self.another_font();
            }
        }
        match self.doc.clone() {
            None => self.rows = Rows::default(),
            Some(doc) => {
                self.rows.go_on(&doc);
                self.catch_up(app, &doc);
                self.first_letters(app);
            }
        }
        let file = app.session.active().and_then(|d| d.path.as_ref()).map(|p| p.to_string_lossy().into_owned());
        self.start_or_go_on(app, other, file.as_deref());
        let Some(doc) = self.doc.clone() else { return };
        self.languages.show(doc.id, file);
        self.bring_to(app, false);
        if self.two() {
            self.bring_to(app, true);
        }
    }

    /// Tells the place that shows on a side of the font that was read ([`Place::read`]).
    fn bring_to(&mut self, app: &mut GlyphCraftApp, second: bool) {
        let Some(doc) = self.doc.clone() else { return };
        let Some(at) = self.stand_of(&app.view.state, second) else { return };
        let slot = if second { self.second.as_mut() } else { Some(&mut self.first) };
        let Some(place) = slot.and_then(|slot| slot.made.get_mut(slot.place)) else { return };
        let has_texts = app.view.state.doc(doc.id).is_some_and(|state| state.desk(second).edit().is_some());
        let with = Reads { settings: app.session.settings(), languages: self.languages.now(), at: &at, has_texts };
        if let Some(texts) = place.read(&doc, &with) {
            app.act(&texts.of(doc.id, second));
        }
    }

    /// The place on the axes of each side.
    fn held_places(&self, state: &State) -> Vec<Vec<f64>> {
        let sides = [false, true].into_iter().filter(|second| self.slot(*second).is_some());
        sides.map(|second| self.stand_of(state, second).map(|at| at.values().to_vec()).unwrap_or_default()).collect()
    }

    /// [`Places::held_places`] once the side `moved` goes to `to`.
    fn held_places_with(&self, state: &State, moved: bool, to: &Stand) -> Vec<Vec<f64>> {
        let sides = [false, true].into_iter().filter(|second| self.slot(*second).is_some());
        let goes = sides.map(|second| self.owner(second) == self.owner(moved));
        goes.zip(self.held_places(state)).map(|(goes, at)| if goes { to.values().to_vec() } else { at }).collect()
    }
}

/// What a place has of its side once a call returned ([`Places::with_place`]).
struct Now {
    /// Its place is that of a line, which Edit was asked to change ([`Ask::Lead`]).
    led: bool,
    glyph: Arc<str>,
    at: Stand,
    visit: u64,
    picked: bool,
    passes: bool,
}

/// The reply over a font that shows no more.
const GONE: &str = "the font does not show any more";

/// Shows the window for one frame.
///
/// A field gives what is typed in it only while it shows, and a place takes the reply to its command only over the font it
/// gave it for. So when another font came to the front before that, as a script can bring it, the window shows the font of
/// before for one more pass. A value that a place enters by a command it wants the reply of takes two, and the font of before
/// may be seen for a moment.
pub fn show(app: &mut GlyphCraftApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let (Some(behind), Some(came)) = (left_behind(app, &ctx), About::active(&app.session)) else { return pass(app, ui) };
    if !bring(app, &behind) {
        field::typing_over(&ctx);
        if let Some(places) = &mut app.places {
            places.give_up(behind.font());
        }
        return pass(app, ui);
    }
    field::enter_typed(&ctx);
    pass(app, ui);
    field::typing_over(&ctx);
    // What was entered and pressed in the pass runs now. It may bring another font to the front, which then stays there.
    app.drain();
    if app.session.active().map(|doc| doc.id) == behind.font() {
        bring(app, &came);
    }
    ctx.request_discard("the font of before, for what was under way in it");
    ctx.request_repaint();
}

/// An open font behind the one in front for which something is typed and not entered, or a reply waits for its place.
pub(crate) fn left_behind(app: &GlyphCraftApp, ctx: &egui::Context) -> Option<About> {
    // No other font comes to the front during a change.
    if app.session.interaction().is_some() {
        return None;
    }
    let front = app.session.active()?.id;
    let typed = field::types(ctx);
    // A pass over another font would end the typing in this one.
    if typed == Some(front) {
        return None;
    }
    let replies = app.places.as_ref()?.answers.iter().filter_map(Answer::doc);
    let open = |id: u64| app.session.documents().iter().find(|doc| doc.id == id);
    let doc = typed.into_iter().chain(replies).filter(|id| *id != front).find_map(open)?;
    Some(About::Font { id: doc.id, title: doc.title.clone() })
}

/// Brings the font to the front after all that was posted before, with the models of the window. Answers whether it is there.
fn bring(app: &mut GlyphCraftApp, about: &About) -> bool {
    app.sent.push(Msg::Show(about.clone()));
    // Not `drain_frame`: a save that waits for a frame would hold this back too.
    app.drain();
    app.session.active().map(|doc| doc.id) == about.font()
}

/// One pass of the window. The state is taken out of the app for it, so places can be lent both.
fn pass(app: &mut GlyphCraftApp, ui: &mut Ui) {
    super::make::tend(app, ui.ctx());
    let Some(mut places) = app.places.take() else { return };
    app.view.between = places.between(&app.view.state);
    let begun = timing::clock();
    // Before a place reads the font.
    places.give_left(app);
    let repaired = timing::time("repairs", || places.repairs.poll(app, ui));
    places.noted.poll(app, ui.ctx());
    timing::time("read", || places.read(app));
    field::shows(ui.ctx(), places.doc.as_ref().map(|doc| doc.id));
    timing::time("renew", || {
        if let Some(doc) = &places.doc {
            places.store.read(doc);
        }
        places.store.renew(&mut app.session, places.held_places(&app.view.state));
    });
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
        looks: places.looks(&app.view.state),
        ran: crate::app::front::is_idle(app),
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
    let strips = app.view.lent.bare;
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
            ShellSlot::new("glyphcraft.places").visible(menus && !strips),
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
    if !crate::app::front::is_idle(app) {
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
            let (way, at) = (Way::of(rect), (rect.right() - rect.width() * share).round());
            let first = Rect::from_min_max(rect.min, pos2(at, rect.bottom()));
            (way.rect(first), way.rect(Rect::from_min_max(pos2(at, rect.top()), rect.max)))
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
    let way = if across { Way::of(rest) } else { Way::STILL };
    let second = way.rect(second);
    let edge = if across {
        ui.painter().vline(way.x(second.left() + 0.5), second.y_range(), egui::Stroke::new(1.0, look.split))
    } else {
        ui.painter().hline(second.x_range(), second.top() + 0.5, egui::Stroke::new(1.0, look.split))
    };
    let _ = edge;
    let (grip, cursor) = if across {
        (way.rect(Rect::from_x_y_ranges(second.left() - 5.0..=second.left() + 3.0, second.y_range())), egui::CursorIcon::ResizeColumn)
    } else {
        (Rect::from_x_y_ranges(second.x_range(), second.top() - 4.0..=second.top() + 5.0), egui::CursorIcon::ResizeRow)
    };
    if let Some(at) = slot::grip(ui, grip, "second", words.width_second.as_str(), cursor) {
        let share = if across { (rest.right() - way.x(at.x)) / rest.width().max(1.0) } else { (rest.bottom() - at.y) / rest.height().max(1.0) };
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
    /// As in [`Press::control`].
    control: bool,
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
    floating.extend(crate::dialogs::windows::passed_on(&ctx).into_iter().map(|event| Handed { event, reaches: false, control: false }));
    let floating = floating.into_iter().map(|Handed { event, reaches, control }| Came { event, reaches, handed: true, control });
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
    let own = keys::unclaimed_events(&ctx).into_iter().map(|event| Came { event, reaches: true, handed: false, control: false });
    let mut events = own.chain(floating).peekable();
    while let Some(Came { event, reaches, handed, control }) = events.next() {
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
        let press = Press { key, mods: modifiers, repeat, text: text.as_deref().and_then(one), handed, control };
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
        Key::Backslash | Key::F => places.show_panes(None),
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
                places.go(app, second, EDIT, &json!({ "tool": tool }));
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
    // A second place that is hidden with the panels has no row to show.
    let shows = |second: bool| !second || !places.window.bare;
    [active, !active].into_iter().find(|second| places.doc.is_some() && shows(*second) && has(*second))
}

/// The row at the bottom, which a place fills.
fn foot(ui: &mut Ui, row: Rect, places: &mut Places, app: &mut GlyphCraftApp, second: bool) {
    let look = Look::of(ui);
    ui.painter().rect_filled(row, 0.0, look.frame);
    ui.painter().hline(row.x_range(), row.top() + 0.5, look.rule());
    let inside = Rect::from_min_max(row.min + vec2(gap::S, 1.0), row.max - vec2(gap::S, 0.0));
    let (way, high) = (Way::of(inside), part::slot().min(inside.height()));
    let button = Rect::from_min_size(pos2(inside.right() - high, inside.center().y - high / 2.0), vec2(high, high));
    let inside = way.rect(inside.with_max_x(button.left() - gap::S));
    let (words, hidden) = (Env::of(ui).words::<FrameWords>(), places.window.bare);
    let name = if hidden { &words.show_panels } else { &words.hide_panels };
    let shows = places.with(app, second, |made, cx| {
        if !made.clean() {
            kit::part(ui, inside, "foot", egui::Layout::left_to_right(egui::Align::Center), |ui| made.foot(ui, cx));
        }
        !made.clean()
    });
    if shows == Some(true) && kit::panel::IconButton::new(kit::Icon::Expand, name.as_str()).key("F").on(hidden).show(ui, way.rect(button)).clicked() {
        places.show_panes(None);
        ui.ctx().request_repaint();
    }
}

/// The app committed the change a place had open, or it could not begin.
pub fn change_ended(app: &mut GlyphCraftApp) {
    if let Some(places) = &mut app.places {
        places.forget();
    }
}

/// Make Alternate made `copies` (`[{glyph, copy}]`) for one to draw: Edit shows the one of the held letter in its place, else it
/// goes to the first, when it has the keys.
pub(crate) fn show_alternates(app: &mut GlyphCraftApp, copies: &Value) {
    let Some(mut places) = app.places.take() else { return };
    let second = places.active_side();
    if places.edits(second) {
        places.read(app);
        places.with_place(app, second, EDIT, |made, cx| made.open(&json!({ "alternates": copies }), cx));
    }
    app.places = Some(places);
}

/// The letters `names` came into the font from outside the places, and are chosen: Glyphs shows them, or Font View in the
/// window with panels.
pub(crate) fn show_letters(app: &mut GlyphCraftApp, names: &[&str]) {
    let command = match &app.places {
        None if app.font_view_shows() => return,
        None => CommandRef::new("fontView.show"),
        Some(places) => {
            let glyphs = super::glyphs::DEF.id;
            if places.first.place == glyphs || places.second.as_ref().is_some_and(|slot| slot.place == glyphs) {
                return;
            }
            let second = places.on_second && places.second.is_some();
            CommandRef::with_params("places.go", json!({ "place": glyphs, "second": second, "choose": names }))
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
    let before = Shown::of(app);
    places.point(app);
    let now = Shown::of(app);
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

/// Commands are about to run. While Edit shows beside the place that has the keys, the old window shows Edit's letter;
/// for the commands it shows what that other place has chosen. What it shows then, when that took a change.
pub(crate) fn take_old_window(app: &mut GlyphCraftApp) -> Option<Shown> {
    if !crate::app::front::waiting(app).any(|msg| msg.command_id().is_some()) {
        return None;
    }
    let places = app.places.take()?;
    let before = Shown::of(app);
    if edit_beside(&places) {
        places.point(app);
    }
    app.places = Some(places);
    let now = Shown::of(app);
    (now != before).then_some(now)
}

/// Hands the old window back to Edit after [`take_old_window`]. When a command went elsewhere in it, Edit went along by itself
/// ([`old_window`]).
pub(crate) fn give_back(app: &mut GlyphCraftApp, taken: Option<Shown>) {
    if taken.is_none_or(|taken| taken != Shown::of(app)) {
        return;
    }
    let Some(places) = app.places.take() else { return };
    let beside = !places.on_second;
    if places.slot(beside).is_none() {
        app.places = Some(places);
        return;
    }
    let glyph = places.glyph_of(&app.view.state, beside);
    if let Some(view) = places.view_of(&app.view.state, beside)
        && app.session.active().is_some_and(|d| d.id == view.doc.id && d.font.glyph(&glyph).is_some())
    {
        point(app, &glyph, view.weight().and_then(|w| w.nearest()));
    }
    app.places = Some(places);
}

/// Whether a letter is open to draw in: in Edit. The window with panels says so by its tabs.
pub fn letter_open(app: &GlyphCraftApp) -> bool {
    app.places.as_ref().is_none_or(|places| places.active().place == super::edit::DEF.id)
}

/// Hands a view command to the place that has the keys, one with a view in numbers to the Edit that shows. `None` when it is for
/// the canvas of the window with panels.
pub fn view(app: &mut GlyphCraftApp, what: Move) -> Option<Result<(), Off>> {
    // The letter the numbers are of may have been opened earlier in the message that runs now.
    let there = old_window::catch_up(app);
    let mut places = app.places.take()?;
    places.read(app);
    let side = if matches!(what, Move::To(_)) { places.side_that_edits() } else { Some(places.active_side()) };
    let done = match side {
        None => Err(Off::NoView),
        Some(_) if what.names_place() && !there => Err(Off::OtherLetter),
        Some(second) => places.with(app, second, |made, cx| made.view(what, cx)).unwrap_or(Err(Off::NoView)),
    };
    app.places = Some(places);
    Some(done)
}

/// Edit opens the drawing `layer` of `glyph`, whatever place shows and whatever tool is on: where Edit shows already, else in the
/// place that has the keys. The old window goes there too, for the commands that follow in the message that runs. The font may have
/// come to the front in that message.
pub(crate) fn open_drawing(app: &mut GlyphCraftApp, glyph: &str, layer: Option<&str>) {
    let Some(mut places) = app.places.take() else { return };
    places.read(app);
    let second = places.side_that_edits().unwrap_or_else(|| places.active_side());
    places.go_at(app, second, EDIT, &json!({ "glyph": glyph, "layer": layer }), None);
    if let Some(view) = places.view_of(&app.view.state, second) {
        let drawn = view.doc.font.glyph(glyph).and_then(|glyph| glyph.layers.iter().find(|own| Some(own.id.as_str()) == layer));
        let master = drawn.map(|own| own.master.as_str()).or_else(|| view.weight()?.nearest());
        point(app, glyph, master);
    }
    app.places = Some(places);
    old_window::note(app);
}

/// Edit opens the original of a copy where the copy stands, whatever place shows: where Edit shows already, else in the place that
/// has the keys. The old window goes there too, for the commands that follow in the message that runs.
pub(crate) fn open_part(app: &mut GlyphCraftApp, wanted: PartAt) {
    let Some(mut places) = app.places.take() else { return };
    places.read(app);
    let second = places.side_that_edits().unwrap_or_else(|| {
        let second = places.active_side();
        let from = places.slot(second).map(|slot| slot.place);
        places.go_at(app, second, EDIT, &json!({ "glyph": &*wanted.host, "layer": wanted.layer, "tool": "select" }), None);
        // As from any press in a place that leads to drawing.
        if let Some(from) = from.filter(|from| places.returns_to(second, from)) {
            places.back = places.slot(second).map(|slot| (slot.id, from));
        }
        second
    });
    let base = Arc::clone(&wanted.base);
    places.lead(app, second, Wish::Part(wanted));
    if let Some(view) = places.view_of(&app.view.state, second).filter(|view| view.doc.font.glyph(&base).is_some()) {
        // Edit did it already, unless the letter is still on its way.
        point(app, &base, view.weight().and_then(|weight| weight.nearest()));
    }
    app.places = Some(places);
    old_window::note(app);
}

/// Closes what is open inside the letter of the Edit that shows: a step along the line goes from the letter in it.
pub(crate) fn leave_part(app: &mut GlyphCraftApp) {
    let Some(mut places) = app.places.take() else { return };
    places.read(app);
    if let Some(second) = places.side_that_edits() {
        places.lead(app, second, Wish::Leave);
    }
    app.places = Some(places);
}

/// Has the old window show what Edit holds while Edit has the keys, whatever tool is on: a command that goes elsewhere in it
/// begins there, and Edit goes along.
pub(crate) fn from_held(app: &mut GlyphCraftApp) {
    let Some(places) = app.places.take() else { return };
    if places.edits(places.active_side()) {
        places.point(app);
    }
    app.places = Some(places);
}

/// The hand or the zoom of the canvas one draws on moved it: the place that draws there has the view.
pub(crate) fn view_moved(app: &mut GlyphCraftApp, change: &ViewChange) {
    let Some(places) = &mut app.places else { return };
    let Some(second) = places.side_that_draws() else { return };
    if let Some(slot) = places.slot_mut(second)
        && let Some(place) = slot.made.get_mut(slot.place)
    {
        place.view_moved(change);
    }
}

/// The key `places` of `ui.inspect`, while the window with places shows.
pub fn inspect(app: &GlyphCraftApp, state: &mut serde_json::Map<String, Value>) {
    if let Some(places) = &app.places {
        state.insert("places".into(), describe(places, app));
    }
}

/// What `ui.inspect` reports of the window: what stands where, and how long its passes took.
fn describe(places: &Places, app: &GlyphCraftApp) -> Value {
    let state = &app.view.state;
    let slot = |second: bool| {
        let slot = places.slot(second)?;
        Some(
            json!({ "place": slot.place, "glyph": &*places.glyph_of(state, second), "weight": places.view_of(state, second).map_or(0, |view| view.weight) }),
        )
    };
    let mut times: Vec<f32> = places.times.iter().copied().collect();
    times.sort_by(f32::total_cmp);
    let part = |p: f32| times.get(((times.len().saturating_sub(1)) as f32 * p) as usize);
    json!({
        "axes": places.view_of(state, false).map(|view| view.doc.scales.iter().map(|s| (s.tag.clone(), json!(s.at))).collect::<serde_json::Map<_, _>>()),
        "first": slot(false),
        "second": slot(true),
        "window": places.arrangement_and_work().write(),
        "setups": places.setups.named.iter().map(|s| s.name.clone()).collect::<Vec<_>>(),
        "said": places.said_words(app),
        "passes": { "count": times.len(), "medianMs": part(0.5), "p95Ms": part(0.95), "maxMs": times.last(), "newestMs": places.times.iter().rev().take(NEWEST).collect::<Vec<_>>() },
    })
}

/// Shows `glyph` in the old window's edit view, in the master `master`.
pub(super) fn point(app: &mut GlyphCraftApp, glyph: &str, master: Option<&str>) {
    let shows = !app.view.tabs().font_view_shows() && app.view.tab().glyph.as_deref() == Some(glyph);
    let drawn = master.is_none() || app.view.tab().master.as_deref() == master;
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
    old_window::note(app);
}

/// Fires `command` the way a click in the window does.
pub(super) fn fire(places: &mut Places, app: &mut GlyphCraftApp, command: CommandRef) {
    // The state is lent out for the pass, so `outside_command` does not see it.
    places.settle(app);
    if super::commands::compares(&command) {
        run(places, app, super::edit::panels::compare::command());
        return;
    }
    if let Some(door) = super::commands::door(app, &command) {
        run(places, app, door);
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
mod fonts_tests;
#[cfg(test)]
mod keys_tests;
#[cfg(test)]
mod menu_bar_tests;
#[cfg(test)]
mod tests;
