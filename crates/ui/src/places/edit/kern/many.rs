//! What is done to the chosen pairs of the list: the arrows and a typed value for all of them, copy, paste and delete.
//! Everything goes to the weight one holds, but for Delete in all weights.

use std::rc::Rc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Key, Ui};
use glyphcraft_spacing::kerning::Direction;
use serde_json::{Value, json};

use super::super::Canvas;
use super::super::tool::Tool;
use super::pairs::Which;
use super::reading;
use super::values::{self, Held, Pair};
use super::{Kern, KernToolWords, fill, locked, step_name, tell_between, typed_by};
use crate::app::plain_text;
use crate::places::edit::frame::panels::PAIRS;
use crate::places::shared::store::{View, WeightKey};
use crate::places::{PlaceCx, Press};

/// A run of arrow presses on several pairs: shown on the canvas, not yet an undo step.
pub struct Many {
    rows: Rc<Vec<Pair>>,
    weight: WeightKey,
    /// What it writes, with the values from before it.
    held: Vec<Held>,
    /// How far the second letters went to the right, in units.
    delta: f64,
    /// When the last press came, in seconds.
    pub at: f64,
}

/// What was typed for the value of several pairs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Typed {
    To(f64),
    Add(f64),
    Times(f64),
}

/// `-20` and `=-20` set, `+=5` and `-=5` add, `*0.9` multiplies.
fn read(text: &str) -> Option<Typed> {
    let text = text.trim().replace(['\u{2212}', '–'], "-");
    let number = |t: &str| {
        let t = t.trim();
        t.strip_prefix('+').unwrap_or(t).parse::<f64>().ok().filter(|v| v.is_finite())
    };
    if let Some(rest) = text.strip_prefix("+=") {
        return number(rest).map(Typed::Add);
    }
    if let Some(rest) = text.strip_prefix("-=") {
        return number(rest).map(|v| Typed::Add(-v));
    }
    if let Some(rest) = text.strip_prefix("*=").or_else(|| text.strip_prefix(['*', '×'])) {
        return number(rest).map(Typed::Times);
    }
    number(text.strip_prefix('=').unwrap_or(&text)).map(Typed::To)
}

pub(super) fn label(count: usize) -> String {
    step_name(KernToolWords::english().kern_many.as_str(), "count", &count.to_string())
}

impl Kern {
    /// Whether the kerning at the weight of `view` can be changed; says whose it is when it cannot.
    pub(super) fn open_here(view: &View, cx: &mut PlaceCx<'_>, words: &KernToolWords) -> bool {
        let from = locked(view);
        if let Some(from) = &from {
            cx.say(fill(words.locked.as_str(), "weight", from));
        }
        from.is_none()
    }

    /// The second letters of `rows` go `by` units to the right.
    fn move_many(&mut self, by: f64, rows: &Rc<Vec<Pair>>, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let label = label(rows.len());
        if !self.many.as_ref().is_some_and(|m| Rc::ptr_eq(&m.rows, rows) && m.weight == cx.view.key()) {
            self.finish(cx);
            let held = values::hold_all(&cx.view, rows);
            if held.is_empty() {
                return;
            }
            cx.begin(&label);
            tell_between(&cx.view.clone(), cx, words);
            self.many = Some(Many { rows: Rc::clone(rows), weight: cx.view.key(), held, delta: 0.0, at: 0.0 });
        }
        let now = cx.now();
        if let Some(many) = &mut self.many {
            many.delta += by;
            many.at = now;
            let delta = many.delta;
            let to = |h: &Held| h.value() + if h.direction() == Direction::Rtl { -delta } else { delta };
            if let Some(command) = values::set_all(&many.held, &label, to) {
                cx.preview(command);
            }
        }
    }

    /// Gives `rows` the value that was typed, or changes each of theirs by it.
    pub(super) fn enter_many(&mut self, text: &str, rows: &[Pair], cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        self.finish(cx);
        let Some(typed) = read(text) else {
            cx.say(words.unknown_number.as_str());
            return;
        };
        if !Self::open_here(&cx.view.clone(), cx, words) {
            return;
        }
        let by = if let Typed::To(v) = typed { typed_by(&cx.view, rows, v) } else { None };
        let to = |h: &Held| match typed {
            Typed::To(v) => by.map_or(v, |by| h.value() + by),
            Typed::Add(by) => h.value() + by,
            Typed::Times(by) => h.value() * by,
        };
        let held = values::hold_all(&cx.view, rows);
        // What has the value already stays as it is: a pair without kerning gets none of 0.
        let other = held.iter().filter(|h| (to(h) - h.value()).abs() > 1e-6);
        if let Some(command) = values::set_all(other, &label(rows.len()), to) {
            tell_between(&cx.view.clone(), cx, words);
            cx.edit(command);
        }
    }

