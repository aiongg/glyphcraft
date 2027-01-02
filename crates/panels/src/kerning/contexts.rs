//! The list in the mode *Context Kerning* (6.2.10): pairs whose value counts only beside certain letters, each with these
//! letters under it. `…` stands for the pair: `C … space T` is the pair after C and before a space and T.

use std::rc::Rc;

use egui::{Align2, Event, FontId, Id, Key, Rect, ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::{fresh, icon_button, list_row, rename_field, words, words_in};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Cx, Look, Value, Way, count, fill, gap, icons, json, own, size, t};
use glyphcraft_spacing::kerning::Direction;
use glyphcraft_spacing::kerning::pairs::PairTerm;
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::trimmed;
use glyphcraft_widgets::kern_pairs;

use super::line;
use super::{Columns, Letters, OWN_KEYS, Shown, number, picture, take_keys};

/// The height of a row: the pair, and the letters beside it.
const HIGH: f32 = 42.0;
const BESIDE: f32 = 17.0;
const PAIR: char = '…';

#[derive(Clone, PartialEq)]
struct Context {
    /// `ltr` or `rtl`.
    direction: String,
    first: String,
    second: String,
    before: Vec<String>,
    after: Vec<String>,
}

struct Row {
    context: Context,
    value: f64,
    glyphs: [Option<String>; 2],
    /// A mark the context names: it never counts.
    mark: Option<String>,
}

struct Editing {
    row: Context,
    /// The value, or else the letters beside the pair.
    value: bool,
    text: String,
}

enum Act {
    Choose(usize),
    Edit(usize, bool),
    Delete,
}

impl Context {
    fn way(&self) -> Direction {
        Direction::from_name(&self.direction).unwrap_or(Direction::Ltr)
    }

    fn beside(&self) -> String {
        let pair = [PAIR.to_string()];
        self.before.iter().chain(&pair).chain(&self.after).map(String::as_str).collect::<Vec<_>>().join(" ")
    }

    fn params(&self, master: &str) -> Value {
        json!({ "first": self.first, "second": self.second, "before": self.before, "after": self.after, "master": master, "direction": self.direction })
    }
}

#[derive(Default)]
pub struct Contexts {
    list: Asked,
    from: Option<Rc<Value>>,
    rows: Vec<Row>,
    /// How many the file holds in a form the app doesn't read.
    unread: usize,
    follows: Option<String>,
    chosen: Option<Context>,
    reveal: Option<usize>,
    editing: Option<Editing>,
    /// The list gets the keys back.
    refocus: bool,
}

