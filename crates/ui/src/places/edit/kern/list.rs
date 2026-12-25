//! The tab Pairs of the panel Kerning (card K1): a search, which pairs and their order, the pairs with a field for the
//! value of each, a sign at exceptions and whether one has checked them, and the bottom row. It shows whatever tool is on.
//!
//! A press holds a pair on the canvas with Kerning on, so that Properties has the groups of the pair and says whether it is an
//! exception; Cmd and Shift choose more of them. The list then has the keyboard: the arrows, a typed value, Delete, Copy and
//! Paste act on the chosen pairs ([`super::many`]).

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use craft_ext::ui::list::{EditCommand, claim_edits, take_edits};
use craft_ext::ui::runtime::clicks;
use egui::{Align, Key, Rect, Response, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::Direction;
use serde_json::{Value, json};

use super::super::texts::Offer;
use super::super::{Canvas, item};
use super::chosen::{Chosen, Keys};
use super::idle::{Found, IdlePair};
use super::pairs::{Sort, Which, place, scripts};
use super::panel::{draw_pair, over_foot, room};
use super::reading::{self, Reading, Script};
use super::seen::State;
use super::tidy::Part;
use super::values::{self, LARGEST, Pair};
use super::{Kern, KernToolWords, has_value, locked, show, signed, value};
use crate::places::kit::panel::{self, Button, Choice, IconButton, List as Picker, MenuRow, Number, Section, Turn};
use crate::places::kit::{self, Icon, Way, icon, press_on};
use crate::places::shared::line::Side;
use crate::places::shared::store::{View, WeightKey};
use crate::places::tokens::{Look, part, size};
use crate::places::used::{self, Thing};
use crate::places::{PlaceCx, put};

/// The height of a row, the size of its letters and the width of its field.
const ROW: f32 = 36.0;
const LETTERS: f32 = 24.0;
const FIELD: f32 = 62.0;
/// Most pairs a dialog is opened for; with more chosen it is opened for all pairs. A dialog takes 20,000, and a font can
/// keep a pair in four ways.
const PICKED: usize = 5_000;
/// How long a pair may take to stand on the canvas after its row was pressed, in seconds.
pub(super) const COMING: f64 = 0.5;

/// What a list in an order of the panel's own was made from.
type MadeFrom = (Rc<Vec<Pair>>, Arc<Font>, WeightKey);

/// A count of checked rows and what it was made for: the list, a number of its state, the font, the drawn place and the count.
type Counted = (Rc<Vec<Pair>>, u64, Arc<Font>, WeightKey, usize);

/// What the tab holds beside [`super::pairs::Pairs`].
#[derive(Default)]
pub struct List {
    by_value: bool,
    ordered: Option<(MadeFrom, Rc<Vec<Pair>>)>,
    /// How many of a list are checked, and what that was counted for.
    counted: Option<Counted>,
    /// The pair held on the canvas when the list last showed. When it changes, its row is chosen and comes into view.
    pub(super) held: Option<Pair>,
    /// The pair of a pressed row on its way to the canvas, and since when.
    pub(super) going: Option<(Pair, f64)>,
    /// The pair that was chosen in the list last. While it is the held one, one goes on from it in the order of the list.
    pub(super) led: Option<Pair>,
    /// The pair the list went to and Kerning is to be on for ([`Kern::wants_tool`]).
    pub(super) wants: Option<Pair>,
    pub(super) chosen: Chosen<Pair>,
    pub(super) keys: Keys,
    /// The pairs as the panel showed them last.
    pub(super) shown: Option<Rc<Vec<Pair>>>,
    /// The field of the row chosen last is to open for typing.
    pub(super) typing: bool,
    /// What is typed under Add Pair, and whether its field had the keyboard.
    adding: (String, bool),
    pub(super) part: Option<Part>,
    weight: WeightKey,
    pub(super) idle: Chosen<IdlePair>,
    pub(super) idle_found: Option<Found>,
}

impl List {
    /// Another font is in front, which may have the same pairs.
    pub(super) fn another_font(&mut self) {
        (self.chosen, self.idle) = (Chosen::default(), Chosen::default());
        (self.held, self.going, self.led, self.shown, self.idle_found) = (None, None, None, None, None);
        self.typing = false;
    }

    pub fn save(&self) -> Value {
        json!({ "byValue": self.by_value })
    }

    pub fn restore(&mut self, state: &Value) {
        self.by_value = state.get("byValue").and_then(Value::as_bool).unwrap_or(false);
    }
}

/// What can be done to the chosen rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Copy,
    Paste,
    Delete,
    DeleteAll,
}