    /// Takes away what the font keeps for `rows`, at the held weight or in every drawing. A letter that was on its own has
    /// the value of its group again, which stays.
    pub(super) fn delete_rows(&mut self, rows: &[Pair], everywhere: bool, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        self.finish(cx);
        let masters: Vec<String> = if everywhere {
            values::own_masters(&cx.view)
        } else if Self::open_here(&cx.view.clone(), cx, words) {
            cx.view.weight().map(|w| w.sources().map(str::to_string).collect()).unwrap_or_default()
        } else {
            return;
        };
        let steps = values::by_table("kerning.deletePairs", values::deleted_for(&cx.view, rows, &masters));
        if !steps.is_empty() {
            if !everywhere {
                tell_between(&cx.view.clone(), cx, words);
            }
            cx.edit(values::batch(KernToolWords::english().delete.as_str(), steps));
        }
    }

    /// Whether Cut is refused, which is then said. A text on the clipboard has the values of one master, and a pair goes
    /// from every master the held weight is made from: between masters nothing is cut.
    pub(super) fn refuses_cut(&mut self, cx: &mut PlaceCx<'_>, words: &KernToolWords) -> bool {
        let between = cx.view.weight().is_some_and(|w| w.sources().nth(1).is_some());
        if between {
            self.finish(cx);
            cx.say(words.cut_between.as_str());
        }
        between
    }

    /// Takes away the pairs that went to the clipboard, and no other.
    pub(super) fn cut_rows(&mut self, rows: &[Pair], cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let Some(copied) = self.copy_rows(rows, cx, words) else { return };
        let way = |pair: &Pair| reading::reads(&cx.view, pair).map(|reads| reads.direction);
        let (cut, stay): (Vec<Pair>, Vec<Pair>) = rows.iter().cloned().partition(|pair| way(pair) == Some(copied));
        self.delete_rows(&cut, false, cx, words);
        if !stay.is_empty() && locked(&cx.view).is_none() {
            cx.say(words.cut_one_way.as_str());
        }
    }

    /// The kerning of `rows` as text on the clipboard. A text has one direction: that of the row pressed last, which is
    /// what comes back. `None` where nothing went there.
    pub(super) fn copy_rows(&mut self, rows: &[Pair], cx: &mut PlaceCx<'_>, words: &KernToolWords) -> Option<Direction> {
        self.finish(cx);
        let master = cx.view.weight().and_then(|w| w.nearest()).map(str::to_string)?;
        let stored = values::stored_for(&cx.view, rows, std::slice::from_ref(&master));
        let lead = self.list.chosen.lead().and_then(|p| reading::reads(&cx.view, p)).map(|r| r.direction);
        let Some(direction) = lead.filter(|d| stored.iter().any(|s| s.1 == *d)).or(stored.first().map(|s| s.1)) else {
            cx.say(words.no_pairs.as_str());
            return None;
        };
        let pairs: Vec<Value> = stored.into_iter().filter(|s| s.1 == direction).map(|s| s.2).collect();
        let count = pairs.len();
        let copied = cx.query("kerning.copyPairs", &json!({ "pairs": pairs, "master": master, "direction": direction.name() }));
        match copied.map(|out| out.get("text").and_then(Value::as_str).map(str::to_string)) {
            Ok(text) => {
                cx.old_window().clipboard.out = text;
                let count = cx.app.tongue.count(count);
                cx.say(fill(words.copied.as_str(), "count", &count));
                Some(direction)
            }
            Err(why) => {
                cx.say(plain_text::refusal(&cx.app.tongue, &why, Some(&cx.view.doc.font)));
                None
            }
        }
    }

    /// Kerning copied as text goes into the drawing one holds, or the nearest one. The window asks about pairs that have
    /// another value there.
    pub(super) fn paste_rows(&mut self, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        self.finish(cx);
        let master = cx.view.weight().and_then(|w| w.nearest()).map(str::to_string);
        if let Some(master) = master.filter(|_| Self::open_here(&cx.view.clone(), cx, words)) {
            cx.fire(CommandRef::with_params("dialog.pasteKerningConflict", json!({ "master": master })));
        }
    }

    /// Goes `by` rows on in the list; with `extend` the ones on the way are chosen too, and the canvas stays.
    pub(super) fn next_row(&mut self, by: isize, extend: bool, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        let Some(list) = self.list.shown.clone() else { return };
        if let Some(pair) = self.list.chosen.step(&list, by, extend).filter(|_| !extend) {
            self.show_pair(&pair, canvas, cx);
        }
    }

