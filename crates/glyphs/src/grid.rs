//! The cells of the Glyphs view. Only the rows that are seen are drawn and asked about.

use std::collections::HashMap;

use egui::{Align2, FontId, Rect, ScrollArea, Sense, UiBuilder, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::glyph_order_sections;
use glyphcraft_kit::engine::model::glyphdata::han_parts;
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::state::Picked;
use glyphcraft_kit::tongue::{Label, ours, own};
use glyphcraft_kit::way::Way;
use glyphcraft_kit::{Cx, Look, Ui, Value, count, fill, gap, json, size};
use glyphcraft_widgets::blocks::grouped;
use glyphcraft_widgets::missing_cell::MissingCell;
use glyphcraft_widgets::{GlyphCell, Signs};

use crate::flow::{Flow, HEAD, Line};
use crate::shown::{self, List};
use crate::{Glyphs, Show, add_missing};

/// From this side on a cell has its name.
const NAMED: f32 = 56.0;
/// How many lines the second view adds under the name.
const MORE: usize = 2;

/// A heading the engine made of a category and a script.
fn of_kind(title: &str) -> Label<'_> {
    match title.split_once(", ") {
        Some((kind, script)) => fill!("{kind}, {script}", kind = ours(kind), script = ours(script)),
        None => ours(title),
    }
}

