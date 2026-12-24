//! The panes of Change: the ready changes at the left, the steps with their numbers and what they make at the right.

use std::sync::Arc;

use craft::ui::contract::Entry as Choice;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Id, Layout, Rect, ScrollArea, Ui, Vec2, pos2, vec2};
use serde_json::json;

use super::grid::told;
use super::recipe::{Make, Ready, Recipe, Small, ending_of};
use super::steps::{Kind, MAX_STEPS, Step, Way};
use super::{Change, ChangeWords, fill, number_of};
use crate::places::kit::{self, Icon, lay_line, number, say};
use crate::places::release::parts::note;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::weights::stem::Stems;
use crate::places::{PlaceCx, inset};

/// The width of a field for a number.
const FIELD: f32 = 72.0;
/// The height of a row with a field.
const ROW: f32 = 34.0;

/// A row with words at the left and a field for `text` at the right. Returns what was entered.
fn field(ui: &mut Ui, id: Id, words: &str, text: &str, placeholder: &str, wide: f32) -> Option<String> {
    let at = beside(ui, words, wide);
    kit::typed(ui, at, id, words, text, placeholder, false).entered
}

/// The room for a field `wide` points wide in a row with `words` at the left.
fn beside(ui: &mut Ui, words: &str, wide: f32) -> Rect {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(ROW))).1;
    let at = Rect::from_min_max(
        pos2(rect.right() - wide, rect.center().y - size::control() / 2.0),
        pos2(rect.right(), rect.center().y + size::control() / 2.0),
    );
    lay_line(ui, rect.left_center(), words, font(size::TEXT), look.text, at.left() - rect.left() - gap::S);
    at
}

/// [`field`] for a number.
fn numbered(ui: &mut Ui, id: Id, words: &str, value: f64) -> Option<f64> {
    let at = beside(ui, words, FIELD);
    kit::typed_number(ui, at, id, words, &number(value), "", false).entered.and_then(|text| number_of(&text))
}

/// A row with words at the left and a choice at the right.
fn picked<T: craft::behavior::Value>(ui: &mut Ui, words: &str, now: &T, choices: &[Choice<T>], wide: f32) -> Option<T> {
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(ROW))).1;
    let look = Look::of(ui);
    lay_line(ui, rect.left_center(), words, font(size::TEXT), look.text, rect.width() - wide);
    let at = Rect::from_min_max(pos2(rect.right() - wide, rect.top()), rect.max);
    kit::part(ui, at, words, Layout::left_to_right(Align::Center), |ui| kit::pick(ui, words, now, choices, wide))
}

