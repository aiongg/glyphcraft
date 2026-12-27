//! 20.1.3 Glyphs: find a glyph and put it into the line. A double click writes it at the cursor with the Text tool, and
//! otherwise puts it in the place of the open letter.

use std::rc::Rc;

use egui::{Rect, ScrollArea, pos2, vec2};
use glyphcraft_kit::controls::{pick, search, words};
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, gap, json, size};
use glyphcraft_widgets::asked::{Answer, COMPARED};
use glyphcraft_widgets::name_field::put;
use glyphcraft_widgets::{Asked, GlyphCell, Marks, Named, Signs};

use crate::kerning::Dragged;

/// The side of a small cell at least; the cells of a row share its width.
const CELL: f32 = 40.0;
/// The most entries of the menu.
const MOST_ENTRIES: usize = 500;

/// One row of the grid: the title of a section, or glyphs by their places in the list.
enum Row {
    Title(String),
    Cells(usize, usize),
}

#[derive(Default)]
pub struct GlyphList {
    typed: String,
    /// The sidebar entry whose glyphs are shown, as its place in `entries`; the first stands for all.
    entry: usize,
    entries: Vec<(String, String)>,
    menu: Asked,
    menu_from: Option<Rc<Value>>,
    list: Asked,
    list_from: Option<Rc<Value>>,
    names: Vec<String>,
    sections: Vec<(usize, String)>,
    marks: Marks,
    /// The letter the list was last scrolled to.
    shown: Option<String>,
}

impl Part for GlyphList {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
        ui.spacing_mut().item_spacing = vec2(gap::XS, gap::S);
        let width = ui.available_width();
        search(ui, "Find Glyph", &mut self.typed, false, width);
        self.read(ui, cx, master);
        if self.entries.len() > 1 {
            let labels: Vec<String> = self.entries.iter().map(|entry| entry.1.clone()).collect();
            if let Some(entry) = pick(ui, "Which Glyphs", self.entry.min(labels.len() - 1), &labels, width) {
                self.entry = entry;
            }
        }
        if self.names.is_empty() {
            if self.list_from.is_some() {
                ui.label(egui::RichText::new("No glyph found").color(Look::of(ui).quiet));
            }
            return;
        }

        let room = ui.available_width();
        let columns = ((room / CELL).floor() as usize).max(1);
        let side = room / columns as f32;
        let rows = rows(self.names.len(), &self.sections, columns);
        let open = cx.letter();
        let mut scroll = ScrollArea::vertical().auto_shrink(false);
        // A letter that was opened elsewhere is brought into view.
        if open.map(str::to_owned) != self.shown {
            self.shown = open.map(str::to_owned);
            let at = open.and_then(|open| self.names.iter().position(|name| name == open));
            let row = at.and_then(|at| rows.iter().position(|row| matches!(row, Row::Cells(from, to) if (*from..*to).contains(&at))));
            if let Some(row) = row {
                let offset = row as f32 * side - (ui.available_height() - side) / 2.0;
                scroll = scroll.vertical_scroll_offset(offset.max(0.0));
            }
        }
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        scroll.show_rows(ui, side, rows.len(), |ui, seen| {
            let seen = rows.iter().skip(seen.start).take(seen.len());
            let cells = seen.clone().filter_map(|row| if let Row::Cells(from, to) = row { self.names.get(*from..*to) } else { None }).flatten();
            let marks = self.marks.of(ui, cx, &cells.map(String::as_str).collect::<Vec<_>>(), master);
            for row in seen {
                let (place, _) = ui.allocate_exact_size(vec2(room, side), egui::Sense::hover());
                let (from, to) = match row {
                    Row::Title(title) => {
                        let line = Rect::from_min_max(pos2(place.left() + gap::S, place.bottom() - size::CONTROL), place.max);
                        words(ui, line, title, Look::of(ui).quiet);
                        continue;
                    }
                    Row::Cells(from, to) => (*from, *to),
                };
                for (column, name) in self.names.iter().skip(from).take(to - from).enumerate() {
                    let Some(glyph) = doc.font.glyph(name) else { continue };
                    let rect = Rect::from_min_size(pos2(place.left() + column as f32 * side, place.top()), vec2(side, side));
                    let chosen = open == Some(name.as_str());
                    let signs = Signs::of(doc, glyph, master).with(marks.get(name));
                    let cell = GlyphCell { glyph, chosen, current: false, named: false, more: &[], nameless: false, signs };
                    let response = cell.show(ui, rect, cx, master).on_hover_text(name);
                    // Onto a group of the panel Kerning.
                    response.dnd_set_drag_payload(Dragged(vec![name.clone()]));
                    if response.double_clicked() {
                        put(cx, vec![Named { name: name.clone(), in_font: true }]);
                    }
                }
            }
        });
    }
}

