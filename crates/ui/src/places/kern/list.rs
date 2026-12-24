//! The left pane of Kern: a field to type a pair, which pairs, how many are looked at, and the pairs as letters.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::{Entry as Choice, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusTarget};
use egui::{Align, Align2, Key, Layout, Rect, Ui, pos2, vec2};

use super::pairs::{Sort, Which, place, scripts};
use super::reading::{Reading, Script};
use super::seen::State;
use super::values::Pair;
use super::{Kern, KernWords, Mode, Progress, fill, show, signed, value};
use crate::places::kit::{self, Icon, press_on, say};
use crate::places::shared::cell;
use crate::places::shared::line::{Line, Stage};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// The height of a row, and the size of its letters.
const ROW: f32 = 42.0;
const LETTERS: f32 = 32.0;

/// What the menu beside the progress does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Sort(Sort),
    FirstValues,
    Auto,
    Distance,
    Remove,
}

impl Kern {
    pub(super) fn queue(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernWords>();
        let look = Look::of(ui);
        self.field(ui, cx, &words);
        inset(ui, gap::S, |ui| {
            let of = |script: Script| {
                let text = if script == Script::Hebrew { &words.common_hebrew } else { &words.common_arabic };
                Choice::new(Which::Of(script), text.as_str().to_string())
            };
            let scripts = scripts(&cx.view.doc);
            if let Which::Of(script) = self.pairs.which
                && !scripts.contains(&script)
            {
                self.pairs.which = Which::Common;
            }
            let mut choices = vec![Choice::new(Which::Common, words.common.as_str().to_string())];
            choices.extend(scripts.into_iter().map(of));
            choices.push(Choice::new(Which::All, words.all.as_str().to_string()));
            if let Some(which) = kit::pick(ui, words.which.as_str(), &self.pairs.which, &choices, ui.available_width()) {
                self.pairs.which = which;
                self.pairs.find.clear();
                self.first(cx);
            }
        });
        let list = self.list(cx);
        self.progress(ui, cx, &list, &words);
        ui.add_space(6.0);
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), look.rule());
        ui.add_space(1.0);
        if list.is_empty() {
            inset(ui, gap::L, |ui| {
                ui.add_space(gap::M);
                for (text, face, colour) in [(&words.no_pairs, bold(size::TEXT), look.text), (&words.no_pairs_text, font(size::SMALL), look.quiet)] {
                    let galley = ui.painter().layout(text.as_str().to_string(), face, colour, ui.available_width());
                    let rect = ui.allocate_space(vec2(ui.available_width(), galley.size().y + gap::XS)).1;
                    ui.painter().galley(rect.min, galley, colour);
                }
            });
            return;
        }
        if let Some(pair) = self.rows(ui, cx, &list) {
            self.mode = Mode::Pairs;
            if let Some(left) = self.pair.clone().filter(|p| *p != pair) {
                self.finish(cx);
                self.seen.mark(&cx.view, &left);
            }
            self.hold(pair, cx);
            self.reveal = false;
        }
    }

    /// Typing shows the first pair at once. Enter leaves the field: two letters are done, more stay as the list.
    fn field(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &KernWords) {
        let top = ui.cursor().min;
        let width = ui.available_width();
        let rect = Rect::from_min_size(top + vec2(gap::M, gap::M), vec2(width - 2.0 * gap::M, 30.0));
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let before = self.pairs.find.clone();
        let ask = self.ask_find;
        let typed = kit::find(ui, rect, cx.slot.with("kern find"), words.find.as_str(), &mut self.pairs.find, ask);
        ui.allocate_space(vec2(width, gap::M + 30.0 + gap::S));
        let had = std::mem::replace(&mut self.finding, typed.has_focus);
        if typed.has_focus {
            self.ask_find = false;
        }
        let letters = cx.view.doc.letters(&self.pairs.find);
        if before != self.pairs.find
            && let Some(pair) = Reading::of(&cx.view, &self.pairs.find).pair(0)
        {
            self.mode = Mode::Pairs;
            self.sheet = false;
            self.hold(pair, cx);
        }
        if enter && (had || typed.has_focus) {
            match letters.len() {
                1 => self.first(cx),
                2 => self.pairs.find.clear(),
                _ => {}
            }
            self.reveal = true;
            let _ = focus::request(ui.ctx(), FocusTarget::Id(cx.slot.with("canvas")));
        }
    }

    /// Holds the first pair of the list.
    fn first(&mut self, cx: &mut PlaceCx<'_>) {
        self.mode = Mode::Pairs;
        if let Some(pair) = self.list(cx).first().cloned() {
            self.hold(pair, cx);
        }
        self.reveal = true;
    }

    /// How many of the list are looked at, as a line and in words, with the menu of the list.
    fn progress(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, list: &Rc<Vec<Pair>>, words: &KernWords) {
        let look = Look::of(ui);
        let seen = self.looked_at(cx, list);
        let row = ui.allocate_space(vec2(ui.available_width(), size::line(26.0))).1;
        let button = Rect::from_min_max(pos2(row.right() - gap::S - size::icon_button(), row.top()), pos2(row.right() - gap::S, row.bottom()));
        let track = Rect::from_x_y_ranges(row.left() + gap::L + 4.0..=button.left() - gap::S, row.center().y - 1.5..=row.center().y + 1.5);
        ui.painter().rect_filled(track, 1.5, look.track);
        if !list.is_empty() && seen > 0 {
            let part = seen as f32 / list.len() as f32;
            ui.painter().rect_filled(Rect::from_min_size(track.min, vec2(track.width() * part, track.height())), 1.5, look.hold);
        }
        let mut act = None;
        kit::part(ui, button, "kern more", Layout::left_to_right(Align::Center), |ui| {
            let response = kit::icon_button(ui, Icon::Dots, words.more.as_str(), "", None, true);
            let now = self.pairs.sort;
            let sort = |sort: Sort, text: &str| {
                let text = if sort == now { format!("{text}  \u{2022}") } else { text.to_string() };
                Choice::new(Act::Sort(sort), text)
            };
            let choices = vec![
                sort(Sort::List, words.sort_list.as_str()),
                sort(Sort::Unseen, words.sort_unseen.as_str()),
                sort(Sort::Tight, words.sort_tight.as_str()),
                sort(Sort::Uneven, words.sort_uneven.as_str()),
                Choice::separator(),
                Choice::new(Act::FirstValues, words.first_values.as_str().to_string()),
                Choice::separator(),
                Choice::new(Act::Auto, words.auto.as_str().to_string()),
                Choice::new(Act::Distance, words.distance.as_str().to_string()),
                Choice::new(Act::Remove, words.remove.as_str().to_string()),
            ];
            act = kit::picked(Menu::new(words.more.as_str().to_string()).opened_by(&response, Trigger::Click).pick(ui, &choices).picked, ui);
        });
        let text = fill(&fill(words.looked.as_str(), "seen", &seen.to_string()), "count", &list.len().to_string());
        let line = ui.allocate_space(vec2(ui.available_width(), 16.0)).1;
        say(ui, pos2(line.left() + gap::L, line.center().y), Align2::LEFT_CENTER, &text, font(size::SMALL), look.quiet);
        match act {
            Some(Act::Sort(sort)) => {
                self.pairs.sort = sort;
                self.first(cx);
            }
            Some(Act::FirstValues) => self.first_values(cx, words),
            Some(Act::Auto) => cx.fire(CommandRef::new("kerning.autoKern")),
            Some(Act::Distance) => cx.fire(CommandRef::new("kerning.kernToDistance")),
            Some(Act::Remove) => cx.fire(CommandRef::new("kerning.removePairsByRule")),
            None => {}
        }
    }

    /// Counted once per change of the list, the marks and the kerning, and not while a value moves.
    fn looked_at(&mut self, cx: &PlaceCx<'_>, list: &Rc<Vec<Pair>>) -> usize {
        let kerning = cx.view.doc.kerning.as_ref().map_or(0, |index| Arc::as_ptr(index) as usize);
        let seen = self.seen.version();
        if let Some(p) = &self.progress
            && Rc::ptr_eq(&p.list, list)
            && p.seen == seen
            && (p.kerning == kerning || self.change.is_some())
        {
            return p.count;
        }
        let count = list.iter().filter(|p| self.seen.state(&cx.view, p) == State::Seen).count();
        self.progress = Some(Progress { list: Rc::clone(list), seen, kerning, count });
        count
    }

    /// The pairs with their values; returns the one that was pressed.
    fn rows(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, list: &[Pair]) -> Option<Pair> {
        let look = Look::of(ui);
        let held = self.pair.clone();
        let at = held.as_ref().and_then(|p| place(list, p));
        let target = at.filter(|_| std::mem::take(&mut self.reveal));
        let scale = LETTERS / cx.view.em() as f32;
        let mut picked = None;
        egui::ScrollArea::vertical().id_salt("pairs").auto_shrink([false, false]).show_viewport(ui, |ui, shown| {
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
                let rect = Rect::from_min_size(origin + vec2(gap::S, gap::S + i as f32 * ROW), vec2(width - 2.0 * gap::S, ROW));
                let on = at == Some(i);
                let text = signed(value(&cx.view, pair));
                let name = format!("{} {text}", show(&cx.view, pair));
                let response = press_on(ui, rect, ui.scope_id().with(("pair", i)), &name, true, on);
                if on || response.hovered() {
                    ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
                }
                let (face, colour) = if on { (bold(size::TEXT), look.hold) } else { (font(size::TEXT), look.quiet) };
                let end = say(ui, pos2(rect.right() - 11.0, rect.center().y), Align2::RIGHT_CENTER, &text, face, colour);
                let dot = match self.seen.state(&cx.view, pair) {
                    State::New => None,
                    State::Seen => Some(look.dot),
                    State::Changed => Some(look.unsaved),
                };
                if let Some(dot) = dot {
                    ui.painter().circle_filled(pos2(end.left() - 9.0, rect.center().y), 2.5, dot);
                }
                let line = Line::of(&cx.view, &[&pair.0, &pair.1]);
                let room = Rect::from_min_max(rect.min, pos2(end.left() - gap::L, rect.bottom()));
                let clip = ui.painter().with_clip_rect(room.intersect(ui.clip_rect()));
                let stage = Stage { origin: pos2(rect.left() + gap::M, rect.top() + 28.0), scale };
                cell::line(&clip, look, &cx.view, cx.ink, &line, stage, look.ink);
                if response.clicked() {
                    picked = Some(pair.clone());
                }
            }
        });
        picked
    }
}
