//! The stored pairs of the master in hand. Only the rows in view are drawn, and the list is made anew only when the
//! engine gave another answer.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use egui::{Align2, Event, FontId, Id, Key, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{fresh, icon_button, list_row, pick, rename_field, search, words, words_in};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::menu::{context_menu, menu_line, menu_row};
use glyphcraft_kit::state::Front;
use glyphcraft_kit::{Cx, Look, Value, gap, icons, json, plain, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::trimmed;

use super::line::InLine;
use super::{Columns, ROW, facing, picture};

/// The height of the headings of the columns.
const HEAD: f32 = 20.0;
const SHOWN: [&str; 4] = ["All Pairs", "Groups Only", "Letters Only", "Selected Glyphs"];
const MATCHES: [(&str, &str); 4] = [("contains", "Contains"), ("is", "Exactly"), ("beginsWith", "Begins With"), ("endsWith", "Ends With")];
const DIRECTIONS: [(&str, &str); 3] = [("ltr", "Left to Right"), ("rtl", "Right to Left"), ("vertical", "Vertical")];
/// The headings and the engine's words for sorting by them.
const HEADS: [(&str, &str); 3] = [("Left", "left"), ("Right", "right"), ("Value", "value")];

/// One stored pair, its sides as the commands spell them: a glyph's name or `@group`.
struct Pair {
    left: String,
    right: String,
    value: f64,
    /// The letters the sides are shown as; `None` for a group without a glyph.
    glyphs: [Option<String>; 2],
}

type Sides = (String, String);

impl Pair {
    fn sides(&self) -> Sides {
        (self.left.clone(), self.right.clone())
    }
}

/// What is being typed into a row.
struct Editing {
    row: Sides,
    /// 0 the left group's name, 1 the right one's, 2 the value.
    column: usize,
    text: String,
}

/// Pasted pairs that are waiting, because the master has some of them with other values.
struct Conflict {
    font: u64,
    master: String,
    text: String,
    count: u64,
}

/// What a person did to a row.
enum Act {
    Click(usize),
    Edit(usize, usize),
    /// Right click: the row is chosen, where it wasn't.
    Point(usize),
    Copy,
    Paste,
    Delete,
}

#[derive(Default)]
pub struct Pairs {
    typed: String,
    shown: usize,
    matching: usize,
    direction: usize,
    /// The column sorted by, and whether from the largest; `None` for the order of the font.
    sort: Option<(usize, bool)>,
    list: Asked,
    from: Option<Rc<Value>>,
    rows: Vec<Pair>,
    /// All pairs of the master, also those the search leaves out.
    total: usize,
    /// The name of the master whose kerning this one follows.
    follows: Option<String>,
    chosen: HashSet<Sides>,
    /// Where a range starts, and the row the arrow keys go from.
    anchor: usize,
    current: usize,
    /// A row to bring into view.
    reveal: Option<usize>,
    editing: Option<Editing>,
    /// The list gets the keys back.
    refocus: bool,
    line: InLine,
    conflict: Rc<RefCell<Option<Conflict>>>,
}

impl Pairs {
    /// The writing direction whose pairs are listed: the one chosen, where the font has pairs in it.
    pub fn direction(&self, cx: &Cx<'_>) -> &'static str {
        let there = directions(cx);
        let at = if there.contains(&self.direction) { self.direction } else { there.first().copied().unwrap_or(0) };
        DIRECTIONS.get(at).map_or("ltr", |direction| direction.0)
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.asking(ui, cx);
        self.read(ui, cx);
        if let Some(master) = &self.follows {
            ui.label(egui::RichText::new(format!("Kerning follows {master}")).size(size::SMALL).color(Look::of(ui).quiet));
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        self.headings(ui);
        ui.add_space(gap::XS);

        let keys = ui.scope_id().with("pair keys");
        let mut acts = Vec::new();
        let foot = size::CONTROL + gap::S;
        let room = (ui.available_height() - foot).max(ROW);
        if self.rows.is_empty() {
            let text = if self.total == 0 { "No kerning pairs" } else { "No pair found" };
            ui.add_space(gap::S);
            ui.label(egui::RichText::new(text).color(Look::of(ui).quiet));
        }
        let scroll = ScrollArea::vertical().id_salt("pairs").auto_shrink(false).max_height(room).min_scrolled_height(ROW);
        let reveal = self.reveal.take();
        let out = scroll.show_rows(ui, ROW, self.rows.len(), |ui, seen| {
            // The row may lie outside those drawn, so its place is counted from the first of them.
            if let Some(row) = reveal {
                let top = ui.cursor().top() + (row as f32 - seen.start as f32) * ROW;
                ui.scroll_to_rect(Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=top + ROW), None);
            }
            for at in seen {
                self.row(ui, cx, at, &mut acts);
            }
        });
        // A place that can hold the keys: the arrows then go through the list, and not through the letter.
        ui.interact(out.inner_rect, keys, Sense::focusable_noninteractive());
        for act in acts {
            self.carry_out(ui, cx, keys, act);
        }
        if std::mem::take(&mut self.refocus) {
            ui.memory_mut(|memory| memory.request_focus(keys));
        }
        self.keys(ui, cx, keys);
        ui.add_space(gap::S);
        self.foot(ui, cx);
    }

    /// The search and the menus above the list.
    fn asking(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let width = ui.available_width();
        search(ui, "Find Pair", &mut self.typed, false, width);
        ui.horizontal(|ui| {
            let half = ((ui.available_width() - gap::XS) / 2.0).max(size::CONTROL);
            let shown: Vec<String> = SHOWN.iter().map(|name| (*name).to_owned()).collect();
            if let Some(at) = pick(ui, "Show Pairs", self.shown, &shown, half) {
                self.shown = at;
            }
            let matches: Vec<String> = MATCHES.iter().map(|entry| entry.1.to_owned()).collect();
            if let Some(at) = pick(ui, "Search Matches", self.matching, &matches, half) {
                self.matching = at;
            }
        });
        let there = directions(cx);
        if there.len() > 1 {
            let names: Vec<String> = there.iter().filter_map(|at| DIRECTIONS.get(*at)).map(|entry| entry.1.to_owned()).collect();
            let now = there.iter().position(|at| *at == self.direction).unwrap_or(0);
            if let Some(at) = pick(ui, "Direction", now, &names, width).and_then(|at| there.get(at)) {
                self.direction = *at;
                self.chosen.clear();
            }
        }
    }

    fn read(&mut self, ui: &Ui, cx: &Cx<'_>) {
        // A drag changes the font in each step, and the list would be made anew each time.
        if self.from.is_some() && ui.input(|input| input.pointer.any_down()) {
            return;
        }
        let Some(master) = cx.master() else { return };
        let direction = self.direction(cx);
        let matching = MATCHES.get(self.matching).map_or("contains", |entry| entry.0);
        let mut question = json!({"master": master, "direction": direction, "term": self.typed.trim(), "match": matching});
        if let Some(question) = question.as_object_mut() {
            match self.shown {
                1 => _ = question.insert("kind".to_owned(), json!("group")),
                2 => _ = question.insert("kind".to_owned(), json!("notGroup")),
                3 => _ = question.insert("glyphs".to_owned(), json!(selected(cx))),
                _ => {}
            }
            if let Some((column, descending)) = self.sort
                && let Some((_, word)) = HEADS.get(column)
            {
                question.insert("sort".to_owned(), json!(word));
                question.insert("descending".to_owned(), json!(descending));
            }
        }
        let Some(answer) = self.list.get(ui, cx, "kerning.listPairs", &question) else { return };
        if self.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            return;
        }
        let Some(font) = cx.font() else { return };
        let direction = answer["direction"].as_str().unwrap_or("ltr");
        // The letter each group is shown as: the member named like it, else the first.
        let mut groups: [HashMap<&str, &str>; 2] = [HashMap::new(), HashMap::new()];
        for glyph in font.glyphs.iter() {
            for (first, shown) in [true, false].into_iter().zip(&mut groups) {
                let Some(group) = facing(glyph, direction, first) else { continue };
                if group == glyph.name {
                    shown.insert(group, &glyph.name);
                } else {
                    shown.entry(group).or_insert(&glyph.name);
                }
            }
        }
        let letter = |side: &str, at: usize| match side.strip_prefix('@') {
            Some(group) => groups.get(at).and_then(|shown| shown.get(group)).map(|name| (*name).to_owned()),
            None => font.glyph(side).map(|glyph| glyph.name.clone()),
        };
        let listed = answer["pairs"].as_array().into_iter().flatten();
        self.rows = listed
            .filter_map(|row| {
                let (left, right) = (row["left"].as_str()?, row["right"].as_str()?);
                let glyphs = [letter(left, 0), letter(right, 1)];
                Some(Pair { left: left.to_owned(), right: right.to_owned(), value: row["value"].as_f64()?, glyphs })
            })
            .collect();
        self.total = answer["total"].as_u64().and_then(|total| usize::try_from(total).ok()).unwrap_or(0);
        let source = answer["source"].as_str().filter(|source| Some(*source) != answer["master"].as_str());
        self.follows = source.and_then(|source| font.master(source).ok()).map(|master| master.name.clone());
        self.from = Some(answer.value);
    }

    fn headings(&mut self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD), Sense::hover());
        let columns = Columns::of(rect.shrink2(vec2(gap::S, 0.0)));
        let look = Look::of(ui);
        for (at, cell) in [columns.left, columns.right, columns.value].into_iter().enumerate() {
            let Some((name, _)) = HEADS.get(at) else { continue };
            let response = ui.interact(cell, ui.scope_id().with(("head", at)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *name));
            let sorted = self.sort.filter(|sort| sort.0 == at).map(|sort| sort.1);
            let colour = if sorted.is_some() || response.hovered() { look.text } else { look.quiet };
            let font = FontId::proportional(size::SMALL);
            let align = if at == 2 { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            // The arrow stands beside the word, on the side that has room.
            let arrow = 10.0;
            let room = match sorted {
                Some(_) if at == 2 => cell.with_max_x(cell.right() - arrow),
                _ => cell,
            };
            words_in(ui, room, name, font.clone(), colour, align);
            if let Some(descending) = sorted {
                let wide = ui.painter().layout_no_wrap((*name).to_owned(), font, colour).size().x;
                let x = if at == 2 { cell.right() - arrow / 2.0 } else { (cell.left() + wide + arrow).min(cell.right()) };
                let icon = if descending { "chevron-down" } else { "chevron-up" };
                icons::paint(ui.painter(), pos2(x, cell.center().y), icon, arrow, colour);
            }
            if response.clicked() && fresh(ui) {
                // From the smallest, from the largest, in the order of the font.
                self.sort = match sorted {
                    None => Some((at, false)),
                    Some(false) => Some((at, true)),
                    Some(true) => None,
                };
            }
        }
    }

    fn row(&mut self, ui: &mut Ui, cx: &Cx<'_>, at: usize, acts: &mut Vec<Act>) {
        let Some(pair) = self.rows.get(at) else { return };
        let sides = pair.sides();
        let chosen = self.chosen.contains(&sides);
        let (rect, response) = list_row(ui, ("pair", at), chosen, ROW);
        let look = Look::of(ui);
        let columns = Columns::of(rect);
        let direction = self.direction(cx);
        if let Some((doc, master)) = cx.doc().zip(cx.master()) {
            let glyphs = [pair.glyphs[0].as_deref(), pair.glyphs[1].as_deref()];
            picture(ui, cx, doc, master, columns.picture, glyphs, pair.value, direction);
        }
        let editing = self.editing.as_mut().filter(|editing| editing.row == sides);
        let edited = editing.as_ref().map(|editing| editing.column);
        for (column, (side, cell)) in [(&pair.left, columns.left), (&pair.right, columns.right)].into_iter().enumerate() {
            let colour = if side.starts_with('@') { look.hold } else { look.text };
            if edited != Some(column) {
                words(ui, cell, side, colour);
            }
        }
        if edited != Some(2) {
            let value = trimmed(pair.value, 1);
            words_in(ui, columns.value, &value, FontId::proportional(size::WORDS), look.text, Align2::RIGHT_CENTER);
        }
        let mut done = None;
        if let Some(editing) = editing {
            let cell = match editing.column {
                0 => columns.left,
                1 => columns.right,
                _ => columns.value,
            };
            done = rename_field(ui, cell.shrink2(vec2(0.0, 3.0)), &mut editing.text);
        }
        if response.clicked() && fresh(ui) {
            acts.push(Act::Click(at));
        }
        if response.double_clicked() {
            // On a group's name the name is changed, anywhere else the value.
            let on = response.interact_pointer_pos();
            let column = [(columns.left, &pair.left), (columns.right, &pair.right)]
                .into_iter()
                .position(|(cell, side)| side.starts_with('@') && on.is_some_and(|on| cell.contains(on)));
            acts.push(Act::Edit(at, column.unwrap_or(2)));
        }
        if response.secondary_clicked() {
            acts.push(Act::Point(at));
        }
        let editable = self.follows.is_none();
        let group = [&pair.left, &pair.right].into_iter().position(|side| side.starts_with('@'));
        context_menu(ui, &response, "Row in Kerning", |ui| {
            if menu_row(ui, "Copy", true) {
                acts.push(Act::Copy);
            }
            if menu_row(ui, "Paste", editable) {
                acts.push(Act::Paste);
            }
            if menu_row(ui, "Delete", editable) {
                acts.push(Act::Delete);
            }
            menu_line(ui);
            if menu_row(ui, "Rename", group.is_some()) {
                acts.push(Act::Edit(at, group.unwrap_or(0)));
            }
        });
        if let Some(keep) = done {
            // Return and Esc leave the keys with the list; a click elsewhere takes them along.
            self.refocus = ui.input(|input| input.key_pressed(Key::Enter) || input.key_pressed(Key::Escape));
            self.done(cx, keep);
        }
    }

    fn carry_out(&mut self, ui: &Ui, cx: &Cx<'_>, keys: Id, act: Act) {
        match act {
            Act::Click(at) => {
                let Some(sides) = self.rows.get(at).map(Pair::sides) else { return };
                let (more, range) = ui.input(|input| (input.modifiers.command, input.modifiers.shift));
                if more {
                    if !self.chosen.remove(&sides) {
                        self.chosen.insert(sides);
                    }
                    self.anchor = at;
                } else if range {
                    let (from, to) = (self.anchor.min(at), self.anchor.max(at));
                    self.chosen = self.rows.iter().skip(from).take(to - from + 1).map(Pair::sides).collect();
                } else {
                    self.choose(cx, at);
                }
                self.current = at;
                if self.editing.is_none() {
                    ui.memory_mut(|memory| memory.request_focus(keys));
                }
            }
            Act::Point(at) => {
                let Some(sides) = self.rows.get(at).map(Pair::sides) else { return };
                if !self.chosen.contains(&sides) {
                    self.chosen = HashSet::from([sides]);
                    (self.anchor, self.current) = (at, at);
                }
                ui.memory_mut(|memory| memory.request_focus(keys));
            }
            Act::Edit(at, column) => {
                let Some(pair) = self.rows.get(at) else { return };
                if self.follows.is_some() && column == 2 {
                    return;
                }
                let text = match column {
                    0 => pair.left.trim_start_matches('@').to_owned(),
                    1 => pair.right.trim_start_matches('@').to_owned(),
                    _ => trimmed(pair.value, 1),
                };
                self.editing = Some(Editing { row: pair.sides(), column, text });
            }
            Act::Copy => self.copy(ui, cx),
            Act::Paste => {
                ui.memory_mut(|memory| memory.request_focus(keys));
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            // With ⌥ in every master, as the key and the button.
            Act::Delete => self.delete(cx, ui.input(|input| input.modifiers.alt)),
        }
    }

    /// Chooses one row and shows its pair in the line.
    fn choose(&mut self, cx: &Cx<'_>, at: usize) {
        let Some(pair) = self.rows.get(at) else { return };
        self.chosen = HashSet::from([pair.sides()]);
        (self.anchor, self.current) = (at, at);
        if let [Some(left), Some(right)] = &pair.glyphs {
            self.line.show(cx, [left.clone(), right.clone()]);
        }
    }

    /// The chosen pairs in the order of the list, as the commands name them.
    fn targets(&self) -> Vec<Value> {
        let chosen = self.rows.iter().filter(|pair| self.chosen.contains(&pair.sides()));
        chosen.map(|pair| json!({"left": pair.left, "right": pair.right})).collect()
    }

    /// What was typed into a row is wanted, or given up.
    fn done(&mut self, cx: &Cx<'_>, keep: bool) {
        let Some(editing) = self.editing.take() else { return };
        let text = editing.text.trim().replace('−', "-");
        if !keep || text.is_empty() {
            return;
        }
        let Some(master) = cx.master() else { return };
        let direction = self.direction(cx);
        let (left, right) = &editing.row;
        if editing.column == 2 {
            let several = self.chosen.contains(&editing.row) && self.chosen.len() > 1;
            let targets = if several { self.targets() } else { vec![json!({"left": left, "right": right})] };
            if !several && self.rows.iter().any(|pair| pair.sides() == editing.row && trimmed(pair.value, 1) == text) {
                return;
            }
            let mut params = json!({"pairs": targets, "master": master, "direction": direction});
            // For one pair a number is its new value, also below zero; `+10` adds. For several the engine reads the text.
            let number = text.parse::<f64>().ok().filter(|number| number.is_finite() && !several && !text.starts_with('+'));
            if let Some(params) = params.as_object_mut() {
                match number {
                    Some(number) => params.insert("value".to_owned(), json!(number)),
                    None => params.insert("text".to_owned(), json!(text)),
                };
            }
            cx.run("kerning.setPairs", params);
        } else {
            let side = if editing.column == 0 { left } else { right };
            let (from, to) = (side.trim_start_matches('@'), text.trim_start_matches('@'));
            if from == to || to.is_empty() {
                return;
            }
            let column = if editing.column == 0 { "left" } else { "right" };
            cx.run("kerning.renameGroup", json!({"side": column, "from": from, "to": to, "scope": "font", "direction": direction}));
            self.chosen.clear();
        }
    }

    fn delete(&mut self, cx: &Cx<'_>, everywhere: bool) {
        let (targets, Some(master)) = (self.targets(), cx.master()) else { return };
        if targets.is_empty() || self.follows.is_some() {
            return;
        }
        let direction = self.direction(cx);
        cx.run("kerning.deletePairs", json!({"pairs": targets, "master": master, "direction": direction, "allMasters": everywhere}));
        self.chosen.clear();
    }

    fn copy(&self, ui: &Ui, cx: &Cx<'_>) {
        let (targets, Some(master)) = (self.targets(), cx.master()) else { return };
        if targets.is_empty() {
            return;
        }
        let params = json!({"pairs": targets, "master": master, "direction": self.direction(cx)});
        let ctx = ui.ctx().clone();
        cx.work(move |session, _, _| match session.query("kerning.copyPairs", &params) {
            Ok(answer) => {
                let text = answer["text"].as_str()?;
                ctx.copy_text(text.to_owned());
                let count = answer["count"].as_u64().unwrap_or(0);
                Some(format!("Copied {}", pairs_of(count)))
            }
            Err(e) => Some(plain(&e)),
        });
    }

    /// While the list holds the keys: the arrows go through it, ⌫ deletes, and the clipboard is for pairs.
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
        let events = ui.input(|input| input.events.clone());
        for event in events {
            match event {
                Event::Key { key: key @ (Key::ArrowUp | Key::ArrowDown), pressed: true, .. } => {
                    let last = self.rows.len().saturating_sub(1);
                    let to = if key == Key::ArrowUp { self.current.saturating_sub(1) } else { self.current.saturating_add(1).min(last) };
                    self.choose(cx, to);
                    self.reveal = Some(to);
                }
                Event::Key { key: Key::Backspace | Key::Delete, pressed: true, modifiers, .. } => self.delete(cx, modifiers.alt),
                Event::Copy => self.copy(ui, cx),
                Event::Paste(text) => {
                    if let Some((doc, master)) = cx.doc().zip(cx.master()) {
                        let waiting = Conflict { font: doc.id, master: master.to_owned(), text, count: 0 };
                        let cell = Rc::clone(&self.conflict);
                        cx.work(move |session, _, _| paste(session, &cell, waiting, "ask"));
                    }
                }
                _ => {}
            }
        }
    }

    /// The count and the buttons under the list, or the question about pasted pairs.
    fn foot(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let here = cx.doc().zip(cx.master()).map(|(doc, master)| (doc.id, master));
        let asked = {
            let waiting = self.conflict.borrow();
            waiting.as_ref().filter(|waiting| here == Some((waiting.font, waiting.master.as_str()))).map(|waiting| waiting.count)
        };
        if let Some(count) = asked {
            let text = format!("{} here with other values", pairs_of(count));
            ui.label(egui::RichText::new(text).color(Look::of(ui).warn));
            ui.horizontal_wrapped(|ui| {
                for (label, answer) in [("Replace", Some("overwrite")), ("Keep Existing", Some("keepExisting")), ("Cancel", None)] {
                    if glyphcraft_kit::controls::button(ui, label)
                        && let Some(waiting) = self.conflict.borrow_mut().take()
                        && let Some(answer) = answer
                    {
                        let cell = Rc::clone(&self.conflict);
                        cx.work(move |session, _, _| paste(session, &cell, waiting, answer));
                    }
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            let room = (ui.available_width() - 2.0 * (size::CONTROL + gap::XS)).max(0.0);
            let (rect, _) = ui.allocate_exact_size(vec2(room, size::CONTROL), Sense::hover());
            let count = if self.chosen.len() > 1 {
                format!("{} selected", self.chosen.len())
            } else if self.rows.len() == self.total {
                pairs_of(self.total as u64)
            } else {
                format!("{} of {}", self.rows.len(), pairs_of(self.total as u64))
            };
            words(ui, rect.with_min_x(rect.left() + gap::S), &count, Look::of(ui).quiet);
            // Every pair a row of groups stands for.
            let group = self.rows.get(self.current).filter(|pair| {
                self.chosen.len() == 1 && self.chosen.contains(&pair.sides()) && (pair.left.starts_with('@') || pair.right.starts_with('@'))
            });
            if icon_button(ui, "line-add", "Show All Glyphs", group.is_some())
                && let Some(pair) = group
            {
                all_glyphs(cx, pair, self.direction(cx));
            }
            if icon_button(ui, "trash", "Delete", !self.chosen.is_empty() && self.follows.is_none()) {
                self.delete(cx, ui.input(|input| input.modifiers.alt));
            }
        });
    }
}

/// Adds the pairs of the clipboard. With `ask` nothing changes where the master has one of them with another value: the
/// text waits then for an answer.
fn paste(session: &mut Session, waiting: &Rc<RefCell<Option<Conflict>>>, mut pasted: Conflict, conflicts: &str) -> Option<String> {
    let params = json!({"text": pasted.text, "master": pasted.master, "onConflict": conflicts});
    let reply = match session.execute("kerning.pastePairs", &params) {
        Ok(reply) => reply,
        Err(e) => return Some(plain(&e)),
    };
    let count = |key: &str| reply[key].as_u64().unwrap_or(0);
    if conflicts == "ask" && count("conflictCount") > 0 {
        pasted.count = count("conflictCount");
        *waiting.borrow_mut() = Some(pasted);
        return None;
    }
    let mut said = format!("Pasted {}", pairs_of(count("added").saturating_add(count("overwritten"))));
    for (key, what) in [("unknownGlyphs", "Glyphs"), ("unknownGroups", "Groups")] {
        let names: Vec<&str> = reply[key].as_array().into_iter().flatten().filter_map(Value::as_str).take(8).collect();
        if !names.is_empty() {
            said.push_str(&format!(". {what} this font lacks: {}", names.join(", ")));
        }
    }
    Some(said)
}

/// Opens a tab with every pair of glyphs the row stands for.
fn all_glyphs(cx: &Cx<'_>, pair: &Pair, direction: &str) {
    let params = json!({"left": pair.left, "right": pair.right, "direction": direction});
    let master = cx.master().map(str::to_owned);
    cx.work(move |session, desk, stand| {
        let answer = match session.query("kerning.expandPair", &params) {
            Ok(answer) => answer,
            Err(e) => return Some(plain(&e)),
        };
        let lines = answer["lines"].as_array().into_iter().flatten();
        let mut lines =
            lines.map(|line| -> Vec<String> { line.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect() });
        let id = desk.add(lines.next()?)?;
        let tab = desk.tab_mut(id)?;
        for line in lines {
            let last = tab.lines().len().saturating_sub(1);
            tab.set_caret(glyphcraft_kit::Caret { line: last, at: usize::MAX });
            tab.new_line();
            tab.insert(line);
        }
        for at in 0..tab.lines().len() {
            if let Some(line) = tab.line_mut(at) {
                line.master.clone_from(&master);
            }
        }
        stand.front = Front::Tab(id);
        None
    });
}

fn pairs_of(count: u64) -> String {
    if count == 1 { "1 pair".to_owned() } else { format!("{count} pairs") }
}

/// The directions the font has pairs in, as places of [`DIRECTIONS`]; the first of them for a font without any.
fn directions(cx: &Cx<'_>) -> Vec<usize> {
    let Some(font) = cx.font() else { return vec![0] };
    let kerning = &font.kerning;
    let has = [!kerning.ltr.is_empty(), !kerning.rtl.is_empty(), !kerning.vertical.is_empty()];
    let there: Vec<usize> = has.into_iter().enumerate().filter_map(|(at, has)| has.then_some(at)).collect();
    if there.is_empty() { vec![0] } else { there }
}

/// The glyphs *Selected Glyphs* means: the open letter, or those selected in the Glyphs view.
fn selected(cx: &Cx<'_>) -> Vec<String> {
    match cx.tab() {
        Some(tab) => tab.open_letter().map(str::to_owned).into_iter().collect(),
        None => cx.stand.picked.iter().cloned().collect(),
    }
}