impl Contexts {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, typed: &str) {
        self.read(ui, cx);
        if let Some(master) = &self.follows {
            ui.label(egui::RichText::new(fill!("Kerning follows {master}", master).shown()).size(size::SMALL).color(Look::of(ui).quiet));
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let term = typed.trim().to_lowercase();
        let both = cx.font().and_then(|font| PairTerm::read(font, typed.trim()));
        let is = |row: &Row| both.as_ref().is_some_and(|both| both.is(row.context.way(), &row.context.first, &row.context.second));
        let has = |row: &Row| {
            if is(row) {
                return true;
            }
            let context = &row.context;
            let mut names = [&context.first, &context.second].into_iter().chain(&context.before).chain(&context.after);
            term.is_empty() || names.any(|name| name.to_lowercase().contains(&term))
        };
        let mut seen: Vec<usize> = self.rows.iter().enumerate().filter(|(_, row)| has(row)).map(|(at, _)| at).collect();
        seen.sort_by_key(|at| !self.rows.get(*at).is_some_and(&is));

        let keys = ui.scope_id().with("context keys");
        let mut acts = Vec::new();
        if seen.is_empty() {
            let text = if self.rows.is_empty() { t("No pair has a value of its own beside other letters") } else { t("No pair found") };
            ui.add_space(gap::s());
            ui.label(egui::RichText::new(text).color(Look::of(ui).quiet));
        }
        let room = (ui.available_height() - size::control() - gap::s()).max(size::row(HIGH));
        let reveal = self.reveal.take();
        let scroll = ScrollArea::vertical().id_salt("contexts").auto_shrink(false).max_height(room).min_scrolled_height(size::row(HIGH));
        let out = scroll.show_rows(ui, size::row(HIGH), seen.len(), |ui, drawn| {
            if let Some(row) = reveal {
                let top = ui.cursor().top() + (row as f32 - drawn.start as f32) * size::row(HIGH);
                ui.scroll_to_rect(Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=top + size::row(HIGH)), None);
            }
            for at in seen.iter().skip(drawn.start).take(drawn.len()) {
                self.row(ui, cx, *at, &mut acts);
            }
        });
        ui.interact(out.inner_rect, keys, Sense::focusable_noninteractive());
        for act in acts {
            match act {
                Act::Choose(at) => {
                    self.choose(cx, at);
                    if self.editing.is_none() {
                        take_keys(ui, keys);
                    }
                }
                Act::Edit(at, value) if self.follows.is_none() => {
                    let Some(row) = self.rows.get(at) else { continue };
                    let text = if value { trimmed(row.value, 1) } else { row.context.beside() };
                    self.editing = Some(Editing { row: row.context.clone(), value, text });
                }
                Act::Edit(..) => {}
                Act::Delete => self.delete(cx, ui.input(|input| input.modifiers.alt)),
            }
        }
        if std::mem::take(&mut self.refocus) {
            take_keys(ui, keys);
        }
        self.keys(ui, cx, keys, &seen);
        ui.add_space(gap::s());
        self.foot(ui, cx, seen.len());
    }

    fn read(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if self.from.is_some() && ui.input(|input| input.pointer.any_down()) {
            return;
        }
        let (Some(master), Some(font)) = (cx.master(), cx.font()) else { return };
        let Some(answer) = self.list.get(ui, cx, "kerning.contexts", &json!({ "master": master })) else { return };
        if self.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            return;
        }
        let (ltr, rtl) = (Shown::of(font, "ltr"), Shown::of(font, "rtl"));
        let names = |value: &Value| value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        let listed = answer["contexts"].as_array().into_iter().flatten();
        self.rows = listed
            .filter_map(|row| {
                let (first, second) = (row["first"].as_str()?, row["second"].as_str()?);
                let direction = row["direction"].as_str().unwrap_or("ltr").to_owned();
                let shown = if direction == "rtl" { &rtl } else { &ltr };
                let glyphs = [shown.letter(font, first, 0), shown.letter(font, second, 1)];
                let context = Context {
                    direction,
                    first: first.to_owned(),
                    second: second.to_owned(),
                    before: names(&row["before"]),
                    after: names(&row["after"]),
                };
                Some(Row { context, value: row["value"].as_f64()?, glyphs, mark: row["mark"].as_str().map(str::to_owned) })
            })
            .collect();
        self.unread = answer["notRead"].as_array().map_or(0, Vec::len);
        let source = answer["from"].as_str().filter(|source| Some(*source) != answer["master"].as_str());
        self.follows = source.and_then(|source| font.master(source).ok()).map(|master| master.name.clone());
        self.from = Some(answer.value);
    }

    fn row(&mut self, ui: &mut Ui, cx: &Cx<'_>, at: usize, acts: &mut Vec<Act>) {
        let Some(row) = self.rows.get(at) else { return };
        let chosen = self.chosen.as_ref() == Some(&row.context);
        let (rect, response) = list_row(ui, ("context", at), chosen, size::row(HIGH));
        let look = Look::of(ui);
        let columns = Columns::of(rect).turned(rect);
        if let Some((doc, master)) = cx.doc().zip(cx.master()) {
            let glyphs = [row.glyphs[0].as_deref(), row.glyphs[1].as_deref()];
            let letters = Letters { glyphs, value: row.value, direction: &row.context.direction, ink: look.ink, middle: false };
            picture(ui, cx, doc, master, columns.picture, 22.0, &letters);
        }
        let pair = |cell: Rect| cell.with_max_y(cell.bottom() - BESIDE);
        kern_pairs::side(ui, pair(columns.left), &row.context.first);
        kern_pairs::side(ui, pair(columns.right), &row.context.second);
        let mut beside = Rect::from_x_y_ranges(columns.left.left()..=columns.right.right(), rect.bottom() - BESIDE - 3.0..=rect.bottom() - 3.0);
        if let Some(mark) = &row.mark {
            let way = Way::of(beside);
            let sign = Rect::from_center_size(egui::pos2(beside.left() + size::ICON / 2.0, beside.center().y), egui::Vec2::splat(size::ICON));
            icons::paint(ui.painter(), way.pos(sign.center()), "warning", size::ICON, look.warn);
            let over = ui.interact(way.rect(sign), response.id.with("mark"), Sense::hover());
            over.on_hover_text(fill!("Kerning skips marks: {mark}", mark).shown());
            beside = way.rect(beside.with_min_x(sign.right() + gap::xs()));
        }

        let editing = self.editing.as_mut().filter(|editing| editing.row == row.context);
        let edited = editing.as_ref().map(|editing| editing.value);
        if edited != Some(true) {
            let value = number(row.value);
            words_in(ui, columns.value, own(value), FontId::proportional(size::WORDS), look.text, Align2::RIGHT_CENTER);
        }
        if edited != Some(false) {
            words_in(ui, beside, own(row.context.beside()), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
        }
        let done = editing.and_then(|editing| {
            let cell = if editing.value { columns.value.shrink2(vec2(0.0, 8.0)) } else { beside.expand2(vec2(0.0, 2.0)) };
            rename_field(ui, cell, &mut editing.text)
        });

        if (response.clicked() && fresh(ui)) || (response.secondary_clicked() && !chosen) {
            acts.push(Act::Choose(at));
        }
        if response.double_clicked() {
            let way = Way::of(rect);
            let on_value = response.interact_pointer_pos().is_some_and(|on| way.x(on.x) >= way.rect(columns.value).left());
            acts.push(Act::Edit(at, on_value));
        }
        let editable = self.follows.is_none();
        context_menu(ui, &response, "Row in Kerning", |ui| {
            if menu_row(ui, "Delete", editable) {
                acts.push(Act::Delete);
            }
        });
        if let Some(keep) = done {
            self.refocus = ui.input(|input| input.key_pressed(Key::Enter) || input.key_pressed(Key::Escape));
            self.done(cx, keep);
        }
    }

    /// Chooses a row and shows its pair in the line, with the letters beside it.
    fn choose(&mut self, cx: &Cx<'_>, at: usize) {
        let Some(row) = self.rows.get(at) else { return };
        self.chosen = Some(row.context.clone());
        if let [Some(first), Some(second)] = &row.glyphs {
            let (before, after) = (&row.context.before, &row.context.after);
            let names = before.iter().chain([first, second]).chain(after).cloned().collect();
            line::show(cx, names, before.len().saturating_add(1));
        }
    }

    /// What was typed into a row is wanted, or given up.
    fn done(&mut self, cx: &Cx<'_>, keep: bool) {
        let Some(Editing { row, value, text }) = self.editing.take() else { return };
        let (text, Some(master), Some(font)) = (text.trim(), cx.master(), cx.font()) else { return };
        if !keep || text.is_empty() {
            return;
        }
        let mut params = row.params(master);
        let mut to = row.clone();
        if value {
            let text = text.replace('−', "-");
            let Some(number) = text.parse::<f64>().ok().filter(|number| number.is_finite()) else {
                cx.say(format!("“{text}” is not a number"));
                return;
            };
            let old = self.rows.iter().find(|old| old.context == row).map_or(0.0, |old| old.value);
            params["value"] = json!(if text.starts_with('+') { old + number } else { number });
        } else {
            match letters(font, text) {
                Ok([before, after]) => (to.before, to.after) = (before, after),
                Err(words) => {
                    cx.say(words);
                    return;
                }
            }
            if to == row {
                return;
            }
            params["from"] = json!({ "before": row.before, "after": row.after });
            params["before"] = json!(to.before);
            params["after"] = json!(to.after);
        }
        cx.run("kerning.setContext", params);
        self.chosen = Some(to);
    }

    fn delete(&mut self, cx: &Cx<'_>, everywhere: bool) {
        let (Some(context), Some(master), Some(font)) = (&self.chosen, cx.master(), cx.font()) else { return };
        // The chosen one may be gone from the list, by Undo or in another master.
        let Some(row) = self.rows.iter().find(|row| row.context == *context).filter(|_| self.follows.is_none()) else { return };
        let gone = |master: &str| {
            let mut params = row.context.params(master);
            params["value"] = Value::Null;
            params
        };
        if everywhere {
            let stored = self.from.as_ref().and_then(|from| {
                let mut listed = from["contexts"].as_array()?.iter();
                listed.find(|entry| entry["first"] == json!(context.first) && beside_is(entry, context) && entry["second"] == json!(context.second))
            });
            let stored = stored.and_then(|entry| entry["context"].as_str());
            let values = font.kerning.context.iter().find(|entry| Some(entry.context.as_str()) == stored).map(|entry| &entry.values);
            let steps: Vec<Value> =
                values.into_iter().flatten().map(|(master, _)| json!({ "command": "kerning.setContext", "params": gone(master) })).collect();
            cx.run("command.batch", json!({ "label": "Delete Contextual Kerning", "steps": steps }));
        } else {
            cx.run("kerning.setContext", gone(master));
        }
        self.chosen = None;
    }

    /// While the list holds the keys: the arrows go through it and ⌫ deletes.
    fn keys(&mut self, ui: &Ui, cx: &Cx<'_>, keys: Id, seen: &[usize]) {
        if !ui.memory(|memory| memory.has_focus(keys)) {
            return;
        }
        if ui.input(|input| input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|at| !ui.max_rect().contains(at))) {
            ui.memory_mut(|memory| memory.surrender_focus(keys));
            return;
        }
        ui.memory_mut(|memory| memory.set_focus_lock_filter(keys, OWN_KEYS));
        if !fresh(ui) {
            return;
        }
        for event in ui.input(|input| input.events.clone()) {
            let Event::Key { key, pressed: true, modifiers, .. } = event else { continue };
            match key {
                Key::ArrowUp | Key::ArrowDown => {
                    let now = seen.iter().position(|at| self.rows.get(*at).is_some_and(|row| self.chosen.as_ref() == Some(&row.context)));
                    let to = match now {
                        None => 0,
                        Some(now) if key == Key::ArrowUp => now.saturating_sub(1),
                        Some(now) => now.saturating_add(1).min(seen.len().saturating_sub(1)),
                    };
                    if let Some(at) = seen.get(to) {
                        self.choose(cx, *at);
                        self.reveal = Some(to);
                    }
                }
                Key::Backspace | Key::Delete => self.delete(cx, modifiers.alt),
                _ => {}
            }
        }
    }

    fn foot(&mut self, ui: &mut Ui, cx: &Cx<'_>, seen: usize) {
        ui.horizontal(|ui| {
            let room = (ui.available_width() - size::control() - gap::xs()).max(0.0);
            let (rect, _) = ui.allocate_exact_size(vec2(room, size::control()), Sense::hover());
            let all = self.rows.len();
            let mut count =
                if seen == all { count!(all, "{n} pair", "{n} pairs") } else { count!(all, "{seen} of {n} pair", "{seen} of {n} pairs", seen) };
            if self.unread > 0 {
                count = own(format!("{count}, {}", count!(self.unread, "{n} not readable", "{n} not readable")));
            }
            words(ui, Way::of(rect).rect(rect.with_min_x(rect.left() + gap::s())), &count, Look::of(ui).quiet);
            if icon_button(ui, "trash", "Delete", self.chosen.is_some() && self.follows.is_none()) {
                self.delete(cx, ui.input(|input| input.modifiers.alt));
            }
        });
    }
}