/// What the hand did in the list.
enum Hand {
    Press(Pair),
    /// Pressed twice: its field opens.
    Open(Pair),
    /// The second button went down on it, and what was picked in the menu that opened.
    Second(Pair),
    Menu(&'static str),
    /// A group of the pair is to be renamed, with what the question takes.
    Rename(Value),
    Turn(Pair, Turn<f64>),
    /// Something else than a number was typed for its value.
    Typed(Pair, String),
    Check(Pair, bool),
}

impl Kern {
    /// The pairs of the panel, in its order.
    fn listed(&mut self, cx: &PlaceCx<'_>) -> Rc<Vec<Pair>> {
        let list = self.pairs.list(&cx.view, &self.near, self.changing());
        if !self.list.by_value {
            return list;
        }
        let font = &cx.view.doc.font;
        if let Some(((from, was, weight), ordered)) = &self.list.ordered
            && Rc::ptr_eq(from, &list)
            && *weight == cx.view.key()
            && (Arc::ptr_eq(was, font) || self.changing())
        {
            return Rc::clone(ordered);
        }
        let mut valued: Vec<(f64, &Pair)> = list.iter().map(|p| (cx.view.kern(&p.0, &p.1), p)).collect();
        valued.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ordered = Rc::new(valued.into_iter().map(|(_, p)| p.clone()).collect::<Vec<_>>());
        self.list.ordered = Some(((list, Arc::clone(font), cx.view.key()), Rc::clone(&ordered)));
        ordered
    }

    /// The chosen rows of the list that shows, for the key Delete, in an order that does not follow that of the list.
    pub(super) fn marked(&mut self, cx: &PlaceCx<'_>) -> Thing {
        if self.idle_shows() {
            let list = self.idle_pairs(&cx.view);
            let mut rows = self.list.idle.rows(&list).to_vec();
            rows.sort_unstable();
            return Thing::of(("unused", rows));
        }
        let mut rows = self.chosen_pairs().to_vec();
        rows.sort_unstable();
        Thing::of(("pairs", rows))
    }

    /// The chosen pairs of the list that shows.
    pub(super) fn chosen_pairs(&mut self) -> Rc<Vec<Pair>> {
        match self.list.shown.clone().filter(|_| !self.idle_shows()) {
            Some(list) => self.list.chosen.rows(&list),
            None => Rc::default(),
        }
    }

    pub(super) fn pairs_tab(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let doc = Rc::clone(&cx.view.doc);
        self.pairs.follow_file(cx.old_window().view.kerning_review.pairs.rows.as_deref(), &doc);
        self.end_run(ui, cx);
        let (over, foot) = over_foot(ui);
        let act = room(ui, over, "kern.over", |ui| {
            ui.add_space(part::M);
            Section::bare(ui, "kern.which", |ui| {
                self.field(ui, canvas, cx, words);
                self.which(ui, cx, words);
            });
            if self.list.part.is_some() {
                Section::bare(ui, "kern.part", |ui| self.part(ui, cx, words));
            }
            if self.idle_shows() { self.idle_list(ui, cx, words) } else { self.pairs_list(ui, canvas, cx, words) }
        });
        let below = room(ui, foot, "kern.foot", |ui| self.bottom(ui, canvas, cx, words));
        if let Some(act) = act.or(below) {
            self.act(act, cx, words);
        }
    }