impl Glyphs {
    pub(crate) fn grid(&mut self, ui: &mut Ui, page: Rect, cx: &Cx<'_>, list: &List) {
        let Some(doc) = cx.doc() else { return };
        let Some(master) = cx.master() else { return };
        let mut page = page.shrink2(vec2(gap::s(), 0.0));
        // The head of a set in the order to draw it: its name, and how far the font is with it.
        let head = list.set.components.as_ref().map(|of| {
            let all = usize::try_from(of.characters).unwrap_or(usize::MAX);
            let (drawn, total) = (grouped(of.drawn), grouped(of.total));
            let (enough, n) = (grouped(of.enough_for), grouped(of.characters));
            if of.syllables {
                let counts = count!(
                    all,
                    "{drawn} of {total} drawn, enough for {enough} of {n} syllable",
                    "{drawn} of {total} drawn, enough for {enough} of {n} syllables",
                    drawn,
                    total,
                    enough,
                    n
                );
                ("Components", counts)
            } else {
                let counts = count!(
                    all,
                    "{drawn} of {total} drawn, enough for {enough} of {n} character",
                    "{drawn} of {total} drawn, enough for {enough} of {n} characters",
                    drawn,
                    total,
                    enough,
                    n
                );
                ("Components, most useful first", counts)
            }
        });
        let strokes = || list.set.strokes.map(|(drawn, total)| ("Strokes", fill!("{drawn} of {total} drawn", drawn, total)));
        if let Some((title, counts)) = head.or_else(strokes) {
            let (head, rest) = page.split_top_bottom_at_y(page.top() + size::row(HEAD));
            page = rest;
            let look = Look::of(ui);
            let head = head.shrink2(vec2(gap::s(), 0.0));
            words_in(ui, head, title, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
            words_in(ui, head, counts, FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
        }
        let pointer = self.pinch(ui, page);
        let details = self.show == Show::Details;
        let named = details || self.side >= NAMED;
        let more = if details { MORE } else { 0 };
        let columns = ((page.width() - gap::s()) / self.side).floor().max(1.0) as usize;
        // The cells share what is left of the row, so that the grid ends at the edge.
        let cell =
            vec2((page.width() - gap::s()) / columns as f32, self.side + GlyphCell::signs_height(named) + GlyphCell::words_height(named, more));
        let flow = Flow::new(list.len(), &list.groups, cell, columns);
        let kept = self.keep(cx, page, &flow, list, pointer);
        self.page_rows = ((page.height() / cell.y).floor() as usize).max(1);

        let mut area = ScrollArea::vertical().auto_shrink(false);
        let mut scroll = kept;
        if let Some(place) = self.place_to_reveal(cx, list) {
            let top = flow.top_of(place);
            let from = scroll.unwrap_or(self.offset);
            if top < from {
                // With the heading of its group, where it is the first of it.
                let head = list.groups.iter().any(|(title, first)| !title.is_empty() && (*first..first.saturating_add(columns)).contains(&place));
                scroll = Some((top - if head { size::row(HEAD) } else { 0.0 }).max(0.0));
            } else if top + cell.y > from + page.height() {
                scroll = Some((top + cell.y - page.height()).max(0.0));
            }
        }
        if let Some(scroll) = scroll {
            area = area.vertical_scroll_offset(scroll);
        }

        // The font can have headings of its own.
        let own_titles = !list.groups.is_empty() && !glyph_order_sections(&doc.font).is_empty();
        let mut inner = ui.new_child(UiBuilder::new().max_rect(page).id_salt("grid"));
        inner.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let mut cells = None;
        let output = area.show_viewport(&mut inner, |ui, view| {
            let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), flow.height), Sense::hover());
            // A drag over the cells is measured from here.
            cells = Some(all);
            let way = Way::of(all);
            let seen: Vec<&Line> = flow.lines.iter().skip(flow.from(view.top())).take_while(|line| line.top < view.bottom()).collect();
            let names: Vec<&str> = seen
                .iter()
                .flat_map(|line| list.names.iter().skip(line.first).take(line.count))
                .map(String::as_str)
                .filter(|name| doc.font.glyph(name).is_some())
                .collect();
            let marks = self.marks.of(ui, cx, &names, master);
            let lines = if details { self.details(ui, cx, &names, master) } else { HashMap::new() };
            for line in seen {
                let at = all.min + vec2(0.0, line.top);
                if let Some((title, _)) = line.group.and_then(|group| list.groups.get(group)) {
                    let head = Rect::from_min_size(at + vec2(gap::xs(), 0.0), vec2(all.width(), line.height));
                    let title = if own_titles { own(title) } else { of_kind(title) };
                    words_in(ui, way.rect(head), title, FontId::proportional(size::WORDS * 1.25), Look::of(ui).text, Align2::LEFT_CENTER);
                }
                for (column, name) in list.names.iter().skip(line.first).take(line.count).enumerate() {
                    let own = way.rect(Rect::from_min_size(at + vec2(column as f32 * cell.x, 0.0), cell));
                    let mark = marks.get(name.as_str());
                    let more_lines = lines.get(name.as_str()).map_or(&[] as &[String], Vec::as_slice);
                    self.cell(ui, own, cx, doc, master, list, name, mark, named, more_lines, more);
                }
            }
        });
        self.offset = output.state.clamped_offset().y;
        self.flow = flow;
        if let Some(all) = cells {
            self.drag(ui, cx, list, all, page);
        }
    }

    /// Unicode, script and category under each name as they show, in the second view.
    fn details(&mut self, ui: &Ui, cx: &Cx<'_>, names: &[&str], master: &str) -> HashMap<String, Vec<String>> {
        if names.is_empty() {
            return HashMap::new();
        }
        let params = json!({ "glyphs": names, "columns": ["unicode", "script", "category"], "master": master });
        let Some(answer) = self.facts.get(ui, cx, "fontView.listRows", &params) else { return HashMap::new() };
        let rows = answer.get("rows").and_then(Value::as_array);
        let row = |row: &Value| {
            let cells: Vec<&str> = row.get("cells")?.as_array()?.iter().map(|cell| cell.as_str().unwrap_or("")).collect();
            let [unicode, script, category] = cells.as_slice() else { return None };
            let kind = [shown::script(script), ours(*category)];
            let kind = kind.iter().map(Label::shown).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" · ");
            Some((row.get("glyph")?.as_str()?.to_owned(), vec![(*unicode).to_owned(), kind]))
        };
        rows.into_iter().flatten().filter_map(row).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn cell(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &Cx<'_>,
        doc: &DocState,
        master: &str,
        list: &List,
        name: &str,
        mark: Option<&Value>,
        named: bool,
        lines: &[String],
        more: usize,
    ) {
        // What a set says under a cell in place of the glyph's name.
        let uses = list.set.components.as_ref().and_then(|of| of.uses.get(name)).map(|count| fill!("in {count}", count = grouped(*count)));
        let stroke = |code: Option<u32>| code.filter(|_| list.set.strokes.is_some()).and_then(han_parts::stroke_name).map(ours);
        let Some(glyph) = doc.font.glyph(name) else {
            let uses = uses.or_else(|| stroke(list.set.missing.get(name).copied().flatten()));
            self.missing_cell(ui, rect, cx, list, name, named.then(|| uses.unwrap_or_else(|| own(name))));
            return;
        };
        let uses = uses.or_else(|| stroke(glyph.unicodes.first().copied()));
        let signs = Signs::of(doc, glyph, master).with(mark);
        let chosen = self.is_picked(cx, name);
        let renaming = self.renaming.as_ref().is_some_and(|(of, _)| of == name);
        let cell = GlyphCell {
            glyph,
            chosen,
            current: chosen && cx.stand.picked.len() + self.pale.len() > 1 && self.cursor.as_deref() == Some(name),
            named,
            more: if lines.len() == more { lines } else { &[] },
            nameless: renaming || uses.is_some(),
            signs,
            how: None,
        };
        let response = cell.show(ui, rect, cx, master);
        let name_at = GlyphCell::name_rect(rect, more);
        if let Some(uses) = uses.filter(|_| named && !renaming) {
            let look = Look::of(ui);
            let color = if chosen { look.hold } else { look.quiet };
            words_in(ui, name_at, uses, FontId::proportional(size::SMALL), color, Align2::CENTER_CENTER);
        }
        if renaming {
            self.rename_field(ui, name_at, cx);
        }
        if response.double_clicked() {
            self.renaming = None;
            self.open(name, cx, list);
        } else if response.clicked() {
            let on_name = named && response.interact_pointer_pos().is_some_and(|at| name_at.contains(at));
            let alone = chosen && cx.stand.picked.len() == 1;
            let plain = ui.input(|input| !input.modifiers.command && !input.modifiers.shift);
            if on_name && alone && plain && !glyph.info.locked {
                self.renaming = Some((name.to_owned(), name.to_owned()));
            } else {
                self.choose(ui, name, cx, list);
            }
        }
        if response.secondary_clicked() && !chosen {
            self.pick_one(name, cx);
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            let base = if ui.input(|input| input.modifiers.command) { self.all_picked(cx) } else { Picked::default() };
            self.dragged = Some(base);
            self.anchor = Some(name.to_owned());
        }
        context_menu(ui, &response, "Glyph cell", |ui| self.cell_menu(ui, cx, list));
    }

    /// The pale cell of a glyph the font lacks. A double click adds it and opens it.
    fn missing_cell(&mut self, ui: &mut Ui, rect: Rect, cx: &Cx<'_>, list: &List, name: &str, words: Option<Label<'_>>) {
        let Some(&code_point) = list.set.missing.get(name) else { return };
        let chosen = self.is_picked(cx, name);
        let cell = MissingCell {
            name,
            code_point,
            font: cx.font(),
            component: list.set.components.is_some(),
            chosen,
            current: chosen && cx.stand.picked.len() + self.pale.len() > 1 && self.cursor.as_deref() == Some(name),
            words,
        };
        let response = cell.show(ui, rect);
        if response.double_clicked() {
            self.renaming = None;
            self.open(name, cx, list);
        } else if response.clicked() {
            self.choose(ui, name, cx, list);
        }
        if response.secondary_clicked() && !chosen {
            self.pick_one(name, cx);
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            let base = if ui.input(|input| input.modifiers.command) { self.all_picked(cx) } else { Picked::default() };
            self.dragged = Some(base);
            self.anchor = Some(name.to_owned());
        }
        context_menu(ui, &response, "Missing glyph", |ui| {
            if menu_row(ui, "Add Glyphs", true) {
                // The one that was clicked is selected only from the next frame on.
                let mut names: Vec<String> =
                    list.names.iter().filter(|name| list.set.missing.contains_key(*name) && self.pale.contains(*name)).cloned().collect();
                if names.is_empty() {
                    names.push(name.to_owned());
                }
                add_missing(names, None, cx);
            }
        });
    }

    /// A drag over the cells selects from the cell it began on to the one under the pointer.
    #[allow(clippy::too_many_arguments)]
    fn drag(&mut self, ui: &Ui, cx: &Cx<'_>, list: &List, all: Rect, page: Rect) {
        if self.dragged.is_none() {
            return;
        }
        let (down, at) = ui.input(|input| (input.pointer.primary_down(), input.pointer.interact_pos()));
        let (true, Some(at)) = (down, at) else {
            self.dragged = None;
            return;
        };
        let column = ((Way::of(all).x(at.x) - all.left()) / self.flow.cell.x).floor().max(0.0) as usize;
        let place = self.flow.at(at.y - all.top(), column.min(self.flow.columns.saturating_sub(1)));
        let Some(under) = list.names.get(place) else { return };
        let Some(from) = self.anchor.as_deref().and_then(|name| list.place(name)) else { return };
        let mut picked = self.dragged.clone().unwrap_or_default();
        picked.extend(list.between(from, place).cloned());
        self.cursor = Some(under.clone());
        if picked != self.all_picked(cx) {
            self.select(cx, picked);
        }
        if !page.y_range().contains(at.y) {
            self.reveal = Some(under.clone());
            ui.ctx().request_repaint();
        }
    }
}
