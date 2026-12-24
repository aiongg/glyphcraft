//! The options row, and the held pair in the panel Properties: its value, how many letters it kerns, and the letters of
//! both groups.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Ui, pos2, vec2};

use super::super::Canvas;
use super::{Kern, KernToolWords, Target, call, fill, show, signed, value};
use crate::places::kern::reading::{reads, to_left};
use crate::places::kern::values::{self, Pair};
use crate::places::kit::{self, Chip, say};
use crate::places::shared::line::Side;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// Most letters shown of a group, and their size.
const SHOWN: usize = 80;
const LETTER: f32 = 26.0;

/// Words over as many lines as they take.
pub(super) fn wrapped(ui: &mut Ui, text: &str, face: egui::FontId, colour: egui::Color32) {
    let galley = ui.painter().layout(text.to_string(), face, colour, ui.available_width().max(40.0));
    let rect = ui.allocate_space(vec2(ui.available_width(), galley.size().y)).1;
    ui.painter().galley(rect.min, galley, colour);
}

impl Kern {
    /// Value, closer, wider and only this letter: what one needs with every panel closed.
    pub(super) fn row(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        let look = Look::of(ui);
        let Some(t) = self.target(canvas).filter(|t| reads(&t.view, &t.pair).is_some()) else {
            let galley = kit::lay(ui.painter(), words.pick_gap.as_str(), font(size::SMALL), look.quiet);
            let rect = ui.allocate_space(vec2(galley.size().x, 28.0)).1;
            ui.painter().galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, look.quiet);
            return;
        };
        ui.spacing_mut().item_spacing.x = gap::XS;
        let name = kit::lay(ui.painter(), &show(&t.view, &t.pair), bold(size::TEXT), look.text);
        let rect = ui.allocate_space(vec2(name.size().x + gap::S, 28.0)).1;
        ui.painter().galley(pos2(rect.left(), rect.center().y - name.size().y / 2.0), name, look.text);
        self.value_and_steps(ui, canvas, cx, &t, "row", &words);
        for side in sides(&t) {
            self.only_button(ui, canvas, cx, &t, side, &words);
        }
        let (a, b) = self.counts(&t);
        if a * b > 1 {
            let text = fill(&fill(words.count.as_str(), "first", &a.to_string()), "second", &b.to_string());
            let galley = kit::lay(ui.painter(), &text, font(size::SMALL), look.quiet);
            let rect = ui.allocate_space(vec2(galley.size().x + gap::S, 28.0)).1;
            ui.painter().galley(pos2(rect.left() + gap::S, rect.center().y - galley.size().y / 2.0), galley, look.quiet);
        }
    }

    /// How many letters on each side the held value goes to, the side read first first.
    fn counts(&self, t: &Target) -> (usize, usize) {
        let own = self.alone(&t.view, &t.pair);
        let count = |side: Side| if own.has(side) { 1 } else { values::members(&t.view, &t.pair, side).len() };
        let [first, second] = sides(t);
        (count(first), count(second))
    }

    fn value_and_steps(&mut self, ui: &mut Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>, t: &Target, at: &'static str, words: &KernToolWords) {
        let text = signed(value(&t.view, &t.pair));
        let rect = ui.allocate_space(vec2(64.0, 28.0)).1;
        let id = cx.slot.with(("kern value", at, &t.pair));
        let typed = kit::typed(ui, rect, id, words.value.as_str(), &text, "", false);
        if let Some(text) = typed.entered {
            self.enter(&text, canvas, cx, words);
        }
        let step = super::STEPS.first().copied().unwrap_or(5.0);
        if kit::button(ui, words.closer.as_str(), false, true).clicked() {
            self.nudge(-step, canvas, cx, words);
        }
        if kit::button(ui, words.wider.as_str(), false, true).clicked() {
            self.nudge(step, canvas, cx, words);
        }
    }

    /// "Only this A" of a letter that is in a group, and the way back from it.
    fn only_button(&mut self, ui: &mut Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>, t: &Target, side: Side, words: &KernToolWords) {
        if t.view.doc.kerning.as_ref().and_then(|index| values::group(index, &t.pair, side)).is_none() {
            return;
        }
        let letter = call(&t.view, values::letter(&t.pair, side));
        let stored = values::alone(&t.view, &t.pair).has(side);
        let text = fill(if stored { words.back.as_str() } else { words.only.as_str() }, "letter", &letter);
        // Chosen and not yet written: the same button takes the choice back.
        let text = if !stored && self.only.has(side) { format!("{text}  ✓") } else { text };
        let pressed = ui.push_id(("only", side == Side::Left), |ui| kit::button(ui, &text, false, true).clicked()).inner;
        if pressed {
            self.toggle_only(side, canvas, cx, words);
        }
    }

    pub(super) fn pane(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        let look = Look::of(ui);
        let mut other: Option<Pair> = None;
        inset(ui, gap::M, |ui| {
            ui.add_space(gap::M);
            let Some(t) = self.target(canvas) else {
                wrapped(ui, words.pick_gap.as_str(), font(size::SMALL), look.quiet);
                return;
            };
            if reads(&t.view, &t.pair).is_none() {
                wrapped(ui, words.turns.as_str(), font(size::SMALL), look.quiet);
                return;
            }
            let weight = t.view.weight().map(|w| w.name.clone()).unwrap_or_default();
            wrapped(ui, &format!("{} · {weight}", show(&t.view, &t.pair)), bold(size::TITLE), look.text);
            ui.add_space(gap::S);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap::XS, gap::XS);
                self.value_and_steps(ui, canvas, cx, &t, "pane", &words);
            });
            let laid = std::rc::Rc::clone(&canvas.laid);
            if let Some(line) = laid.lines.get(t.line) {
                if canvas.unkerned(line) {
                    ui.add_space(gap::S);
                    wrapped(ui, words.off.as_str(), font(size::SMALL), look.warn);
                } else if let Some(more) = line.gaps.get(t.gap).and_then(|g| canvas.by_code(line, g)) {
                    ui.add_space(gap::S);
                    wrapped(ui, &fill(words.by_code.as_str(), "units", &signed(more)), font(size::SMALL), look.warn);
                }
            }
            let order = sides(&t);
            let (a, b) = self.counts(&t);
            let sentence = if a * b == 1 {
                words.only_pair.as_str().to_string()
            } else {
                fill(&fill(words.at_once.as_str(), "first", &a.to_string()), "second", &b.to_string())
            };
            ui.add_space(gap::M);
            wrapped(ui, &sentence, bold(size::TEXT), look.text);
            ui.add_space(gap::S);
            for (i, side) in order.into_iter().enumerate() {
                if i == 1 {
                    ui.add_space(gap::M);
                    wrapped(ui, words.with.as_str(), font(size::SMALL), look.quiet);
                    ui.add_space(gap::XS);
                }
                if let Some(picked) = self.group_of_pair(ui, canvas, cx, &t, side, &words) {
                    other = Some(picked);
                }
            }
            ui.add_space(gap::L);
            if kit::button(ui, words.all_groups.as_str(), true, true).clicked() {
                self.finish(cx);
                self.page.open = true;
            }
            ui.add_space(gap::M);
        });
        if let Some(pair) = other {
            self.go_to(&pair, canvas, cx);
        }
    }

    /// The letters of one group of the pair, those with a value of their own marked with it, with the ways to change it.
    /// Returns the pair with a letter that was pressed.
    fn group_of_pair(
        &mut self,
        ui: &mut Ui,
        canvas: &Canvas,
        cx: &mut PlaceCx<'_>,
        t: &Target,
        side: Side,
        words: &KernToolWords,
    ) -> Option<Pair> {
        let look = Look::of(ui);
        let letter = Arc::clone(values::letter(&t.pair, side));
        let members = values::members(&t.view, &t.pair, side);
        let pair_with = |name: &Arc<str>| {
            if side == Side::Left { (Arc::clone(name), Arc::clone(&t.pair.1)) } else { (Arc::clone(&t.pair.0), Arc::clone(name)) }
        };
        let chips: Vec<Chip> = members
            .iter()
            .take(SHOWN)
            .map(|name| {
                let pair = pair_with(name);
                let own = values::alone(&t.view, &pair).has(side);
                let under = if own { signed(value(&t.view, &pair)) } else { String::new() };
                Chip { name: Arc::clone(name), under, held: *name == letter, loose: own, off: own, ..Chip::default() }
            })
            .collect();
        let more = members.len().saturating_sub(SHOWN);
        let key = if side == Side::Left { "kern left group" } else { "kern right group" };
        let picked = kit::chips(ui, key, &t.view, cx.ink, &chips, LETTER, |ui| {
            if more > 0 {
                let rect = ui.allocate_space(vec2(44.0, LETTER + 2.0)).1;
                say(ui, pos2(rect.left() + gap::XS, rect.center().y), Align2::LEFT_CENTER, &format!("+{more}"), font(size::CAPTION), look.quiet);
            }
        });
        ui.add_space(gap::XS);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap::XS, gap::XS);
            self.only_button(ui, canvas, cx, t, side, words);
        });
        ui.add_space(gap::XS);
        let editing = self.editing.as_ref().is_some_and(|e| e.side == side);
        if editing {
            self.change_group(ui, cx, t, side, picked, words);
            return None;
        }
        if ui.push_id(("change", key), |ui| kit::button(ui, words.change_group.as_str(), true, true).clicked()).inner {
            self.finish(cx);
            self.editing = Some(super::members::Editing::new(side));
        }
        picked.filter(|n| *n != letter).map(|n| pair_with(&n))
    }
}

/// The sides of the pair, the letter read first first.
fn sides(t: &Target) -> [Side; 2] {
    if to_left(&t.view, &t.pair) { [Side::Right, Side::Left] } else { [Side::Left, Side::Right] }
}
