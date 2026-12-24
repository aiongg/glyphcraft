//! The panel Pairs: a field to type letters, which pairs, their order, how many one has looked at, and the pairs. It
//! works with any tool.
//!
//! A press holds a pair on the canvas; Cmd and Shift choose more of them. The list then has the keyboard: the arrows, a
//! typed value, Delete, Copy and Paste act on the chosen pairs ([`super::many`]).

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::overlay::Anchor;
use craft::ui::contract::{Bind, Entry as Choice, Props as _, ShowContainer as _, Trigger};
use craft::ui::menu::{Menu, entry_rows};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft_ext::ui::list::{EditCommand, claim_edits, take_edits};
use egui::{Align, Align2, Layout, Pos2, Rect, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::Direction;
use serde_json::{Value, json};

use super::super::texts::Offer;
use super::super::{Canvas, item};
use super::chosen::{Chosen, Keys};
use super::idle::{Found, IdlePair};
use super::many::Common;
use super::tidy::{Clean, Part, Take};
use super::{Kern, KernToolWords, has_value, show, signed, value};
use crate::places::kern::pairs::{Sort, Which, place, scripts};
use crate::places::kern::reading::{self, Reading, Script, to_left};
use crate::places::kern::seen::State;
use crate::places::kern::values::{self, Pair};
use crate::places::kit::{self, Icon, press_on, say};
use crate::places::shared::cell;
use crate::places::shared::line::{Line, Stage};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset, put};

/// The height of a row, and the size of its letters.
const ROW: f32 = 38.0;
const LETTERS: f32 = 28.0;
/// Most pairs that get a first value at once.
const FIRST: usize = 2_000;
/// Most pairs a dialog is opened for; with more chosen it is opened for all pairs. A dialog takes 20,000, and a font can
/// keep a pair in four ways.
const PICKED: usize = 5_000;
/// How long a pair may take to stand on the canvas after its row was pressed, in seconds.
const COMING: f64 = 0.5;
/// The width of the field for the value of several pairs.
const FIELD: f32 = 64.0;

/// What a list in an order of the panel's own was made from.
type MadeFrom = (Rc<Vec<Pair>>, Arc<Font>, usize);

/// A count of looked-at rows and what it was made for: the list, a number of its state, the font and the count.
type Counted = (Rc<Vec<Pair>>, u64, Arc<Font>, usize);

/// What the panel holds beside [`crate::places::kern::pairs::Pairs`].
#[derive(Default)]
pub struct List {
    by_value: bool,
    ordered: Option<(MadeFrom, Rc<Vec<Pair>>)>,
    /// How many of a list are looked at, and what that was counted for.
    counted: Option<Counted>,
    /// The pair held on the canvas when the list last showed. When it changes, its row is chosen and comes into view.
    pub(super) held: Option<Pair>,
    /// The pair of a pressed row on its way to the canvas, and since when.
    pub(super) going: Option<(Pair, f64)>,
    pub(super) chosen: Chosen<Pair>,
    pub(super) keys: Keys,
    /// The pairs as the panel showed them last.
    pub(super) shown: Option<Rc<Vec<Pair>>>,
    pub(super) common: Option<Common>,
    /// The value of the chosen pairs is being typed; `true` until its field has the keyboard.
    pub(super) typing: Option<bool>,
    /// Where the menu of a right click stands.
    menu: Option<Pos2>,
    pub(super) part: Option<Part>,
    weight: usize,
    pub(super) idle: Chosen<IdlePair>,
    pub(super) idle_found: Option<Found>,
}

impl List {
    pub fn save(&self) -> Value {
        json!({ "byValue": self.by_value })
    }