    /// Which pairs the list has, and the button for their order.
    fn which(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let found = scripts(&cx.view.doc);
        if let Which::Of(script) = self.pairs.which
            && !found.contains(&script)
        {
            self.pairs.which = Which::Common;
        }
        let of = |script: Script| {
            let text = if script == Script::Hebrew { &words.common_hebrew } else { &words.common_arabic };
            Choice::new(Which::Of(script), text.as_str())
        };
        let mut choices = vec![Choice::new(Which::Common, words.common.as_str())];
        choices.extend(found.into_iter().map(of));
        choices.extend([
            Choice::new(Which::All, words.all.as_str()),
            Choice::new(Which::Exceptions, words.exceptions.as_str()),
            Choice::new(Which::Touching, words.touch.as_str()),
            Choice::new(Which::Idle, words.idle.as_str()),
            Choice::new(Which::File, words.pair_list.as_str()),
        ]);
        let line = panel::one(ui);
        let button = Rect::from_center_size(pos2(line.right() + part::OUT - part::slot() / 2.0, line.center().y), vec2(part::slot(), part::slot()));
        let field = Rect::from_min_max(line.min, pos2(button.left() - part::S, line.bottom()));
        let [button, field] = [button, field].map(|at| Way::of(line).rect(at));
        if let Some(which) = Picker::new(words.which.as_str(), Some(&self.pairs.which), &choices).show(ui, field) {
            self.pairs.which = which;
            self.pairs.find.clear();
            if which == Which::File && !self.pairs.has_file() {
                self.open_pair_list(cx);
            }
        }
        let now = |sort: Sort| !self.list.by_value && self.pairs.sort == sort;
        let rows = [
            MenuRow::new("frequency", words.by_frequency.as_str()).on(now(Sort::Frequency)),
            MenuRow::new("left", words.by_left.as_str()).on(now(Sort::Left)),
            MenuRow::new("right", words.by_right.as_str()).on(now(Sort::Right)),
            MenuRow::new("value", words.by_value.as_str()).on(self.list.by_value),
            MenuRow::new("distance", words.by_distance.as_str()).on(now(Sort::Distance)),
        ];
        let opener = IconButton::new(Icon::Sort, words.sort.as_str()).flies().off(self.idle_shows()).show(ui, button);
        if let Some(sort) = panel::menu(ui, &opener, words.sort.as_str(), &rows) {
            self.list.by_value = sort == "value";
            self.pairs.sort = match sort {
                "left" => Sort::Left,
                "right" => Sort::Right,
                "distance" => Sort::Distance,
                _ => Sort::Frequency,
            };
        }
    }

    /// The list as one widget with the keyboard, the Edit commands it was given, and Delete with Alt.
    fn keyboard(&mut self, ui: &Ui, cx: &PlaceCx<'_>, words: &KernToolWords) -> (Vec<EditCommand>, Option<Act>) {
        // A press on another weight took the keyboard; the chosen pairs are for that weight too.
        let weight = cx.view.key();
        if self.list.weight != weight {
            self.list.weight = weight;
            if self.list.chosen.several() {
                self.list.keys.take();
            }
        }
        let response = self.list.keys.widget(ui, ui.available_rect_before_wrap(), cx.slot.with("kern rows"), words.pairs.as_str(), cx.now());
        let given = take_edits(ui, response.id);
        claim_edits(ui, &response, &[EditCommand::Copy, EditCommand::Cut, EditCommand::Paste, EditCommand::Delete, EditCommand::SelectAll]);
        if response.clicked() {
            self.list.keys.take();
        }
        // Delete with other keys held is the list's own, and it too is only for pairs one picked in it.
        let everywhere = Keys::everywhere(ui, response.id);
        let picked = (everywhere || given.contains(&EditCommand::Delete)) && used::takes_own(ui.ctx(), self.marked(cx));
        let given = given.into_iter().filter(|edit| picked || *edit != EditCommand::Delete).collect();
        let everywhere = (everywhere && picked).then_some(Act::DeleteAll);
        (given, everywhere)
    }

