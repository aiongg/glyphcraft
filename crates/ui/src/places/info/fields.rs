//! What the pages of Font Info are made of: the parts of the kit with the key of a field, so that a search leads to it and
//! a refusal stands under it.

use std::collections::VecDeque;

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::focus;
use craft::ui::text::TextField;
use egui::{Align, Color32, Layout, Rect, Response, Ui, vec2};
use serde_json::Value;

use crate::app::plain_text;
use crate::places::kit;
use crate::places::kit::panel::{self, Button, Choice, List, Number, Text, Turn, follow};
use crate::places::tokens::{Look, font, part};
use crate::places::{Ask, PlaceCx};

/// Most characters a field over several lines takes.
const LIMIT: usize = 20_000;
/// The height of a line in such a field.
const LINE: f32 = 18.0;
/// How long the field one was led to stays marked, in seconds.
const LIT: f64 = 1.6;

/// What the commands of fields are called ([`crate::places::Place::answer`]).
pub const FIELD: &str = "field";

/// What the fields remember: the one to go to, and what was refused. A page runs its commands through [`Fields::run`], and
/// the window hands the answers with the tag [`FIELD`] to [`Fields::answer`].
#[derive(Default)]
pub struct Fields {
    seek: Option<String>,
    lit: Option<(String, f64)>,
    /// The fields whose commands are on their way, in the order they were given.
    asked: VecDeque<String>,
    /// The field that was refused last, and why.
    fault: Option<(String, String)>,
}

impl Fields {
    /// Runs a command for the field `key`, as one undo step. A refusal shows at the field.
    pub fn run(&mut self, cx: &mut PlaceCx<'_>, key: &str, command: &str, params: Value) {
        self.fault = None;
        self.asked.push_back(key.to_string());
        cx.ask(FIELD, command, params);
    }

    /// Carries out `turn` for the field `key` as one undo step, which a drag calls `label`: `command` states the whole change
    /// for a value.
    pub fn turn<T>(&mut self, cx: &mut PlaceCx<'_>, key: &str, label: &str, turn: Turn<T>, command: impl Fn(T) -> CommandRef) {
        match turn {
            Turn::Put(to) => {
                let command = command(to);
                self.run(cx, key, &command.id, command.params);
            }
            turn => {
                self.fault = None;
                follow(cx, label, turn, command);
            }
        }
    }

    /// What was typed into the field `key` cannot be taken, for the reason `why`.
    pub fn refuse(&mut self, key: &str, why: &str) {
        self.fault = Some((key.to_string(), why.to_string()));
    }

    pub fn is_refused(&self, key: &str) -> bool {
        self.fault.as_ref().is_some_and(|(of, _)| of == key)
    }

    /// The answer to the oldest command under way.
    pub fn answer(&mut self, out: &Result<Value, String>) {
        let key = self.asked.pop_front();
        if let (Some(key), Err(why)) = (key, out) {
            self.fault = Some((key, plain_text::message(why).to_string()));
        }
    }

    /// Scrolls to the field `key` in the next pass that shows it, and gives it the keyboard where it takes any.
    pub fn seek(&mut self, key: &str) {
        self.seek = Some(key.to_string());
        self.lit = None;
    }

    /// The field to go to, while no pass has shown it.
    pub fn sought(&self) -> Option<&str> {
        self.seek.as_deref()
    }

    /// Unfolds the section `id` while the way leads to one of `keys`, the fields in it.
    pub fn unfold(&self, cx: &mut PlaceCx<'_>, id: &'static str, keys: &[&str]) {
        if self.sought().is_some_and(|key| keys.contains(&key)) && (cx.folded)(id) {
            cx.asks.push(Ask::Fold { section: id, folded: false });
        }
    }