    pub fn restore(&mut self, state: &Value) {
        self.by_value = state.get("byValue").and_then(Value::as_bool).unwrap_or(false);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    Of(Sort),
    Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    FirstValues,
    Auto,
    Distance,
    Remove,
    Take,
    Clean,
    Copy,
    Paste,
    Delete,
    DeleteAll,
}

impl Kern {
    /// The pairs of the panel, in its order.
    fn listed(&mut self, cx: &PlaceCx<'_>) -> Rc<Vec<Pair>> {
        let list = self.pairs.list(&cx.view, &self.near, &self.seen, self.changing());
        if !self.list.by_value {
            return list;
        }
        let font = &cx.view.doc.font;
        if let Some(((from, was, weight), ordered)) = &self.list.ordered
            && Rc::ptr_eq(from, &list)
            && *weight == cx.view.weight
            && (Arc::ptr_eq(was, font) || self.changing())
        {
            return Rc::clone(ordered);
        }
        let mut valued: Vec<(f64, &Pair)> = list.iter().map(|p| (cx.view.kern(&p.0, &p.1), p)).collect();
        valued.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ordered = Rc::new(valued.into_iter().map(|(_, p)| p.clone()).collect::<Vec<_>>());
        self.list.ordered = Some(((list, Arc::clone(font), cx.view.weight), Rc::clone(&ordered)));
        ordered
    }

    pub(super) fn pairs_panel(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        self.seen.follow(&cx.view.doc.font);
        self.field(ui, canvas, cx, &words);
        inset(ui, gap::S, |ui| {
            let found = scripts(&cx.view.doc);
            if let Which::Of(script) = self.pairs.which
                && !found.contains(&script)
            {
                self.pairs.which = Which::Common;
            }
            let of = |script: Script| {
                let text = if script == Script::Hebrew { &words.common_hebrew } else { &words.common_arabic };
                Choice::new(Which::Of(script), text.as_str().to_string())
            };
            let mut choices = vec![Choice::new(Which::Common, words.common.as_str().to_string())];
            choices.extend(found.into_iter().map(of));
            choices.push(Choice::new(Which::All, words.all.as_str().to_string()));
            choices.push(Choice::new(Which::Exceptions, words.exceptions.as_str().to_string()));
            choices.push(Choice::new(Which::Idle, words.idle.as_str().to_string()));
            if let Some(which) = kit::pick(ui, words.which.as_str(), &self.pairs.which, &choices, ui.available_width()) {
                self.pairs.which = which;
                self.pairs.find.clear();
            }
            if self.idle_shows() {
                return;
            }
            let now = if self.list.by_value { Order::Value } else { Order::Of(self.pairs.sort) };
            let choices = [
                (Order::Of(Sort::List), &words.sort_list),
                (Order::Value, &words.sort_value),
                (Order::Of(Sort::Unseen), &words.sort_unseen),
                (Order::Of(Sort::Tight), &words.sort_tight),
                (Order::Of(Sort::Uneven), &words.sort_uneven),
            ]
            .map(|(order, text)| Choice::new(order, text.as_str().to_string()));
            if let Some(order) = kit::pick(ui, words.sort.as_str(), &now, &choices, ui.available_width()) {
                self.list.by_value = order == Order::Value;
                if let Order::Of(sort) = order {
                    self.pairs.sort = sort;
                }
            }
        });
        self.end_run(ui, cx);
        if self.idle_shows() {
            self.idle_panel(ui, cx, &words);
        } else {
            self.pairs_list(ui, canvas, cx, &words);
        }
    }

    /// The list as one widget with the keyboard, the Edit commands it was given, and Delete with Alt.
    fn keyboard(&mut self, ui: &Ui, cx: &PlaceCx<'_>, words: &KernToolWords) -> (Response, Vec<EditCommand>, Option<Act>) {
        // A press on another weight took the keyboard; the chosen pairs are for that weight too.
        if self.list.weight != cx.view.weight {
            self.list.weight = cx.view.weight;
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
        let everywhere = Keys::everywhere(ui, response.id).then_some(Act::DeleteAll);
        (response, given, everywhere)
    }

    fn pairs_list(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let list = self.listed(cx);
        self.list.shown = Some(Rc::clone(&list));
        self.follow_held(canvas, cx);
        let act = self.list_head(ui, cx, &list, words);
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Look::of(ui).rule());
        ui.add_space(1.0);
        self.part(ui, cx, words);
        let (response, given, everywhere) = self.keyboard(ui, cx, words);
        if list.is_empty() {
            Self::none(ui, words);
        } else if let Some((pair, second)) = self.rows(ui, cx, &list) {
            self.list.keys.take();
            self.finish(cx);
            let alone = if second {
                self.list.menu = ui.input(|i| i.pointer.interact_pos());
                let new = !self.list.chosen.has(&pair);
                if new {
                    self.list.chosen.only(&pair);
                }
                new
            } else {
                let mods = ui.input(|i| i.modifiers);
                self.list.chosen.press(&list, &pair, mods)
            };
            if alone {
                self.show_pair(&pair, canvas, cx);
            }
        }
        for edit in given {
            let rows = self.list.chosen.rows(&list);
            match edit {
                EditCommand::Copy => self.copy_rows(&rows, cx, words),
                EditCommand::Cut => {
                    self.copy_rows(&rows, cx, words);
                    self.delete_rows(&rows, false, cx, words);
                }
                EditCommand::Paste => self.paste_rows(cx, words),
                EditCommand::Delete => self.delete_rows(&rows, false, cx, words),
                EditCommand::SelectAll => self.list.chosen.all(&list),
                _ => {}
            }
        }
        if let Some(act) = act.or(everywhere).or(self.row_menu(ui, &response, words)) {
            self.act(act, cx, &list, words);
        }
    }