    fn pairs_list(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) -> Option<Act> {
        let list = self.listed(cx);
        self.list.shown = Some(Rc::clone(&list));
        self.follow_held(ui, canvas, cx);
        let (given, mut act) = self.keyboard(ui, cx, words);
        if list.is_empty() {
            self.none(ui, cx, words);
        } else {
            for hand in self.rows(ui, cx, &list, words) {
                act = self.hand(hand, ui, &list, canvas, cx, words).or(act);
            }
        }
        for edit in given {
            match edit {
                EditCommand::Copy => self.act(Act::Copy, cx, words),
                EditCommand::Cut => self.cut(ui, cx, words),
                EditCommand::Paste => self.act(Act::Paste, cx, words),
                EditCommand::Delete => self.act(Act::Delete, cx, words),
                EditCommand::SelectAll => {
                    self.list.chosen.all(&list);
                    used::picks(ui.ctx(), self.marked(cx));
                }
                _ => {}
            }
        }
        act
    }

    /// Carries out what the hand did on a row.
    fn hand(&mut self, hand: Hand, ui: &Ui, list: &Rc<Vec<Pair>>, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) -> Option<Act> {
        match hand {
            Hand::Press(pair) => {
                self.list.keys.take();
                self.finish(cx);
                if self.list.chosen.press(list, &pair, ui.input(|i| i.modifiers)) {
                    self.show_pair(&pair, canvas, cx);
                }
                used::picks(ui.ctx(), self.marked(cx));
            }
            Hand::Open(pair) => {
                self.finish(cx);
                self.list.chosen.only(&pair);
                self.list.typing = true;
                ui.ctx().request_repaint();
            }
            Hand::Second(pair) => {
                self.list.keys.take();
                self.finish(cx);
                used::picks(ui.ctx(), self.marked(cx));
                if !self.list.chosen.has(&pair) {
                    self.list.chosen.only(&pair);
                    self.show_pair(&pair, canvas, cx);
                }
            }
            Hand::Menu(row) => {
                self.list.keys.take();
                return match row {
                    "check" => {
                        self.check_rows(canvas, cx);
                        used::picks(ui.ctx(), self.marked(cx));
                        None
                    }
                    "copy" => Some(Act::Copy),
                    "paste" => Some(Act::Paste),
                    "delete" => Some(Act::Delete),
                    _ => Some(Act::DeleteAll),
                };
            }
            Hand::Rename(question) => {
                self.list.keys.take();
                self.finish(cx);
                cx.fire(CommandRef::with_params("dialog.renameKerningGroup", question));
            }
            Hand::Turn(pair, turn) => {
                let rows = self.with_chosen(&pair, list);
                let view = cx.view.clone();
                self.turn_value(turn, &view, (&pair, rows.as_slice()), cx, words);
                self.typed_in_row(ui);
            }
            Hand::Typed(pair, text) => {
                let rows = self.with_chosen(&pair, list);
                self.enter_many(&text, &rows, cx, words);
                self.typed_in_row(ui);
            }
            Hand::Check(pair, on) => {
                if on {
                    self.seen.mark(&cx.view, &pair);
                } else {
                    self.seen.unmark(&cx.view, &pair);
                }
            }
        }
        None
    }

    /// The pairs that a change in the row of `pair` goes to: the chosen ones when it is among them.
    fn with_chosen(&mut self, pair: &Pair, list: &Rc<Vec<Pair>>) -> Rc<Vec<Pair>> {
        let rows = self.list.chosen.rows(list);
        if rows.contains(pair) { rows } else { Rc::new(vec![pair.clone()]) }
    }

    /// Enter in the field of a row goes back to the rows.
    fn typed_in_row(&mut self, ui: &Ui) {
        if kit::typing_ended(ui.ctx()) {
            self.list.keys.take();
        }
    }

    fn idle_list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &KernToolWords) -> Option<Act> {
        let list = self.idle_pairs(&cx.view);
        let (given, mut act) = self.keyboard(ui, cx, words);
        if list.is_empty() {
            self.none(ui, cx, words);
        } else if let Some((pair, mods, deletes)) = self.idle_rows(ui, &list, words) {
            self.list.keys.take();
            if !deletes {
                self.list.idle.press(&list, &pair, mods);
                used::picks(ui.ctx(), self.marked(cx));
            } else if !self.list.idle.has(&pair) {
                self.list.idle.only(&pair);
            }
            act = deletes.then_some(Act::DeleteAll).or(act);
        }
        for edit in given {
            match edit {
                EditCommand::SelectAll => {
                    self.list.idle.all(&list);
                    used::picks(ui.ctx(), self.marked(cx));
                }
                EditCommand::Delete => act = Some(Act::DeleteAll),
                _ => {}
            }
        }
        act
    }

