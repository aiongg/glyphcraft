//! The cells of the Glyphs view. Only the rows that are seen are drawn and asked about.

use std::collections::{BTreeSet, HashMap};

use egui::{Rect, ScrollArea, Sense, UiBuilder, pos2, vec2};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::menu::context_menu;
use glyphcraft_kit::{Cx, Ui, Value, gap, json};
use glyphcraft_widgets::{GlyphCell, Signs};

use crate::shown::List;
use crate::{Glyphs, Show, review};

/// From this side on a cell has its name.
const NAMED: f32 = 56.0;
/// How many lines the second view adds under the name.
const MORE: usize = 2;
/// What a sign for something wrong says.
const OUT_OF_SYNC: &str = "A sidebearing link is out of date";

impl Glyphs {
    pub(crate) fn grid(&mut self, ui: &mut Ui, page: Rect, cx: &Cx<'_>, list: &List) {
        let Some(doc) = cx.doc() else { return };
        let Some(master) = cx.master() else { return };
        let page = page.shrink2(vec2(gap::S, 0.0));
        let details = self.show == Show::Details;
        let named = details || self.side >= NAMED;
        let more = if details { MORE } else { 0 };
        let columns = ((page.width() - gap::S) / self.side).floor().max(1.0) as usize;
        // The cells share what is left of the row, so that the grid ends at the edge.
        let cell = vec2((page.width() - gap::S) / columns as f32, self.side + GlyphCell::signs_height(named) + GlyphCell::words_height(named, more));
        let rows = list.len().div_ceil(columns);
        self.columns = columns;
        self.page_rows = ((page.height() / cell.y).floor() as usize).max(1);

        let mut area = ScrollArea::vertical().auto_shrink(false);
        if let Some(place) = self.place_to_reveal(cx, list) {
            let top = (place / columns) as f32 * cell.y;
            if top < self.offset {
                area = area.vertical_scroll_offset(top);
            } else if top + cell.y > self.offset + page.height() {
                area = area.vertical_scroll_offset((top + cell.y - page.height()).max(0.0));
            }
        }

        let mut inner = ui.new_child(UiBuilder::new().max_rect(page).id_salt("grid"));
        inner.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let mut origin = None;
        let output = area.show_rows(&mut inner, cell.y, rows, |ui, seen| {
            let first = seen.start.saturating_mul(columns);
            let names: Vec<&str> = list
                .names
                .iter()
                .skip(first)
                .take(seen.len().saturating_mul(columns))
                .map(String::as_str)
                .filter(|name| doc.font.glyph(name).is_some())
                .collect();
            let marks = self.marks(ui, cx, &names, master);
            let lines = if details { self.details(ui, cx, &names, master) } else { HashMap::new() };
            for row in seen {
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), cell.y), Sense::hover());
                // Where the first row would start: a drag over the cells is measured from it.
                origin.get_or_insert(pos2(line.left(), line.top() - row as f32 * cell.y));
                for column in 0..columns {
                    let Some(name) = row.checked_mul(columns).and_then(|first| list.names.get(first.checked_add(column)?)) else { break };
                    let own = Rect::from_min_size(pos2(line.left() + column as f32 * cell.x, line.top()), cell);
                    let mark = marks.get(name.as_str());
                    let more_lines = lines.get(name.as_str()).map_or(&[] as &[String], Vec::as_slice);
                    self.cell(ui, own, cx, doc, master, list, name, mark, named, more_lines, more);
                }
            }
        });
        self.offset = output.state.clamped_offset().y;
        if let Some(origin) = origin {
            self.drag(ui, cx, list, origin, cell, columns, page);
        }
    }

    /// The marks of the glyphs seen, by name.
    pub(crate) fn marks(&mut self, ui: &Ui, cx: &Cx<'_>, names: &[&str], master: &str) -> HashMap<String, Value> {
        let params = json!({ "glyphs": names, "master": master });
        let Some(answer) = self.marks.get(ui, cx, "glyphs.cellMarks", &params) else { return HashMap::new() };
        // Comparing the masters is done a piece at a time.
        if answer.get("pending").and_then(Value::as_array).is_some_and(|pending| !pending.is_empty()) {
            self.marks.forget();
        }
        let cells = answer.get("cells").and_then(Value::as_array);
        cells.into_iter().flatten().filter_map(|mark| Some((mark.get("glyph")?.as_str()?.to_owned(), mark.clone()))).collect()
    }

    /// Unicode, script and category under each name, in the second view.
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
            let kind = [*script, *category].iter().filter(|word| !word.is_empty()).copied().collect::<Vec<_>>().join(" · ");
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
        let Some(glyph) = doc.font.glyph(name) else { return };
        let mut signs = Signs::of(doc, glyph, master);
        if let Some(mark) = mark {
            signs.mismatch = mark.get("compat").and_then(Value::as_str) == Some("differs");
            signs.to_review = review::is_to_review(mark);
            let badges = mark.get("badges").and_then(Value::as_array);
            signs.wrong = badges.into_iter().flatten().any(|badge| badge.as_str() == Some("outOfSyncMetrics")).then_some(OUT_OF_SYNC);
        }
        let chosen = cx.stand.picked.contains(name);
        let renaming = self.renaming.as_ref().is_some_and(|(of, _)| of == name);
        let cell = GlyphCell {
            glyph,
            chosen,
            current: chosen && cx.stand.picked.len() > 1 && self.cursor.as_deref() == Some(name),
            named,
            more: if lines.len() == more { lines } else { &[] },
            nameless: renaming,
            signs,
        };
        let mut response = cell.show(ui, rect, cx, master);
        if let Some(reason) = mark.and_then(|mark| mark.get("reason")).and_then(Value::as_str) {
            response = response.on_hover_text(reason);
        }
        let name_at = GlyphCell::name_rect(rect, more);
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
            let base = if ui.input(|input| input.modifiers.command) { cx.stand.picked.clone() } else { BTreeSet::new() };
            self.dragged = Some(base);
            self.anchor = Some(name.to_owned());
        }
        context_menu(ui, &response, "Glyph cell", |ui| self.cell_menu(ui, cx, list));
    }

    /// A drag over the cells selects from the cell it began on to the one under the pointer.
    #[allow(clippy::too_many_arguments)]
    fn drag(&mut self, ui: &Ui, cx: &Cx<'_>, list: &List, origin: egui::Pos2, cell: egui::Vec2, columns: usize, page: Rect) {
        if self.dragged.is_none() {
            return;
        }
        let (down, at) = ui.input(|input| (input.pointer.primary_down(), input.pointer.interact_pos()));
        let (true, Some(at)) = (down, at) else {
            self.dragged = None;
            return;
        };
        let column = (((at.x - origin.x) / cell.x).floor().max(0.0) as usize).min(columns.saturating_sub(1));
        let row = ((at.y - origin.y) / cell.y).floor().max(0.0) as usize;
        let place = row.saturating_mul(columns).saturating_add(column).min(list.len().saturating_sub(1));
        let Some(under) = list.names.get(place) else { return };
        let Some(from) = self.anchor.as_deref().and_then(|name| list.place(name)) else { return };
        let mut picked = self.dragged.clone().unwrap_or_default();
        picked.extend(list.between(from, place).cloned());
        self.cursor = Some(under.clone());
        if picked != cx.stand.picked {
            cx.desk(move |_, stand| stand.picked = picked);
        }
        if !page.y_range().contains(at.y) {
            self.reveal = Some(under.clone());
            ui.ctx().request_repaint();
        }
    }
}