    fn idle_panel(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let list = self.idle_pairs(&cx.view);
        let row = ui.allocate_space(vec2(ui.available_width(), 26.0)).1;
        Self::idle_count(ui, row, list.len());
        let act = self.more(ui, row, words);
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Look::of(ui).rule());
        ui.add_space(1.0);
        self.part(ui, cx, words);
        let (response, given, everywhere) = self.keyboard(ui, cx, words);
        if list.is_empty() {
            Self::none(ui, words);
        } else if let Some((pair, second)) = self.idle_rows(ui, &list) {
            self.list.keys.take();
            if second {
                self.list.menu = ui.input(|i| i.pointer.interact_pos());
                if !self.list.idle.has(&pair) {
                    self.list.idle.only(&pair);
                }
            } else {
                let mods = ui.input(|i| i.modifiers);
                self.list.idle.press(&list, &pair, mods);
            }
        }
        for edit in given {
            match edit {
                EditCommand::SelectAll => self.list.idle.all(&list),
                EditCommand::Delete => {
                    let rows = self.list.idle.rows(&list);
                    self.delete_idle(&rows, cx, words);
                }
                _ => {}
            }
        }
        match act.or(everywhere).or(self.row_menu(ui, &response, words)) {
            Some(Act::Delete | Act::DeleteAll) => {
                let rows = self.list.idle.rows(&list);
                self.delete_idle(&rows, cx, words);
            }
            Some(act) => self.act(act, cx, &Rc::default(), words),
            None => {}
        }
    }

    fn none(ui: &mut Ui, words: &KernToolWords) {
        inset(ui, gap::M, |ui| {
            ui.add_space(gap::M);
            super::pane::wrapped(ui, words.no_pairs.as_str(), font(size::SMALL), Look::of(ui).quiet);
        });
    }

    /// The pair held on the canvas is the chosen one once it changes there.
    fn follow_held(&mut self, canvas: &Canvas, cx: &PlaceCx<'_>) {
        let held = self.target(canvas).map(|t| t.pair);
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
        let width = ui.available_width();
        let rect = Rect::from_min_size(ui.cursor().min + vec2(gap::S, gap::S), vec2(width - 2.0 * gap::S, 30.0));
        let before = self.pairs.find.clone();
        let typed = kit::find(ui, rect, cx.slot.with("kern find"), words.find.as_str(), &mut self.pairs.find, self.ask_find);
        ui.allocate_space(vec2(width, gap::S + 30.0 + gap::XS));
        if typed.has_focus {
            self.ask_find = false;
        }
        if before != self.pairs.find {
            let doc = Rc::clone(&cx.view.doc);
            let letters = doc.letters(&self.pairs.find);
            if letters.len() >= 2 {
                let pair = Reading::of(&cx.view, &self.pairs.find).pair(0);
                let name = pair.map_or_else(|| self.pairs.find.clone(), |p| show(&cx.view, &p));
                let text = canvas.like(letters.iter().map(|n| item(&doc, n)).collect(), cx);
                self.pick = None;
                self.fresh();
                // The gap held is the one between the first two letters read.
                canvas.offer(Offer { by: "kern", name, text, hold: Some(1) }, cx);
            }
        }
    }