impl Change {
    /// The left pane: the changes one begins from.
    pub(super) fn ready_list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<ChangeWords>();
        let mut take = None;
        let mut all = false;
        ScrollArea::vertical().id_salt("ready").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.add_space(gap::S);
            inset(ui, gap::S, |ui| {
                let mut row = |ui: &mut Ui, ready: Ready| {
                    if kit::row(ui, Some(ready.icon()), ready.title(&words), "", self.ready == ready).clicked() {
                        take = Some(ready);
                    }
                };
                row(ui, Ready::Own);
                for (title, list) in [(words.same_letters.as_str(), &Ready::SAME as &[Ready]), (words.new_letters.as_str(), &Ready::NEW as &[Ready])]
                {
                    ui.add_space(gap::M);
                    inset(ui, gap::S, |ui| Change::small_title(ui, title));
                    for ready in list {
                        row(ui, *ready);
                    }
                }
                ui.add_space(gap::L);
                all = kit::row(ui, Some(Icon::Dots), words.more.as_str(), "", false).clicked();
                ui.add_space(gap::S);
            });
        });
        if let Some(ready) = take.filter(|_| self.work.is_none()) {
            self.take_up(ready, cx);
        }
        if all {
            self.all_actions(cx);
        }
    }

    /// The right pane.
    pub(super) fn about(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<ChangeWords>();
        let look = Look::of(ui);
        ui.add_space(gap::M);
        inset(ui, gap::L, |ui| {
            let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
            say(ui, rect.left_center(), Align2::LEFT_CENTER, self.ready.title(&words), bold(size::TITLE), look.text);
        });
        if self.done.is_some() {
            self.result(ui, cx, &words);
        } else {
            let mut recipe = self.recipe.clone();
            cx.section(ui, "steps", words.steps.as_str(), None, false, |ui, cx| steps(ui, cx, &mut recipe, &words));
            cx.section(ui, "makes", words.makes.as_str(), None, false, |ui, cx| self.makes(ui, cx, &mut recipe, &words));
            // A run under way keeps the settings it began with.
            if recipe != self.recipe && self.work.is_none() {
                self.recipe = recipe.sound();
            }
        }
        self.one(ui, cx, &words);
    }

    /// What came of the change.
    fn result(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ChangeWords) {
        let Some(done) = &self.done else { return };
        let count = done.pairs.len().to_string();
        let made = self.recipe.makes_new();
        let (mut show, mut again) = (false, false);
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::S);
            let text = fill(if made { words.made.as_str() } else { words.changed.as_str() }, "count", &count);
            Change::small_title(ui, &text);
            note(ui, words.undo_note.as_str());
            ui.add_space(gap::M);
            show = kit::button(ui, words.show_them.as_str(), true, true).clicked();
            if !made {
                ui.add_space(gap::S);
                again = kit::button(ui, words.go_on.as_str(), true, true).clicked();
            }
        });
        if show {
            let names: Vec<&str> = done.pairs.iter().map(|p| &*p.to).collect();
            let title = self.ready.title(words);
            cx.go(crate::places::glyphs::DEF.id, json!({ "show": { "title": title, "names": names } }));
        }
        if again {
            self.done = None;
        }
    }

    /// Which letters come of it, and at which weights.
    fn makes(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, recipe: &mut Recipe, words: &ChangeWords) {
        let id = |name: &str| cx.slot.with(("change", name));
        let mut good = true;
        match &mut recipe.make {
            Make::SmallCaps { ending, height, symbols } => {
                good = own_ending(ui, id("ending"), ending, words);
                let text = height.map(number).unwrap_or_default();
                let wide = FIELD + 24.0;
                if let Some(text) = field(ui, id("height"), words.height.as_str(), &text, words.height_auto.as_str(), wide) {
                    *height = number_of(&text).filter(|v| *v > 0.0);
                }
                if kit::switch(ui, words.with_signs.as_str(), *symbols) {
                    *symbols = !*symbols;
                }
            }
            Make::Small { size, stems, sets } => {
                if let Some(v) = numbered(ui, id("small size"), words.small_size.as_str(), *size) {
                    *size = v;
                }
                if let Some(v) = numbered(ui, id("small stems"), words.small_stems.as_str(), *stems) {
                    *stems = v;
                }
                ui.add_space(gap::XS);
                note(ui, words.raised.as_str());
                let em = cx.view.em();
                for set in sets {
                    small(ui, id(&set.ending), set, em, words);
                }
            }
            make => {
                let new = matches!(make, Make::New { .. });
                let ways = [(false, words.makes_same.as_str(), ""), (true, words.makes_new.as_str(), "")];
                match kit::segments(ui, new, &ways) {
                    Some(true) => *make = Make::New { ending: ".alt".into() },
                    Some(false) => *make = Make::Same,
                    None => {}
                }
                if let Make::New { ending } = make {
                    ui.add_space(gap::XS);
                    good = own_ending(ui, id("ending"), ending, words);
                }
            }
        }
        if !good {
            cx.say(words.bad_ending.as_str());
        }
        if !recipe.makes_new() && cx.view.doc.font.masters.len() > 1 {
            let held = cx.view.weight().and_then(|w| w.nearest()).and_then(|id| cx.view.doc.font.masters.iter().find(|m| m.id == id));
            let name = held.map(|m| cx.view.doc.font.master_name(m).to_string()).unwrap_or_default();
            let choices =
                [Choice::new(false, words.every_weight.as_str().to_string()), Choice::new(true, fill(words.this_weight.as_str(), "weight", &name))];
            if let Some(one) = picked(ui, words.weights.as_str(), &recipe.one_weight, &choices, 140.0) {
                recipe.one_weight = one;
            }
        }
        let (there, locked, drawn) = self.listed.as_ref().map_or((0, 0, 0), |l| (l.pairs.there, l.pairs.locked, l.drawn));
        let again = recipe.again && matches!(recipe.make, Make::SmallCaps { .. } | Make::Small { .. });
        if there > 0 {
            ui.add_space(gap::S);
            note(ui, &fill(words.there.as_str(), "count", &there.to_string()));
        }
        // The engine draws these two kinds again in place; other copies stay as they are.
        if (there > 0 || again)
            && matches!(recipe.make, Make::SmallCaps { .. } | Make::Small { .. })
            && kit::switch(ui, words.draw_again.as_str(), again)
        {
            recipe.again = !again;
        }
        if drawn > 0 {
            ui.add_space(gap::S);
            note(ui, &fill(words.drawn.as_str(), "count", &drawn.to_string()));
        }
        if locked > 0 {
            ui.add_space(gap::S);
            note(ui, &fill(words.locked.as_str(), "count", &locked.to_string()));
        }
        if !self.out.is_empty() {
            ui.add_space(gap::S);
            note(ui, &fill(words.left_out.as_str(), "count", &self.out.len().to_string()));
            ui.add_space(gap::XS);
            if kit::button(ui, words.take_back.as_str(), false, true).clicked() {
                self.out.clear();
            }
        }
    }

    /// The letter one holds: what is wrong with it, its width and its stem before and after.
    fn one(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ChangeWords) {
        let Some(pair) = self.held_pair() else { return };
        let look = Look::of(ui);
        let mut turn = false;
        let mut open = false;
        cx.section(ui, "letter", &pair.to, None, true, |ui, cx| {
            if let Some(fault) = self.fault(&pair.to) {
                let text = told(fault, words);
                let galley = ui.painter().layout(text, font(size::SMALL), look.bad, ui.available_width());
                let rect = ui.allocate_space(galley.size()).1;
                ui.painter().galley(rect.min, galley, look.bad);
                ui.add_space(gap::S);
            }
            let old = cx.view.get(&pair.from);
            let new = self.looks.of(&pair.to).filter(|_| self.done.is_none() && !self.recipe.idle());
            let stems = Stems::default();
            let em = cx.view.em();
            let rows = [
                (words.wide.as_str(), Some(old.width), new.map(|s| s.drawn.width)),
                (words.thick.as_str(), stems.of(&old, em), new.and_then(|s| stems.of(&s.drawn, em))),
            ];
            for (title, before, after) in rows {
                let Some(before) = before else { continue };
                let text = match after {
                    Some(after) => format!("{} \u{2192} {}", number(before.round()), number(after.round())),
                    None => number(before.round()),
                };
                let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
                say(ui, rect.left_center(), Align2::LEFT_CENTER, title, font(size::TEXT), look.quiet);
                say(ui, rect.right_center(), Align2::RIGHT_CENTER, &text, font(size::TEXT), look.text);
            }
            ui.add_space(gap::S);
            if self.done.is_none() {
                let title = if self.out.contains(&pair.to) { words.take_in.as_str() } else { words.leave_out.as_str() };
                turn = kit::button(ui, title, true, self.work.is_none()).clicked();
                ui.add_space(gap::S);
            }
            open = kit::button(ui, words.in_draw.as_str(), true, true).clicked();
        });
        if turn {
            self.leave_out(&Arc::clone(&pair.to));
        }
        if open {
            self.open_in_draw(cx);
        }
    }
}