    /// Marks the chosen pairs as checked and goes to the row after them.
    pub(super) fn check_rows(&mut self, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        for pair in self.chosen_pairs().iter() {
            self.seen.mark(&cx.view, pair);
        }
        self.next_row(1, false, canvas, cx);
    }

    /// Holds the pair of a row on the canvas.
    pub(super) fn show_pair(&mut self, pair: &Pair, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.list.held = Some(pair.clone());
        self.list.led = Some(pair.clone());
        self.list.going = Some((pair.clone(), cx.now()));
        self.list.wants = Some(pair.clone());
        self.go_to(pair, canvas, cx);
    }

    /// The pair that was chosen in the list since this was last asked. It is held with Kerning on.
    pub fn wants_tool(&mut self) -> Option<Pair> {
        self.list.wants.take()
    }

    /// A key while the list has the keyboard, whatever tool is on. What the list has no use for goes on, and mostly takes
    /// the keyboard along.
    pub(super) fn list_key(&mut self, ui: &Ui, press: Press, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        if !self.list.keys.here(cx.now()) || press.mods.command || press.mods.ctrl {
            return false;
        }
        let words = Env::of(ui).words::<KernToolWords>();
        if press.key == Key::Escape && self.list.part.is_some() {
            self.list.part = None;
            return true;
        }
        if self.idle_shows() {
            return self.idle_key(ui, press, cx);
        }
        let Some(list) = self.list.shown.clone() else { return false };
        let rows = self.list.chosen.rows(&list);
        match press.key {
            Key::ArrowUp | Key::ArrowDown => {
                self.next_row(if press.key == Key::ArrowUp { -1 } else { 1 }, press.mods.shift, canvas, cx);
                cx.picks_in(ui.ctx(), PAIRS.id(), self.marked(cx));
            }
            Key::ArrowLeft | Key::ArrowRight => {
                // The held pair is kerned as on the canvas, with what one chose there for its letters.
                let held = self.target(canvas).is_some_and(|t| rows.len() == 1 && rows.first() == Some(&t.pair));
                if held {
                    return self.key(ui, press, canvas, cx);
                }
                if !rows.is_empty() && Self::open_here(&cx.view.clone(), cx, &words) {
                    let way = if press.key == Key::ArrowRight { 1.0 } else { -1.0 };
                    self.move_many(way * Self::step(press), &rows, cx, &words);
                }
            }
            // What follows does something once, however long the key is held.
            Key::Equals | Key::Enter if press.repeat => {}
            // It comes only when the canvas was used last, and is for the pair held there.
            Key::Delete | Key::Backspace => return false,
            Key::Enter => {
                self.check_rows(canvas, cx);
                cx.picks_in(ui.ctx(), PAIRS.id(), self.marked(cx));
            }
            Key::Equals => {
                self.finish(cx);
                self.list.typing = !rows.is_empty();
            }
            Key::Escape if self.changing() => self.cancel(cx),
            Key::Escape if self.list.chosen.several() => {
                let pair = self.target(canvas).map(|t| t.pair).or_else(|| self.list.chosen.lead().cloned());
                if let Some(pair) = pair {
                    self.list.chosen.only(&pair);
                }
            }
            Key::Escape => self.list.keys.leave(),
            // A number does nothing, and the list keeps the keyboard.
            Key::Num0 | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9 => return false,
            _ => {
                self.list.keys.leave();
                return false;
            }
        }
        true
    }

    /// Whether the panel shows the pairs without use.
    pub(super) fn idle_shows(&self) -> bool {
        self.pairs.which == Which::Idle && self.pairs.find.trim().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{Typed, read};

    #[test]
    fn a_number_sets_and_an_operator_changes_each_value() {
        assert_eq!(read("-20"), Some(Typed::To(-20.0)));
        assert_eq!(read(" \u{2212}20 "), Some(Typed::To(-20.0)));
        assert_eq!(read("=+5"), Some(Typed::To(5.0)));
        assert_eq!(read("+=5"), Some(Typed::Add(5.0)));
        assert_eq!(read("-=5"), Some(Typed::Add(-5.0)));
        assert_eq!(read("*0.9"), Some(Typed::Times(0.9)));
        assert_eq!(read("*= 2"), Some(Typed::Times(2.0)));
        for no in ["", "–", "x", "inf", "*", "=="] {
            assert_eq!(read(no), None, "{no}");
        }
    }
}