    /// What the list says without pairs.
    fn none(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let asks = self.pairs.which == Which::File && self.pairs.find.trim().is_empty() && !self.pairs.has_file();
        let opens = Section::bare(ui, "kern.none", |ui| {
            if asks {
                let line = panel::one(ui);
                return Button::new(words.open_list.as_str()).show(ui, line).clicked();
            }
            panel::empty(ui, words.no_pairs.as_str());
            false
        });
        if opens {
            self.open_pair_list(cx);
        }
    }

    /// The pair held on the canvas is the chosen one once it changes there.
    fn follow_held(&mut self, ui: &Ui, canvas: &Canvas, cx: &PlaceCx<'_>) {
        let held = self.target(canvas).map(|t| t.pair);
        if self.list.going.is_some() {
            used::goes(ui.ctx());
        }
        // A pair that was offered stands on the canvas a little later. Until then another one is held.
        if self.list.going.as_ref().is_some_and(|(pair, since)| held.as_ref() != Some(pair) && cx.now() - since < COMING) {
            return;
        }
        self.list.going = None;
        // While the canvas holds none, as before its first lines are laid out, the chosen rows stay.
        if let Some(pair) = held.filter(|pair| self.list.held.as_ref() != Some(pair)) {
            self.list.chosen.only(&pair);
            self.list.chosen.reveal = true;
            self.list.held = Some(pair);
        }
    }

    /// Two letters and more stand in the strip as they are typed.
    fn field(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let rect = panel::one(ui);
        let before = self.pairs.find.clone();
        let typed = kit::find(ui, rect, cx.slot.with("kern find"), words.find_pair.as_str(), &mut self.pairs.find, self.ask_find);
        if typed.has_focus {
            self.ask_find = false;
        }
        if before != self.pairs.find {
            self.show_typed(canvas, cx);
        }
    }

    /// Offers what stands in the search as a text; the gap held is the one between the first two letters read.
    fn show_typed(&mut self, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let letters = doc.letters(&self.pairs.find);
        if letters.len() < 2 {
            return;
        }
        let pair = Reading::of(&cx.view, &self.pairs.find).pair(0);
        let name = pair.map_or_else(|| self.pairs.find.clone(), |p| show(&cx.view, &p));
        let text = canvas.like(letters.iter().map(|n| item(&doc, n)).collect(), cx);
        self.pick = None;
        self.fresh();
        canvas.offer(Offer { by: "kern", name, text, hold: Some(1) }, cx);
    }

    /// Gives `pair` a place in the font, with 0 where it has no value yet, and lists it alone.
    fn add_pair(&mut self, text: &str, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let Some(pair) = Reading::of(&cx.view, text).pair(0) else { return };
        self.finish(cx);
        let view = cx.view.clone();
        if !has_value(&view, &pair) && Self::open_here(&view, cx, words) {
            let held = values::hold(&view, &pair);
            if !held.is_empty() {
                cx.edit(values::change(&held, 0.0, KernToolWords::english().add_pair.as_str()));
            }
        }
        self.pairs.find = text.trim().to_string();
        self.list.chosen.only(&pair);
        self.show_typed(canvas, cx);
    }