fn beside_is(entry: &Value, context: &Context) -> bool {
    entry["direction"] == json!(context.direction) && entry["before"] == json!(context.before) && entry["after"] == json!(context.after)
}

/// The letters before and after the pair in what was typed: glyph names or single characters, with `…` or `...` for the
/// pair. Without it all of them follow the pair.
fn letters(font: &Font, text: &str) -> Result<[Vec<String>; 2], String> {
    let text = text.replace("...", "…");
    let (before, after) = text.split_once(PAIR).unwrap_or(("", &text));
    let read = |part: &str| {
        let words = part.split_whitespace().map(|word| {
            if font.glyph(word).is_some() {
                return Ok(word.to_owned());
            }
            let mut characters = word.chars();
            let single = characters.next().filter(|_| characters.next().is_none()).map(u32::from);
            let glyph = single.and_then(|code| font.glyphs.iter().find(|glyph| glyph.unicodes.contains(&code)));
            glyph.map(|glyph| glyph.name.to_string()).ok_or_else(|| format!("The font has no glyph {word}"))
        });
        words.collect::<Result<Vec<_>, _>>()
    };
    let found = [read(before)?, read(after)?];
    if found.iter().all(Vec::is_empty) {
        return Err("Name at least one letter beside the pair".to_owned());
    }
    Ok(found)
}