    /// Call it with the place `rect` of the field `key`, before the field is drawn. `true` while the field is to take the
    /// keyboard: call [`Fields::found`] once it has it, or at once for one that takes none.
    pub fn reach(&mut self, ui: &Ui, key: &str, rect: Rect) -> bool {
        let now = ui.input(|i| i.time);
        let mut sought = self.sought() == Some(key);
        if sought {
            let until = self.lit.as_ref().filter(|(lit, _)| lit == key).map(|(_, until)| *until);
            if until.is_some_and(|until| until <= now) {
                // Nothing took the keyboard: the page is the hand's again.
                self.seek = None;
                sought = false;
            } else {
                ui.scroll_to_rect_animation(rect, Some(Align::Center), egui::style::ScrollAnimation::none());
                self.lit = Some((key.to_string(), until.unwrap_or(now + LIT)));
                ui.ctx().request_repaint();
            }
        }
        if let Some((_, until)) = self.lit.as_ref().filter(|(lit, until)| lit == key && *until > now) {
            ui.painter().rect_filled(rect.expand(part::XS), Look::of(ui).radius, Look::of(ui).soft);
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.02)));
        }
        sought
    }

    pub fn found(&mut self) {
        self.seek = None;
    }

    /// Shows a field of the kit in `rect`, and moves the keyboard into it when the way leads there.
    fn taking<R>(&mut self, ui: &mut Ui, key: &str, rect: Rect, show: impl FnOnce(&mut Ui) -> R) -> R {
        let take = self.reach(ui, key, rect);
        let ctx = ui.ctx().clone();
        let (out, stops) = focus::stops_in(&ctx, || show(ui));
        if take {
            if stops.focused {
                self.found();
            } else if let Some(first) = stops.first {
                focus::request(&ctx, first);
            }
        }
        out
    }

    /// Writes under the field `key` why it was refused.
    pub fn fault(&self, ui: &mut Ui, key: &str) {
        if let Some((_, why)) = self.fault.as_ref().filter(|(of, _)| of == key) {
            lines(ui, why, Look::of(ui).bad);
        }
    }

    /// `text` in `rect`. Gives what was entered.
    pub fn text(&mut self, ui: &mut Ui, key: &str, text: Text<'_>, rect: Rect) -> Option<String> {
        let bad = self.is_refused(key);
        self.taking(ui, key, rect, |ui| if bad { text.bad(true).show(ui, rect) } else { text.show(ui, rect) })
    }

    /// A row with `words` and a field for text.
    pub fn text_row(&mut self, ui: &mut Ui, key: &str, words: &str, field: Text<'_>) -> Option<String> {
        let rect = panel::row(ui, words);
        let entered = self.text(ui, key, field, rect);
        self.fault(ui, key);
        entered
    }

    /// A row with `words` and a field for text over `rows` lines, called `name`, entered by leaving it.
    pub fn long_row(&mut self, ui: &mut Ui, key: &str, (words, name): (&str, &str), text: &str, rows: usize) -> Option<String> {
        let first = panel::row(ui, words);
        let high = rows as f32 * LINE + part::M;
        ui.allocate_space(vec2(ui.available_width(), (high - first.height() - ui.spacing().item_spacing.y).max(0.0)));
        let rect = Rect::from_min_size(first.min, vec2(first.width(), high));
        let entered = self.taking(ui, key, rect, |ui| {
            kit::part(ui, rect, ("long", key), Layout::left_to_right(Align::Min), |ui| {
                let field = TextField::new(name.to_string(), Bind::given(text.to_string())).limit(LIMIT).lines(rows);
                let out = field.id_salt(("long", key)).sizing(Sizing::FillWidth).show(ui);
                out.events.committed().filter(|entered| *entered != text).cloned()
            })
        });
        self.fault(ui, key);
        entered
    }

    /// `number` in `rect`. What is no number is refused with the words `wrong`.
    pub fn number(&mut self, ui: &mut Ui, key: &str, number: Number<'_>, rect: Rect, wrong: &str) -> Option<Turn<f64>> {
        let number = number.bad(self.is_refused(key));
        let (turn, other) = self.taking(ui, key, rect, |ui| number.show_text(ui, rect));
        if other.is_some() {
            self.refuse(key, wrong);
        }
        turn
    }

    /// A row with `words` and a list called `name`. Gives the value that was picked.
    pub fn list_row<T: Clone + PartialEq>(
        &mut self,
        ui: &mut Ui,
        key: &str,
        (words, name): (&str, &str),
        now: Option<&T>,
        choices: &[Choice<T>],
    ) -> Option<T> {
        let rect = panel::row(ui, words);
        if self.reach(ui, key, rect) {
            self.found();
        }
        let picked = List::new(name, now, choices).bad(self.is_refused(key)).show(ui, rect);
        self.fault(ui, key);
        picked
    }

    /// A row that turns something on or off. Gives what it is to be.
    pub fn switch(&mut self, ui: &mut Ui, key: &str, name: &str, on: bool) -> Option<bool> {
        let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), part::field()));
        if self.reach(ui, key, rect) {
            self.found();
        }
        let to = panel::switch(ui, name, Some(on), false);
        self.fault(ui, key);
        to
    }
}

/// Words over as many lines as they need: what is wrong with the fields above them.
pub fn lines(ui: &mut Ui, words: &str, colour: Color32) {
    let galley = ui.painter().layout(words.to_string(), font(part::TEXT), colour, ui.available_width());
    let rect = ui.allocate_space(galley.size()).1;
    ui.painter().galley(rect.min, galley, colour);
}

/// A button as wide as its words, on a row of its own.
pub fn button(ui: &mut Ui, button: Button<'_>) -> Response {
    let row = panel::one(ui);
    let rect = Rect::from_min_size(row.min, vec2(button.width(ui).min(row.width()), row.height()));
    button.show(ui, rect)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::Fields;

    /// Commands answer in the order they were given, and a refusal stays with its field.
    #[test]
    fn a_refusal_stays_at_its_field() {
        let mut fields = Fields::default();
        fields.asked.extend(["date".to_string(), "vendorID".to_string()]);
        fields.answer(&Err("font.info.set: no date".to_string()));
        fields.answer(&Ok(json!({})));
        assert_eq!(fields.fault, Some(("date".to_string(), "no date".to_string())));
        fields.answer(&Err("nobody asked".to_string()));
        assert_eq!(fields.fault.map(|(key, _)| key).as_deref(), Some("date"));
    }
}