    /// The bottom row: what adds and copies, how many of the list are checked, and what deletes.
    fn bottom(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) -> Option<Act> {
        let (line, side) = (ui.available_rect_before_wrap(), part::slot());
        let way = Way::of(line);
        let square = |x: f32| Rect::from_min_size(pos2(x, line.center().y - side / 2.0), vec2(side, side));
        let left = line.left() + part::S;
        let add = IconButton::new(Icon::Plus, words.add_pair.as_str()).show(ui, way.rect(square(left)));
        self.adding(ui, &add, canvas, cx, words);
        let idle = self.idle_shows();
        let any = if idle { self.list.idle.lead().is_some() } else { !self.chosen_pairs().is_empty() };
        let copies = IconButton::new(Icon::Copy, words.copy_pairs.as_str()).off(idle || !any).show(ui, way.rect(square(left + side))).clicked();
        let trash = square(line.right() - part::S - side);
        let deletes = IconButton::new(Icon::Trash, words.delete.as_str()).key("Del").off(!any).deletes(ui, way.rect(trash), || self.marked(cx));
        if !idle && let Some(list) = self.list.shown.clone() {
            let text = format!("{} / {}", self.count_checked(cx, &list), list.len());
            let wide = kit::mark_width(ui, &text);
            let at = Rect::from_min_size(pos2(trash.left() - part::S - wide, line.center().y), vec2(wide, 0.0));
            let count = kit::mark(ui, way.rect(at).min, Icon::Checks, &text, Look::of(ui).quiet);
            let response = ui.interact(count, cx.slot.with("kern checked"), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words.checked_count.fill(&[("count", &text)])));
            response.on_hover_text(words.checked.as_str());
        }
        let delete = if idle { Act::DeleteAll } else { Act::Delete };
        copies.then_some(Act::Copy).or(deletes.then_some(delete))
    }

    /// The popover of Add Pair: two letters or their names, and Enter.
    fn adding(&mut self, ui: &mut Ui, opener: &Response, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let (mut text, mut held) = std::mem::take(&mut self.list.adding);
        let view = cx.view.clone();
        let id = cx.slot.with("kern add pair");
        let entered = panel::popover(ui, opener, words.add_pair.as_str(), part::POPOVER, |ui| {
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            let rect = panel::one(ui);
            held |= kit::find(ui, rect, id, words.find_pair.as_str(), &mut text, !held).has_focus;
            let ready = Reading::of(&view, &text).pair(0).is_some();
            let rect = panel::one(ui);
            let pressed = Button::new(words.add_pair.as_str()).main().off(!ready).show(ui, rect).clicked();
            ready && (pressed || enter)
        });
        match entered {
            Some(true) => {
                panel::shut(ui, opener);
                self.add_pair(&text, canvas, cx, words);
            }
            Some(false) => self.list.adding = (text, held),
            None => {}
        }
    }

    fn count_checked(&mut self, cx: &PlaceCx<'_>, list: &Rc<Vec<Pair>>) -> usize {
        let version = self.seen.version();
        let font_now = Arc::clone(&cx.view.doc.font);
        let weight = cx.view.key();
        if let Some((from, was, font, at, count)) = &self.list.counted
            && Rc::ptr_eq(from, list)
            && *was == version
            && *at == weight
            && (Arc::ptr_eq(font, &font_now) || self.changing())
        {
            return *count;
        }
        let count = list.iter().filter(|p| self.seen.state(&cx.view, p) == State::Seen).count();
        self.list.counted = Some((Rc::clone(list), version, font_now, weight, count));
        count
    }

    /// As Delete, only for pairs one picked in the list: a pair can be chosen because the canvas holds it. That nothing was
    /// cut is said, for the clipboard still has what it had.
    fn cut(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        // A refused Cut leaves the pick for the next one.
        if self.idle_shows() || self.refuses_cut(cx, words) {
            return;
        }
        if !used::takes_own(ui.ctx(), self.marked(cx)) {
            cx.say(words.cut_unpicked.as_str());
            return;
        }
        let rows = self.chosen_pairs();
        self.cut_rows(&rows, cx, words);
    }

    fn act(&mut self, act: Act, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        if self.idle_shows() {
            if matches!(act, Act::Delete | Act::DeleteAll) {
                let list = self.idle_pairs(&cx.view);
                let rows = self.list.idle.rows(&list);
                self.delete_idle(&rows, cx);
            }
            return;
        }
        let rows = self.chosen_pairs();
        match act {
            Act::Copy => {
                self.copy_rows(&rows, cx, words);
            }
            Act::Paste => self.paste_rows(cx, words),
            Act::Delete => self.delete_rows(&rows, false, cx, words),
            Act::DeleteAll => self.delete_rows(&rows, true, cx, words),
        }
    }

    /// Opens a dialog of the font's kerning at the held weight, with `pick` for the chosen `rows`, else for all pairs. It
    /// takes pairs of one direction: that of the row pressed last.
    pub(super) fn ask_for(&mut self, dialog: &str, pick: bool, rows: &[Pair], cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        let view = &cx.view;
        let way = |pair: &Pair| reading::reads(view, pair).map(|reads| reads.direction);
        let direction = self.list.chosen.lead().and_then(way).or_else(|| rows.iter().find_map(way)).unwrap_or(Direction::Ltr);
        let master = view.weight().and_then(|w| w.nearest()).map(str::to_string);
        let mut params = json!({ "direction": direction.name(), "master": master });
        if pick && rows.len() <= PICKED {
            // To take pairs away the dialog looks at every weight, and each may keep the pair in another way.
            let masters = if dialog == "dialog.removeKerningPairs" { values::own_masters(view) } else { master.into_iter().collect() };
            let mut pairs: BTreeSet<(String, String)> = BTreeSet::new();
            for pair in rows.iter().filter(|pair| way(pair) == Some(direction)) {
                let stored = values::stored_for(view, std::slice::from_ref(pair), &masters);
                if stored.is_empty() {
                    let (left, right) = values::widest(view, pair);
                    pairs.insert(if direction == Direction::Rtl { (right, left) } else { (left, right) });
                }
                let side = |pair: &Value, key: &str| pair.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
                pairs.extend(stored.iter().map(|(.., pair)| (side(pair, "left"), side(pair, "right"))));
            }
            put(&mut params, "pairs", json!(pairs));
        }
        cx.fire(CommandRef::with_params(dialog, params));
    }

    /// The pairs with their values, and what the hand did on them.
    fn rows(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, list: &[Pair], words: &KernToolWords) -> Vec<Hand> {
        // Scrolled to only when it changed, so that one can scroll away from it.
        let reveal = std::mem::take(&mut self.list.chosen.reveal) || self.list.typing;
        let target = self.list.chosen.lead().filter(|_| reveal).and_then(|lead| place(list, lead));
        let types = std::mem::take(&mut self.list.typing).then_some(target).flatten();
        let off = locked(&cx.view).is_some();
        let mut hands = Vec::new();
        kit::bare_scroll(ui);
        egui::ScrollArea::vertical().id_salt("kern pairs").auto_shrink([false, false]).show_viewport(ui, |ui, shown| {
            let (origin, width) = (ui.max_rect().min, ui.max_rect().width());
            ui.set_height(list.len() as f32 * ROW);
            if let Some(i) = target {
                let y = i as f32 * ROW;
                if y < shown.top() || y + ROW > shown.bottom() {
                    let rect = Rect::from_min_size(origin + vec2(0.0, y), vec2(1.0, ROW));
                    // One step past the edge scrolls by a row, a pair from far away comes to the middle.
                    let near = y > shown.top() - 2.0 * ROW && y < shown.bottom() + ROW;
                    ui.scroll_to_rect_animation(rect, (!near).then_some(Align::Center), egui::style::ScrollAnimation::none());
                }
            }
            let first = (shown.top() / ROW).floor().max(0.0) as usize;
            let count = (shown.height() / ROW).ceil().max(0.0) as usize + 1;
            for (i, pair) in list.iter().enumerate().skip(first).take(count) {
                let rect = Rect::from_min_size(origin + vec2(0.0, i as f32 * ROW), vec2(width, ROW));
                ui.push_id(("kern pair", &pair.0, &pair.1), |ui| self.row_of(ui, cx, (rect, pair), (off, types == Some(i)), words, &mut hands));
            }
            // Its row was too far away to open the field: in the next pass it shows.
            if types.is_some_and(|i| i < first || i >= first + count) {
                self.list.typing = true;
                ui.ctx().request_repaint();
            }
        });
        hands
    }

    /// One pair: its letters, a sign where it is an exception, its value and its check.
    fn row_of(
        &self,
        ui: &mut Ui,
        cx: &PlaceCx<'_>,
        (rect, pair): (Rect, &Pair),
        (off, types): (bool, bool),
        words: &KernToolWords,
        hands: &mut Vec<Hand>,
    ) {
        let look = Look::of(ui);
        let view: &View = &cx.view;
        let kerned = reading::reads(view, pair).is_some();
        // A pair the font has no kerning for is not one that is kerned by 0.
        let now = (kerned && has_value(view, pair)).then(|| value(view, pair));
        let alone = values::alone(view, pair);
        let exception = alone.left || alone.right;
        let mut name = format!("{} {}", show(view, pair), if kerned { signed(value(view, pair)) } else { String::new() });
        if exception {
            name = format!("{name}  {}", words.exception.as_str());
        }
        let chosen = self.list.chosen.has(pair);
        let response = press_on(ui, rect, ui.scope_id().with("row"), &name, true, chosen);
        let over = ui.rect_contains_pointer(rect);
        if chosen || over {
            ui.painter().rect_filled(rect, 0.0, if chosen { look.soft } else { look.hover });
        }
        let side = part::row_icon();
        let check = Rect::from_min_size(pos2(rect.right() - part::S - side, rect.center().y - side / 2.0), vec2(side, side));
        let field = Rect::from_center_size(pos2(check.left() - part::XS - FIELD / 2.0, rect.center().y), vec2(FIELD, part::field()));
        let sign = Rect::from_min_size(pos2(field.left() - part::M - size::icon(), rect.center().y - size::icon() / 2.0), Vec2::splat(size::icon()));
        let end = if exception { sign.left() } else { field.left() } - part::M;
        let letters = Rect::from_min_max(pos2(rect.left() + part::SIDE, rect.top()), pos2(end, rect.bottom()));
        let [check, field, sign, letters] = [check, field, sign, letters].map(|at| Way::of(rect).rect(at));
        let checked = self.seen.state(view, pair) == State::Seen;
        draw_pair(ui, view, cx.ink, pair, (letters, LETTERS, false), if checked { look.quiet } else { look.ink });
        if exception {
            icon::paint(ui.painter(), sign, Icon::Exception, size::icon(), look.quiet);
            kit::tip(ui, "exception", sign, words.exception.as_str());
        }

        if types {
            // The field opens for typing once it has the keyboard: its name is that of [`Number`].
            let id = ui.scope_id().with(("panel.number", kit::key(ui, words.kerning.as_str())));
            ui.memory_mut(|m| m.request_focus(id));
        }
        let number = Number::new(words.kerning.as_str(), now).range(-LARGEST..=LARGEST).off(off || !kerned);
        let (turn, text) = number.show_text(ui, field);
        let name = if checked { &words.uncheck } else { &words.check };
        hands.extend(panel::check_in_row(ui, check, name.as_str(), checked).map(|on| Hand::Check(pair.clone(), on)));
        if clicks::twice(&response) && kerned {
            hands.push(Hand::Open(pair.clone()));
        } else if response.clicked() {
            hands.push(Hand::Press(pair.clone()));
        } else if response.secondary_clicked() {
            hands.push(Hand::Second(pair.clone()));
        }
        hands.extend(turn.map(|turn| Hand::Turn(pair.clone(), turn)));
        hands.extend(text.map(|text| Hand::Typed(pair.clone(), text)));
        let [left, right] = [Side::Left, Side::Right].map(|side| values::renames(view, pair, side));
        let rows = [
            MenuRow::new("check", words.check_next.as_str()).key("Enter"),
            MenuRow::Line,
            MenuRow::new("copy", words.copy_pairs.as_str()).key("Ctrl C"),
            MenuRow::new("paste", words.paste_pairs.as_str()).key("Ctrl V"),
            MenuRow::Line,
            MenuRow::new("delete", words.delete.as_str()).key("Del"),
            MenuRow::new("everywhere", words.delete_all.as_str()).key("Alt Del"),
            MenuRow::Line,
            MenuRow::new("left", words.rename_left.as_str()).off(off || left.is_none()),
            MenuRow::new("right", words.rename_right.as_str()).off(off || right.is_none()),
        ];
        hands.extend(panel::context_menu(ui, &response, words.pairs.as_str(), &rows).and_then(|row| match row {
            "left" => left.map(Hand::Rename),
            "right" => right.map(Hand::Rename),
            row => Some(Hand::Menu(row)),
        }));
    }
}