impl GlyphList {
    /// Asks for the menu and the glyphs. Not while the pointer is down: a drag changes the font in each step, and the
    /// lists would be made anew each time.
    fn read(&mut self, ui: &Ui, cx: &Cx<'_>, master: &str) {
        if self.list_from.is_some() && ui.input(|input| input.pointer.any_down()) {
            return;
        }
        let question = json!({"sidebar": true, "knownCompatibility": true, "master": master});
        if let Some(answer) = self.menu.get(ui, cx, "fontView.queryGlyphs", &question)
            && self.menu_from.as_ref().is_none_or(|from| !Rc::ptr_eq(from, &answer.value))
        {
            let chosen = self.entries.get(self.entry).map(|entry| entry.0.clone());
            self.entries = vec![(String::new(), "All Glyphs".to_owned())];
            entries(&answer["sidebar"], 0, &mut self.entries);
            self.entry = self.entries.iter().position(|entry| Some(&entry.0) == chosen.as_ref()).unwrap_or(0);
            self.menu_from = Some(answer.value);
        }

        let path = self.entries.get(self.entry).map(|entry| entry.0.as_str()).filter(|path| !path.is_empty());
        let mut question = json!({"master": master, "knownCompatibility": true, "work": COMPARED, "entries": path.into_iter().collect::<Vec<_>>()});
        if !self.typed.trim().is_empty()
            && let Some(question) = question.as_object_mut()
        {
            question.insert("search".to_owned(), json!({"query": self.typed.trim(), "fields": ["name"]}));
        }
        let answer = self.list.get(ui, cx, "fontView.queryGlyphs", &question);
        if answer.as_ref().is_some_and(Answer::compares_on) {
            self.list.ask_on(ui);
        }
        if let Some(answer) = answer
            && self.list_from.as_ref().is_none_or(|from| !Rc::ptr_eq(from, &answer.value))
        {
            let names = answer["glyphs"].as_array().into_iter().flatten();
            self.names = names.filter_map(Value::as_str).map(str::to_owned).collect();
            let sections = answer["sections"].as_array().into_iter().flatten();
            self.sections = sections
                .filter_map(|section| Some((usize::try_from(section["at"].as_u64()?).ok()?, section["title"].as_str()?.to_owned())))
                .collect();
            self.list_from = Some(answer.value);
        }
    }
}

/// The entries of the sidebar as rows of a menu: path and label, a child set in under its parent. The languages of a script are
/// left out: there can be more than a thousand.
fn entries(list: &Value, depth: usize, out: &mut Vec<(String, String)>) {
    for item in list.as_array().into_iter().flatten() {
        if out.len() >= MOST_ENTRIES || depth > 3 {
            return;
        }
        let path: Vec<&str> = item["path"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let path = path.join("/");
        if item["kind"].as_str() == Some("language") {
            continue;
        }
        let section = item["kind"].as_str() == Some("section");
        if !section
            && path != "all"
            && !path.is_empty()
            && item["count"].as_u64() != Some(0)
            && let Some(label) = item["label"].as_str()
        {
            out.push((path, format!("{}{label}", "    ".repeat(depth))));
        }
        entries(&item["children"], depth + usize::from(!section), out);
    }
}

/// The rows of the grid: before each section its title, then its glyphs, `columns` to a row.
fn rows(count: usize, sections: &[(usize, String)], columns: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut from = 0;
    let mut titles = sections.iter().peekable();
    while from < count {
        while let Some((_, title)) = titles.next_if(|(at, _)| *at <= from) {
            rows.push(Row::Title(title.clone()));
        }
        let end = titles.peek().map_or(count, |(at, _)| (*at).min(count));
        let to = from.saturating_add(columns.max(1)).min(end);
        rows.push(Row::Cells(from, to));
        from = to;
    }
    rows
}
