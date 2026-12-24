//! The options bar of the Kerning tool.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Ui, vec2};

use super::super::Canvas;
use super::super::bar::{self, Pull};
use super::pairs::within;
use super::reading::{Reading, reads};
use super::{How, Kern, KernToolWords, locked, show, value};
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{Button, IconButton, Number, Text};

/// The widths of the fields for the pair and its value in the options bar.
const PAIR: f32 = 56.0;
const VALUE: f32 = 76.0;

/// Words over as many lines as they take.
pub(super) fn wrapped(ui: &mut Ui, text: &str, face: egui::FontId, colour: egui::Color32) {
    let galley = ui.painter().layout(text.to_string(), face, colour, ui.available_width().max(40.0));
    let rect = ui.allocate_space(vec2(ui.available_width(), galley.size().y)).1;
    ui.painter().galley(rect.min, galley, colour);
}

impl Kern {
    /// The options bar: the pair and its value, going to the next one, and kerning by itself.
    pub(super) fn row(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        for (sign, name, key, by) in
            [(Icon::ChevronUp, words.previous_pair.as_str(), "\u{2191}", -1), (Icon::Down, words.next_pair.as_str(), "\u{2193}", 1)]
        {
            if bar::icon(ui, IconButton::new(sign, name).key(key)) {
                self.next(by, canvas, cx);
            }
        }
        let target = self.target(canvas);
        let now = target.as_ref().map(|t| show(&t.view, &t.pair)).unwrap_or_default();
        let rect = bar::room(ui, PAIR);
        if let Some(text) = Text::new(words.pair.as_str(), Some(&now)).show(ui, rect) {
            match within(&Reading::of(&cx.view, text.trim())).first() {
                Some(pair) => self.go_to(pair, canvas, cx),
                None => cx.say(words.no_such_pair.as_str()),
            }
        }
        let fixed = target.as_ref().is_none_or(|t| reads(&t.view, &t.pair).is_none() || locked(&t.view).is_some());
        let value = target.as_ref().map(|t| value(&t.view, &t.pair));
        let turn = bar::number(ui, Number::new(words.kerning.as_str(), value).off(fixed), VALUE);
        if let Some(pull) = turn.and_then(|turn| bar::pull(ui, cx.slot.with("kern bar"), value.unwrap_or(0.0), turn)) {
            match pull {
                Pull::By(by) => self.move_by(by, How::Drag, canvas, cx, &words),
                Pull::End(by) => {
                    self.move_by(by, How::Drag, canvas, cx, &words);
                    self.finish(cx);
                }
                Pull::To(to) => self.enter(&to.to_string(), canvas, cx, &words),
                Pull::Back => self.cancel(cx),
            }
        }
        bar::line(ui);
        if bar::icon(ui, IconButton::new(Icon::KernGroup, words.behind.as_str()).on(self.behind)) {
            self.behind = !self.behind;
        }
        // The canvas writes the value at the held pair alone.
        let _ = bar::icon(ui, IconButton::new(Icon::Numbers, words.numbers.as_str()).on(false).off(true));
        bar::line(ui);
        if bar::button(ui, Button::new(words.kern_auto.as_str())) {
            cx.fire(CommandRef::new("dialog.autoKern"));
        }
        // The words a pair is offered in come from this list.
        if self.words.lists.picker(ui, cx)
            && let Some(pair) = self.asked.as_ref().filter(|asked| canvas.strip_id() == Some(asked.text)).map(|asked| asked.pair.clone())
        {
            // The pair in the strip stands in a word of that list at once.
            self.offer_pair(&pair, canvas, cx);
        }
    }
}