/// The steps one after the other, each with its numbers, and adding one.
fn steps(ui: &mut Ui, cx: &mut PlaceCx<'_>, recipe: &mut Recipe, words: &ChangeWords) {
    let look = Look::of(ui);
    if recipe.steps.is_empty() && recipe.make == Make::Same {
        note(ui, words.no_steps.as_str());
        ui.add_space(gap::S);
    }
    let mut gone = None;
    for (i, step) in recipe.steps.iter_mut().enumerate() {
        ui.push_id(("step", i), |ui| {
            let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
            say(ui, rect.left_center(), Align2::LEFT_CENTER, step.kind.title(words), bold(size::TEXT), look.text);
            let close = Rect::from_min_max(pos2(rect.right() - size::icon_button(), rect.top()), rect.max);
            let pressed = kit::part(ui, close, "remove", Layout::left_to_right(Align::Center), |ui| {
                kit::icon_button(ui, Icon::Close, words.remove_step.as_str(), "", None, true).clicked()
            });
            if pressed {
                gone = Some(i);
            }
            let id = |name: &str| cx.slot.with(("change step", i, name));
            let (first, second) = step.kind.numbers(words);
            if let Some(v) = numbered(ui, id("a"), first, step.a) {
                step.a = v;
            }
            if let Some(v) = second.and_then(|second| numbered(ui, id("b"), second, step.b)) {
                step.b = v;
            }
            let ways = step.kind.ways();
            if !ways.is_empty() {
                let title = if step.kind == Kind::Thickness { words.counted.as_str() } else { words.stems.as_str() };
                let choices: Vec<Choice<Way>> = ways.iter().map(|w| Choice::new(*w, w.title(words).to_string())).collect();
                if let Some(way) = picked(ui, title, &step.way, &choices, 150.0) {
                    step.way = way;
                }
            }
        });
        ui.add_space(gap::S);
    }
    if let Some(i) = gone
        && i < recipe.steps.len()
    {
        recipe.steps.remove(i);
    }
    if recipe.steps.len() < MAX_STEPS {
        let choices: Vec<Choice<Option<Kind>>> = std::iter::once(Choice::new(None, words.add_step.as_str().to_string()))
            .chain(Kind::ALL.into_iter().map(|k| Choice::new(Some(k), k.title(words).to_string())))
            .collect();
        if let Some(Some(kind)) = kit::pick(ui, words.add_step.as_str(), &None, &choices, ui.available_width()) {
            recipe.steps.push(Step::neutral(kind, cx.view.get(&cx.focus.glyph).width));
        }
    }
}

