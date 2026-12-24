//! The panel Pairs: a field to type letters, which pairs, their order, how many one has looked at, and the pairs. It
//! works with any tool.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::{Entry as Choice, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Key, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::super::texts::Offer;
use super::super::{Canvas, item};
use super::{Kern, KernToolWords, fill, show, signed, value};
use crate::places::kern::pairs::{Sort, Which, place, scripts};
use crate::places::kern::reading::{self, Reading, Script, to_left};
use crate::places::kern::seen::State;
use crate::places::kern::values::{self, Pair};
use crate::places::kit::{self, Icon, press_on, say};
use crate::places::shared::line::{Line, Stage};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// The height of a row, and the size of its letters.
const ROW: f32 = 38.0;
const LETTERS: f32 = 28.0;
/// Most pairs that get a first value at once.
const FIRST: usize = 2_000;

/// What a list in an order of the panel's own was made from.
type From = (Rc<Vec<Pair>>, Arc<Font>, usize);

/// What the panel holds beside [`crate::places::kern::pairs::Pairs`].
#[derive(Default)]
pub struct List {
    by_value: bool,
    ordered: Option<(From, Rc<Vec<Pair>>)>,
    /// How many of a list are looked at, and what that was counted for.
    counted: Option<(Rc<Vec<Pair>>, u64, Arc<Font>, usize)>,
    /// Bring the held pair into view.
    held: Option<Pair>,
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
}

impl Kern {
    /// The pairs of the panel, in its order.
    fn listed(&mut self, cx: &PlaceCx<'_>) -> Rc<Vec<Pair>> {
        let list = self.pairs.list(&cx.view, &self.near, &self.seen, self.change.is_some());
        if !self.list.by_value {
            return list;
        }
        let font = &cx.view.doc.font;
        if let Some(((from, was, weight), ordered)) = &self.list.ordered
            && Rc::ptr_eq(from, &list)
            && *weight == cx.view.weight
            && (Arc::ptr_eq(was, font) || self.change.is_some())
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
        let look = Look::of(ui);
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
            if let Some(which) = kit::pick(ui, words.which.as_str(), &self.pairs.which, &choices, ui.available_width()) {
                self.pairs.which = which;
                self.pairs.find.clear();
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
        let list = self.listed(cx);
        self.head(ui, cx, &list, &words);
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), look.rule());
        ui.add_space(1.0);
        if list.is_empty() {
            inset(ui, gap::M, |ui| {
                ui.add_space(gap::M);
                super::pane::wrapped(ui, words.no_pairs.as_str(), font(size::SMALL), look.quiet);
            });
            return;
        }
        if let Some(pair) = self.rows(ui, canvas, cx, &list) {
            self.list.held = Some(pair.clone());
            self.go_to(&pair, canvas, cx);
        }
    }

    /// Two letters and more stand in the strip as they are typed.
    fn field(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let width = ui.available_width();
        let rect = Rect::from_min_size(ui.cursor().min + vec2(gap::S, gap::S), vec2(width - 2.0 * gap::S, 30.0));
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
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
        if enter && typed.has_focus {
            ui.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
    }

    /// How many of the list are looked at, with the menu of what can be done to the list.
    fn head(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, list: &Rc<Vec<Pair>>, words: &KernToolWords) {
        let look = Look::of(ui);
        let version = self.seen.version();
        let font_now = Arc::clone(&cx.view.doc.font);
        let kept = self.list.counted.as_ref().filter(|(from, v, was, _)| {
            Rc::ptr_eq(from, list) && *v == version && (Arc::ptr_eq(was, &font_now) || self.change.is_some())
        });
        let seen = match kept {
            Some((.., count)) => *count,
            None => {
                let count = list.iter().filter(|p| self.seen.state(&cx.view, p) == State::Seen).count();
                self.list.counted = Some((Rc::clone(list), version, font_now, count));
                count
            }
        };
        let row = ui.allocate_space(vec2(ui.available_width(), 26.0)).1;
        let button = Rect::from_min_max(pos2(row.right() - gap::XS - size::ICON_BUTTON, row.top()), pos2(row.right() - gap::XS, row.bottom()));
        let text = fill(&fill(words.looked.as_str(), "seen", &seen.to_string()), "count", &list.len().to_string());
        kit::lay_line(ui, pos2(row.left() + gap::M, row.center().y), &text, font(size::SMALL), look.quiet, button.left() - row.left() - gap::M);
        let mut act = None;
        kit::part(ui, button, "kern more", Layout::left_to_right(Align::Center), |ui| {
            let response = kit::icon_button(ui, Icon::Dots, words.more.as_str(), "", None, true);
            let choices = [
                (Act::FirstValues, &words.first_values),
                (Act::Auto, &words.auto),
                (Act::Distance, &words.distance),
                (Act::Remove, &words.remove),
            ]
            .map(|(act, text)| Choice::new(act, text.as_str().to_string()));
            act = Menu::new(words.more.as_str().to_string()).opened_by(&response, Trigger::Click).pick(ui, &choices).picked;
        });
        match act {
            Some(Act::FirstValues) => self.first_values(cx, list),
            Some(Act::Auto) => cx.fire(CommandRef::new("kerning.autoKern")),
            Some(Act::Distance) => cx.fire(CommandRef::new("kerning.kernToDistance")),
            Some(Act::Remove) => cx.fire(CommandRef::new("kerning.removePairsByRule")),
            None => {}
        }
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

    /// The pairs with their values; returns the one that was pressed.
    fn rows(&mut self, ui: &mut Ui, canvas: &Canvas, cx: &PlaceCx<'_>, list: &[Pair]) -> Option<Pair> {
        let look = Look::of(ui);
        let held = self.target(canvas).map(|t| t.pair);
        let at = held.as_ref().and_then(|p| place(list, p));
        // Scrolled to only when the held pair changed, so that one can scroll away from it.
        let target = at.filter(|_| held != self.list.held);
        self.list.held = held;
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
                    ui.scroll_to_rect_animation(rect, Some(Align::Center), egui::style::ScrollAnimation::none());
                }
            }
            let first = ((shown.top() - gap::S) / ROW).floor().max(0.0) as usize;
            let count = (shown.height() / ROW).ceil().max(0.0) as usize + 1;
            for (i, pair) in list.iter().enumerate().skip(first).take(count) {
                let rect = Rect::from_min_size(origin + vec2(gap::XS, gap::S + i as f32 * ROW), vec2(width - 2.0 * gap::XS, ROW));
                let on = at == Some(i);
                let kerned = reading::reads(&cx.view, pair).is_some();
                let text = if kerned { signed(value(&cx.view, pair)) } else { String::new() };
                let name = format!("{} {text}", show(&cx.view, pair));
                let response = press_on(ui, rect, ui.scope_id().with(("pair", i)), &name, true, on);
                if on || response.hovered() {
                    ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
                }
                let (face, colour) = if on { (bold(size::TEXT), look.hold) } else { (font(size::TEXT), look.quiet) };
                let end = say(ui, pos2(rect.right() - gap::S, rect.center().y), Align2::RIGHT_CENTER, &text, face, colour);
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
                Stage { origin: pos2(rect.left() + gap::S, rect.top() + 26.0), scale }.draw(&clip, cx.ink, &line, |_| look.ink);
                if response.clicked() {
                    picked = Some(pair.clone());
                }
            }
        });
        picked
    }
}
