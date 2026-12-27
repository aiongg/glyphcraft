//! The pairs that count only beside certain letters (6.2.10), each with these letters. A double click on them shortens the
//! context, one on the number changes the value.

use std::rc::Rc;

use egui::{Align2, Event, FontId, Id, Key, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{fresh, icon_button, list_row, rename_field, words, words_in};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Cx, Look, Value, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::trimmed;
use glyphcraft_widgets::kern_pairs::{self, pairs_of};

use super::line::InLine;
use super::{Columns, Faces, picture};

/// The height of a row: the pair, and its context below it.
const ROW: f32 = 44.0;
const LINE: f32 = 20.0;
/// Stands for the pair between the letters before and after it.
const PAIR: char = '…';

struct Context {
    first: String,
    second: String,
    before: Vec<String>,
    after: Vec<String>,
    value: f64,
    /// The letters the pair is shown as.
    glyphs: [Option<String>; 2],
}

impl Context {
    /// The letters around the pair in reading order: `H … o T`.
    fn words(&self) -> String {
        let mut words = self.before.clone();
        words.push(PAIR.to_string());
        words.extend(self.after.iter().cloned());
        words.join(" ")
    }
}

enum Act {
    Click(usize),
    Value(usize),
    Shorten(usize),
    Delete(usize),
}

/// What is typed into a row: the value or the context.
struct Editing {
    row: usize,
    value: bool,
    text: String,
}

#[derive(Default)]
pub struct Contexts {
    asked: Asked,
    from: Option<Rc<Value>>,
    rows: Vec<Context>,
    /// How many contexts of the font are in a form the app keeps but doesn't read.
    unread: usize,
    chosen: Option<usize>,
    editing: Option<Editing>,
    /// The chosen row is brought into view.
    reveal: bool,
    /// The list gets the keys back.
    refocus: bool,
    line: InLine,
}

impl Contexts {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.read(ui, cx);
        ui.spacing_mut().item_spacing.y = 0.0;
        if self.rows.is_empty() {
            let quiet = Look::of(ui).quiet;
            ui.label(egui::RichText::new("No pair has a context").color(quiet));
            ui.add_space(gap::XS);
            let how = "Put the cursor between two letters and kern them. The value counts only beside the letters around them.";
            ui.label(egui::RichText::new(how).size(size::SMALL).color(quiet));
        }
        let keys = ui.scope_id().with("context keys");
        let mut act = None;
        let room = (ui.available_height() - size::CONTROL - gap::S).max(ROW);
        let reveal = std::mem::take(&mut self.reveal).then_some(self.chosen).flatten();
        let scroll = ScrollArea::vertical().id_salt("contexts").auto_shrink(false).max_height(room).min_scrolled_height(ROW);
        let out = scroll.show_rows(ui, ROW, self.rows.len(), |ui, seen| {
            // The row may lie outside those drawn, so its place is counted from the first of them.
            if let Some(row) = reveal {
                let top = ui.cursor().top() + (row as f32 - seen.start as f32) * ROW;
                ui.scroll_to_rect(Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=top + ROW), None);
            }
            for at in seen {
                self.row(ui, cx, at, &mut act);
            }
        });
        ui.interact(out.inner_rect, keys, Sense::focusable_noninteractive());
        if let Some(act) = act {
            self.carry_out(ui, cx, keys, &act);
        }
        if std::mem::take(&mut self.refocus) {
            ui.memory_mut(|memory| memory.request_focus(keys));
        }
        self.keys(ui, cx, keys);
        ui.add_space(gap::S);
        self.foot(ui, cx);
    }

    fn read(&mut self, ui: &Ui, cx: &Cx<'_>) {
        // A drag changes the font in each step, and the list would be made anew each time.
        if self.from.is_some() && ui.input(|input| input.pointer.any_down()) {
            return;
        }
        let (Some(master), Some(font)) = (cx.master(), cx.font()) else { return };
        let Some(answer) = self.asked.get(ui, cx, "kerning.contexts", &json!({ "master": master })) else { return };
        if self.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            return;
        }
        let faces = Faces::of(font, "ltr");
        let names = |value: &Value| value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        let listed = answer["contexts"].as_array().into_iter().flatten();
        self.rows = listed
            .filter_map(|row| {
                let (first, second) = (row["first"].as_str()?, row["second"].as_str()?);
                Some(Context {
                    first: first.to_owned(),
                    second: second.to_owned(),
                    before: names(&row["before"]),
                    after: names(&row["after"]),
                    value: row["value"].as_f64()?,
                    glyphs: [faces.letter(first, true), faces.letter(second, false)],
                })
            })
            .collect();
        self.unread = answer["notRead"].as_array().map_or(0, Vec::len);
        self.chosen = self.chosen.filter(|at| *at < self.rows.len());
        self.editing = None;
        self.from = Some(answer.value);
    }

    fn row(&mut self, ui: &mut Ui, cx: &Cx<'_>, at: usize, act: &mut Option<Act>) {
        let Some(row) = self.rows.get(at) else { return };
        let (rect, response) = list_row(ui, ("context", at), self.chosen == Some(at), ROW);
        let look = Look::of(ui);
        let columns = Columns::of(Rect::from_min_size(rect.min + vec2(0.0, 2.0), vec2(rect.width(), LINE)));
        let low = columns.left.left_bottom();
        let lower = Rect::from_min_max(low, pos2(rect.right(), low.y + LINE));
        if let Some((doc, master)) = cx.doc().zip(cx.master()) {
            let glyphs = [row.glyphs[0].as_deref(), row.glyphs[1].as_deref()];
            let room = Rect::from_x_y_ranges(columns.picture.x_range(), rect.y_range()).shrink2(vec2(0.0, 6.0));
            picture(ui, cx, doc, master, room, glyphs, row.value, "ltr");
        }
        kern_pairs::side(ui, columns.left, &row.first);
        kern_pairs::side(ui, columns.right, &row.second);
        let around = row.words();
        let editing = self.editing.as_mut().filter(|editing| editing.row == at);
        let edited = editing.as_ref().map(|editing| editing.value);
        if edited != Some(true) {
            words_in(ui, columns.value, &trimmed(row.value, 1), FontId::proportional(size::WORDS), look.text, Align2::RIGHT_CENTER);
        }
        if edited != Some(false) {
            words_in(ui, lower, &around, FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
        }
        let done = editing.and_then(|editing| rename_field(ui, if editing.value { columns.value } else { lower }, &mut editing.text));
        if response.clicked() && fresh(ui) {
            *act = Some(Act::Click(at));
        }
        if response.double_clicked() {
            let on_value = response.interact_pointer_pos().is_some_and(|on| columns.value.contains(on));
            *act = Some(if on_value { Act::Value(at) } else { Act::Shorten(at) });
        }
        if response.secondary_clicked() {
            self.chosen = Some(at);
        }
        context_menu(ui, &response, "Row in Context Kerning", |ui| {
            if menu_row(ui, "Shorten Context", true) {
                *act = Some(Act::Shorten(at));
            }
            if menu_row(ui, "Delete", true) {
                *act = Some(Act::Delete(at));
            }
        });
        if edited.is_none() {
            response.on_hover_text(around);
        }
        if let Some(keep) = done {
            // Return and Esc leave the keys with the list; a click elsewhere takes them along.
            self.refocus = ui.input(|input| input.key_pressed(Key::Enter) || input.key_pressed(Key::Escape));
            self.done(cx, keep);
        }
    }

    /// The count and the button under the list.
    fn foot(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        ui.horizontal(|ui| {
            let room = (ui.available_width() - size::CONTROL - gap::XS).max(0.0);
            let (rect, _) = ui.allocate_exact_size(vec2(room, size::CONTROL), Sense::hover());
            let mut count = pairs_of(self.rows.len() as u64);
            if self.unread > 0 {
                count.push_str(&format!(", {} not readable", self.unread));
            }
            words(ui, rect.with_min_x(rect.left() + gap::S), &count, Look::of(ui).quiet);
            if icon_button(ui, "trash", "Delete", self.chosen.is_some())
                && let Some(at) = self.chosen
            {
                self.delete(cx, at);
            }
        });
    }

    fn carry_out(&mut self, ui: &Ui, cx: &Cx<'_>, keys: Id, act: &Act) {
        match *act {
            Act::Click(at) => {
                self.choose(cx, at);
                if self.editing.is_none() {
                    ui.memory_mut(|memory| memory.request_focus(keys));
                }
            }
            Act::Value(at) => self.edit(at, true),
            Act::Shorten(at) => self.edit(at, false),
            Act::Delete(at) => self.delete(cx, at),
        }
    }

    fn edit(&mut self, at: usize, value: bool) {
        let Some(row) = self.rows.get(at) else { return };
        let text = if value { trimmed(row.value, 1) } else { row.words() };
        self.chosen = Some(at);
        self.editing = Some(Editing { row: at, value, text });
    }

    /// Chooses a row and shows its letters in the line, with the cursor in the pair.
    fn choose(&mut self, cx: &Cx<'_>, at: usize) {
        let Some(row) = self.rows.get(at) else { return };
        self.chosen = Some(at);
        if let [Some(first), Some(second)] = &row.glyphs {
            let mut names = row.before.clone();
            names.extend([first.clone(), second.clone()]);
            names.extend(row.after.iter().cloned());
            self.line.show_all(cx, names, row.before.len().saturating_add(1));
        }
    }

    /// Enters what was typed into a row, unless Esc gave it up.
    fn done(&mut self, cx: &Cx<'_>, keep: bool) {
        let Some(editing) = self.editing.take().filter(|_| keep) else { return };
        let (Some(row), Some(master)) = (self.rows.get(editing.row), cx.master()) else { return };
        let text = editing.text.trim();
        if text.is_empty() {
            return;
        }
        if editing.value {
            match text.replace('−', "-").parse::<f64>().ok().filter(|value| value.is_finite()) {
                Some(value) if value == row.value => {}
                Some(value) => set(cx, row, master, json!(value)),
                None => cx.say(format!("“{text}” is not a number")),
            }
            return;
        }
        let names = |text: &str| -> Vec<String> { text.split_whitespace().map(str::to_owned).collect() };
        let text = text.replace("...", &PAIR.to_string());
        let (before, after) = match text.split_once(PAIR) {
            Some((before, after)) => (names(before), names(after)),
            None if row.before.is_empty() => (Vec::new(), names(&text)),
            None if row.after.is_empty() => (names(&text), Vec::new()),
            None => return cx.say(format!("Keep {PAIR} for the pair, between the letters before and after it")),
        };
        if before == row.before && after == row.after {
            return;
        }
        if before.is_empty() && after.is_empty() {
            return cx.say("A context needs a letter beside the pair");
        }
        let from = json!({ "before": row.before, "after": row.after });
        run(cx, json!({ "first": row.first, "second": row.second, "before": before, "after": after, "from": from, "master": master }));
    }

    fn delete(&mut self, cx: &Cx<'_>, at: usize) {
        if let Some((row, master)) = self.rows.get(at).zip(cx.master()) {
            self.chosen = None;
            set(cx, row, master, Value::Null);
        }
    }

    /// While the list holds the keys the arrows go through it, and ⌫ deletes.
    fn keys(&mut self, ui: &Ui, cx: &Cx<'_>, keys: Id) {
        if !ui.memory(|memory| memory.has_focus(keys)) {
            return;
        }
        let away = ui.input(|input| input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|at| !ui.max_rect().contains(at)));
        if away {
            ui.memory_mut(|memory| memory.surrender_focus(keys));
            return;
        }
        let filter = egui::EventFilter { vertical_arrows: true, horizontal_arrows: true, ..egui::EventFilter::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(keys, filter));
        if !fresh(ui) {
            return;
        }
        for event in ui.input(|input| input.events.clone()) {
            let Event::Key { key, pressed: true, .. } = event else { continue };
            match (key, self.chosen) {
                (Key::ArrowUp | Key::ArrowDown, chosen) => {
                    let last = self.rows.len().saturating_sub(1);
                    let to = match chosen {
                        Some(at) if key == Key::ArrowUp => at.saturating_sub(1),
                        Some(at) => at.saturating_add(1).min(last),
                        None => 0,
                    };
                    self.choose(cx, to);
                    self.reveal = true;
                }
                (Key::Backspace | Key::Delete, Some(at)) => self.delete(cx, at),
                _ => {}
            }
        }
    }
}

/// Gives the pair of a row another value where its context fits; `null` deletes it.
fn set(cx: &Cx<'_>, row: &Context, master: &str, value: Value) {
    let (first, second, before, after) = (&row.first, &row.second, &row.before, &row.after);
    run(cx, json!({ "first": first, "second": second, "before": before, "after": after, "value": value, "master": master }));
}

fn run(cx: &Cx<'_>, params: Value) {
    cx.run("kerning.setContext", params);
}