/// The field for a name ending. `false` when what was entered cannot be one; the ending stays then.
fn own_ending(ui: &mut Ui, id: Id, ending: &mut String, words: &ChangeWords) -> bool {
    let Some(text) = field(ui, id, words.ending.as_str(), ending, ".alt", FIELD + 24.0) else { return true };
    let Some(good) = ending_of(&text) else { return false };
    *ending = good;
    true
}

/// One set of small letters: whether it is made, its ending, and how far it is raised, in units of the font.
fn small(ui: &mut Ui, id: Id, set: &mut Small, em: f64, words: &ChangeWords) {
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(ROW))).1;
    let at = Rect::from_min_max(
        pos2(rect.right() - FIELD, rect.center().y - size::control() / 2.0),
        pos2(rect.right(), rect.center().y + size::control() / 2.0),
    );
    let left = Rect::from_min_max(rect.min, pos2(at.left() - gap::S, rect.bottom()));
    let turned = kit::part(ui, left, ("small", &set.ending), Layout::top_down(Align::Min), |ui| kit::switch(ui, &set.ending, set.on));
    if turned {
        set.on = !set.on;
    }
    let name = format!("{} {}", words.raised.as_str(), set.ending);
    let units = (set.up * em / 1000.0).round();
    if let Some(v) = kit::typed_number(ui, at, id, &name, &number(units), "", false).entered.and_then(|t| number_of(&t)) {
        set.up = v * 1000.0 / em;
    }
}