    /// How many of the list are looked at, or the value of the chosen pairs, with the menu of what can be done to the list.
    fn list_head(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, list: &Rc<Vec<Pair>>, words: &KernToolWords) -> Option<Act> {
        let row = ui.allocate_space(vec2(ui.available_width(), 26.0)).1;
        let chosen = self.list.chosen.rows(list);
        if chosen.len() > 1 || (self.list.typing.is_some() && !chosen.is_empty()) {
            self.value_of_rows(ui, row, cx, &chosen, words);
        } else {
            self.list.typing = None;
            self.looked_at(ui, row, cx, list, words);
        }
        self.more(ui, row, words)
    }

    /// How many pairs are chosen, and a field for their value.
    fn value_of_rows(&mut self, ui: &mut Ui, row: Rect, cx: &mut PlaceCx<'_>, rows: &Rc<Vec<Pair>>, words: &KernToolWords) {
        let look = Look::of(ui);
        let text = rows.len().to_string();
        let count = kit::mark(ui, pos2(row.left() + gap::M, row.center().y), Icon::Check, &text, look.text);
        let response = ui.interact(count, cx.slot.with("kern chosen"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {text}", words.chosen.as_str())));
        response.on_hover_text(words.chosen.as_str());
        let now = self.common_value(&cx.view, rows).map(signed).unwrap_or_default();
        let right = row.right() - gap::XS - size::icon_button() - gap::S;
        let field = Rect::from_min_max(pos2((right - FIELD).max(count.right() + gap::S), row.top()), pos2(right, row.bottom()));
        let take = self.list.typing == Some(true);
        let typed = kit::typed_number(ui, field, cx.slot.with("kern value of rows"), words.value_many.as_str(), &now, "–", take);
        let left = self.list.typing == Some(false) && !typed.has_focus;
        self.list.typing = if take { Some(!typed.has_focus) } else { typed.has_focus.then_some(false) };
        if let Some(text) = &typed.entered {
            self.enter_many(text, rows, cx, words);
        }
        // Enter and Escape go back to the rows; a press elsewhere has taken the keyboard there.
        let ended = typed.has_focus && kit::typing_ended(ui.ctx());
        if ended || (left && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
            self.list.typing = None;
            self.list.keys.take();
        }
    }

    fn looked_at(&mut self, ui: &mut Ui, row: Rect, cx: &PlaceCx<'_>, list: &Rc<Vec<Pair>>, words: &KernToolWords) {
        let look = Look::of(ui);
        let version = self.seen.version();
        let font_now = Arc::clone(&cx.view.doc.font);
        let kept = self
            .list
            .counted
            .as_ref()
            .filter(|(from, v, was, _)| Rc::ptr_eq(from, list) && *v == version && (Arc::ptr_eq(was, &font_now) || self.changing()));
        let seen = match kept {
            Some((.., count)) => *count,
            None => {
                let count = list.iter().filter(|p| self.seen.state(&cx.view, p) == State::Seen).count();
                self.list.counted = Some((Rc::clone(list), version, font_now, count));
                count
            }
        };
        let text = format!("{seen} / {}", list.len());
        let count = kit::mark(ui, pos2(row.left() + gap::M, row.center().y), Icon::Seen, &text, look.quiet);
        let response = ui.interact(count, cx.slot.with("kern looked at"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {text}", words.looked.as_str())));
        response.on_hover_text(words.looked.as_str());
    }

    /// The button with the menu, at the right end of `row`.
    fn more(&mut self, ui: &mut Ui, row: Rect, words: &KernToolWords) -> Option<Act> {
        let button = Rect::from_min_max(pos2(row.right() - gap::XS - size::icon_button(), row.top()), pos2(row.right() - gap::XS, row.bottom()));
        let choices = self.choices(words);
        kit::part(ui, button, "kern more", Layout::left_to_right(Align::Center), |ui| {
            let response = kit::icon_button(ui, Icon::Dots, words.more.as_str(), "", None, true);
            kit::picked(Menu::new(words.more.as_str().to_string()).opened_by(&response, Trigger::Click).pick(ui, &choices).picked, ui)
        })
    }

    /// The menu of a right click on a row; `list` is the widget of the whole list.
    fn row_menu(&mut self, ui: &mut Ui, list: &Response, words: &KernToolWords) -> Option<Act> {
        let at = self.list.menu?;
        let choices = self.choices(words);
        let mut open = true;
        let shown = Menu::context(words.pairs.as_str().to_string(), list)
            .id_salt("kern.pairs.menu")
            .anchor(Anchor::Point(at))
            .open(Bind::bound(&mut open))
            .show(ui, |ui, _| entry_rows(ui, &choices).and_then(|i| choices.get(i)).and_then(Choice::value).copied());
        let picked = shown.inner.flatten();
        if picked.is_some() || !open || shown.output.closed.is_some() {
            self.list.menu = None;
            self.list.keys.take();
        }
        picked
    }

    /// What the menu offers: first what goes to the chosen rows.
    fn choices(&self, words: &KernToolWords) -> Vec<Choice<Act>> {
        let idle = self.idle_shows();
        let any = if idle { self.list.idle.lead().is_some() } else { self.list.chosen.lead().is_some() };
        let entry = |act: Act, text: &str, on: bool| Choice::new(act, text.to_string()).enabled(on);
        if idle {
            return vec![entry(Act::DeleteAll, words.delete_all.as_str(), any), Choice::separator(), entry(Act::Clean, words.clean.as_str(), true)];
        }
        vec![
            entry(Act::Copy, words.copy.as_str(), any),
            entry(Act::Paste, words.paste.as_str(), true),
            entry(Act::Delete, words.delete.as_str(), any),
            entry(Act::DeleteAll, words.delete_all.as_str(), any),
            Choice::separator(),
            entry(Act::Take, words.take.as_str(), true),
            entry(Act::Clean, words.clean.as_str(), true),
            Choice::separator(),
            entry(Act::FirstValues, words.first_values.as_str(), true),
            entry(Act::Auto, words.auto.as_str(), true),
            entry(Act::Distance, words.distance.as_str(), true),
            entry(Act::Remove, words.remove.as_str(), true),
        ]
    }

    fn act(&mut self, act: Act, cx: &mut PlaceCx<'_>, list: &Rc<Vec<Pair>>, words: &KernToolWords) {
        let rows = self.list.chosen.rows(list);
        match act {
            Act::Copy => self.copy_rows(&rows, cx, words),
            Act::Paste => self.paste_rows(cx, words),
            Act::Delete => self.delete_rows(&rows, false, cx, words),
            Act::DeleteAll => self.delete_rows(&rows, true, cx, words),
            Act::Take => self.list.part = Some(Part::Take(Take::new(rows.len() > 1))),
            Act::Clean => self.list.part = Some(Part::Clean(Clean::default())),
            Act::FirstValues => self.first_values(cx, list),
            Act::Auto => self.ask_for("dialog.autoKern", !rows.is_empty(), &rows, cx),
            Act::Distance => self.ask_for("dialog.kernToDistance", !rows.is_empty(), &rows, cx),
            // One pair alone needs no rule to go by.
            Act::Remove => self.ask_for("dialog.removeKerningPairs", rows.len() > 1, &rows, cx),
        }
    }

    /// Opens a dialog of the font's kerning at the held weight, with `pick` for the chosen `rows`, else for all pairs. It
    /// takes pairs of one direction: that of the row pressed last.
    fn ask_for(&mut self, dialog: &str, pick: bool, rows: &[Pair], cx: &mut PlaceCx<'_>) {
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

    /// First values for the pairs of the list that have none, in every drawing of the row. The engine measures from the
    /// baseline up and by Latin letters, so pairs read from right to left get none.
    fn first_values(&mut self, cx: &mut PlaceCx<'_>, list: &[Pair]) {
        self.finish(cx);
        let own = values::own_masters(&cx.view);
        let masters: Vec<String> = cx.view.doc.weights.iter().filter_map(|w| w.drawn.clone()).filter(|m| own.contains(m)).collect();
        let mut pairs: Vec<(String, String)> = Vec::new();
        for pair in list.iter().filter(|p| !to_left(&cx.view, p) && values::missing(&cx.view, p, &masters)) {
            let widest = values::widest(&cx.view, pair);
            if !pairs.contains(&widest) && pairs.len() < FIRST {
                pairs.push(widest);
            }
        }
        if pairs.is_empty() {
            self.valued = Some(0);
        } else {
            cx.ask("first values", "kerning.autoKern", json!({ "pairs": pairs, "masters": masters, "keepExisting": true }));
        }
    }

    /// The pairs with their values; returns the one that was pressed, and whether with the second button.
    fn rows(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, list: &[Pair]) -> Option<(Pair, bool)> {
        let look = Look::of(ui);
        let held = self.list.held.clone();
        // Scrolled to only when it changed, so that one can scroll away from it.
        let reveal = std::mem::take(&mut self.list.chosen.reveal);
        let target = self.list.chosen.lead().filter(|_| reveal).and_then(|lead| place(list, lead));
        let scale = LETTERS / cx.view.em() as f32;
        let mut picked = None;
        egui::ScrollArea::vertical().id_salt("kern pairs").auto_shrink([false, false]).show_viewport(ui, |ui, shown| {
            let origin = ui.max_rect().min;
            let width = ui.max_rect().width();
            ui.set_height(list.len() as f32 * ROW + 2.0 * gap::S);
            if let Some(i) = target {
                let y = gap::S + i as f32 * ROW;
                if y < shown.top() || y + ROW > shown.bottom() {
                    let rect = Rect::from_min_size(origin + vec2(0.0, y), vec2(1.0, ROW));
                    // One step past the edge scrolls by a row, a pair from far away comes to the middle.
                    let near = y > shown.top() - 2.0 * ROW && y < shown.bottom() + ROW;
                    ui.scroll_to_rect_animation(rect, (!near).then_some(Align::Center), egui::style::ScrollAnimation::none());
                }
            }
            let first = ((shown.top() - gap::S) / ROW).floor().max(0.0) as usize;
            let count = (shown.height() / ROW).ceil().max(0.0) as usize + 1;
            for (i, pair) in list.iter().enumerate().skip(first).take(count) {
                let rect = Rect::from_min_size(origin + vec2(gap::XS, gap::S + i as f32 * ROW), vec2(width - 2.0 * gap::XS, ROW));
                let on = held.as_ref() == Some(pair);
                let chosen = self.list.chosen.has(pair);
                let kerned = reading::reads(&cx.view, pair).is_some();
                let text = if kerned { signed(value(&cx.view, pair)) } else { String::new() };
                let name = format!("{} {text}", show(&cx.view, pair));
                let response = press_on(ui, rect, ui.scope_id().with(("pair", i)), &name, true, chosen);
                if chosen || response.hovered() {
                    ui.painter().rect_filled(rect, look.radius, if chosen { look.soft } else { look.hover });
                }
                let (face, colour) = if on { (bold(size::TEXT), look.hold) } else { (font(size::TEXT), look.quiet) };
                // A pair the font has no kerning for is not one that is kerned by 0.
                let shown = if kerned && !has_value(&cx.view, pair) { "–" } else { text.as_str() };
                let end = say(ui, pos2(rect.right() - gap::S, rect.center().y), Align2::RIGHT_CENTER, shown, face, colour);
                let dot = match self.seen.state(&cx.view, pair) {
                    State::New => None,
                    State::Seen => Some(look.dot),
                    State::Changed => Some(look.unsaved),
                };
                if let Some(dot) = dot {
                    ui.painter().circle_filled(pos2(end.left() - gap::S, rect.center().y), 2.5, dot);
                }
                let line = Line::of(&cx.view, &[&pair.0, &pair.1]);
                let room = Rect::from_min_max(rect.min, pos2(end.left() - gap::L, rect.bottom()));
                let clip = ui.painter().with_clip_rect(room.intersect(ui.clip_rect()));
                let stage = Stage { origin: pos2(rect.left() + gap::S, rect.top() + 26.0), scale };
                cell::line(&clip, look, &cx.view, cx.ink, &line, stage, look.ink);
                // The second press of two types the value, over the list.
                if response.double_clicked() && kerned {
                    self.list.typing = Some(true);
                }
                if response.clicked() {
                    picked = Some((pair.clone(), false));
                } else if response.secondary_clicked() {
                    picked = Some((pair.clone(), true));
                }
            }
        });
        picked
    }
}
