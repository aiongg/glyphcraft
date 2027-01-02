//! 18.2 The table of the Glyphs view (10.2.5): a row for each glyph, its numbers and names in columns that sort, and
//! cells that are edited in place. 21.2.20 is the menu of its headings.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, FontId, Painter, Rect, ScrollArea, Sense, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{Typed, field_in_place, pick, words_in};
use glyphcraft_kit::engine::model::ColorLabel;
use glyphcraft_kit::menu::{context_menu, menu_check};
use glyphcraft_kit::tongue::{Label, ours, own, t};
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Cx, Look, Ui, Value, icons, json, labels, size};
use glyphcraft_widgets::acting;
use glyphcraft_widgets::choose::{Row, choose_label};
use glyphcraft_widgets::glyph_cell::{TO_REVIEW, label_color, review_ring};
use glyphcraft_widgets::{Asked, color_letters};

use crate::shown::{List, query, script};
use crate::{Glyphs, review};

/// Beside the words of a cell. The columns are as wide in every density.
const PAD: f32 = 4.0;
const ROW: f32 = 32.0;

struct Column {
    id: &'static str,
    label: &'static str,
    width: f32,
    /// Stands at the right of its column.
    number: bool,
    /// Shown before anything is chosen at the headings.
    first: bool,
}

const fn column(id: &'static str, label: &'static str, width: f32, number: bool, first: bool) -> Column {
    Column { id, label, width, number, first }
}

/// Every column, in its order. `id` is the position in the font and `char` the picture of the glyph.
const COLUMNS: &[Column] = &[
    column("id", "#", 48.0, true, true),
    column("char", "Glyph", 40.0, false, true),
    column("name", "Name", 140.0, false, true),
    column("unicode", "Unicode", 80.0, false, true),
    column("productionName", "Exported Name", 130.0, false, true),
    column("export", "Exported", 72.0, false, true),
    column("category", "Category", 100.0, false, true),
    column("subCategory", "Subcategory", 110.0, false, true),
    column("script", "Script", 90.0, false, true),
    column("case", "Case", 90.0, false, false),
    column("direction", "Direction", 90.0, false, false),
    column("lsb", "Left", 64.0, true, true),
    column("rsb", "Right", 64.0, true, true),
    column("width", "Width", 64.0, true, true),
    column("leftGroup", "Left Group", 96.0, false, true),
    column("rightGroup", "Right Group", 96.0, false, true),
    column("tsb", "Top", 64.0, true, false),
    column("bsb", "Bottom", 64.0, true, false),
    column("vertWidth", "Height", 64.0, true, false),
    column("vertOrigin", "Origin", 64.0, true, false),
    column("topGroup", "Top Group", 96.0, false, false),
    column("bottomGroup", "Bottom Group", 110.0, false, false),
    column("color", "Color", 130.0, false, false),
    column("tags", "Tags", 140.0, false, false),
    column("note", "Note", 220.0, false, false),
    column("sortName", "Sort Name", 110.0, false, false),
    column("components", "Components", 160.0, false, false),
    column("lastChanged", "Last Changed", 130.0, false, false),
];

/// The cell that is being edited.
struct Edit {
    glyph: String,
    column: &'static str,
    /// How the engine says the cell is edited.
    editor: Asked,
    /// What stands in the field, once it is there.
    text: Option<String>,
}

/// The cells of a row and the columns among them whose value comes from the glyph data.
#[derive(Default)]
struct Line {
    cells: HashMap<String, String>,
    derived: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Table {
    /// The column that sorts and whether upwards; the order of the font while `None`.
    sort: Option<(&'static str, bool)>,
    /// The columns that differ from how they start: shown, or left out.
    switched: Vec<&'static str>,
    /// The columns in the order they were dragged into; empty until then.
    placed: Vec<&'static str>,
    /// The heading that is being dragged.
    dragged: Option<&'static str>,
    order: Asked,
    /// The glyphs shown when the order was asked for.
    of: Arc<List>,
    from: Option<Rc<Value>>,
    sorted: Arc<List>,
    rows: Asked,
    edit: Option<Edit>,
    /// The cell Tab goes on to, once the engine has said which.
    next: Rc<RefCell<Option<(String, String)>>>,
    /// How far the table is scrolled sideways, from its first column on.
    side: f32,
    /// How far it can be scrolled, in a window that reads from the right: the first column stands at the end of the way there.
    way_back: Option<f32>,
}

/// The text of a cell of `column` as it shows: what comes from the glyph data in the language of the window.
fn cell_words<'a>(column: &str, text: &'a str) -> Label<'a> {
    match column {
        "script" => script(text),
        "category" | "subCategory" | "case" | "direction" | "export" => ours(text),
        "color" => labels::shown(text),
        _ => own(text),
    }
}

/// The columns that stay at the left while the table scrolls sideways: the picture and the name of the row.
const KEPT: [&str; 2] = ["char", "name"];

/// Where each column begins when the first would begin at `left` and `edge` is the left edge of what is seen. Those that
/// stay come last, so that they are drawn over the others.
fn placed(columns: &[&'static Column], mut left: f32, mut edge: f32) -> Vec<(&'static Column, f32, bool)> {
    let (mut moving, mut kept) = (Vec::new(), Vec::new());
    for column in columns {
        if KEPT.contains(&column.id) {
            let at = left.max(edge);
            edge = at + column.width;
            kept.push((*column, at, at > left));
        } else {
            moving.push((*column, left, false));
        }
        left += column.width;
    }
    moving.append(&mut kept);
    moving
}

impl Table {
    fn shows(&self, column: &Column) -> bool {
        column.first != self.switched.contains(&column.id)
    }

    fn shown(&self) -> impl Iterator<Item = &'static Column> {
        self.columns().into_iter().filter(|column| self.shows(column))
    }

    /// Every column, in the order they stand in.
    fn columns(&self) -> Vec<&'static Column> {
        let mut columns: Vec<&Column> = COLUMNS.iter().collect();
        let place = |column: &&Column| self.placed.iter().position(|id| *id == column.id);
        columns.sort_by_key(place);
        columns
    }

    /// Puts the dragged column before `target`, or at the end.
    fn place(&mut self, dragged: &'static str, target: Option<&'static str>) {
        let mut ids: Vec<&'static str> = self.columns().iter().map(|column| column.id).filter(|id| *id != dragged).collect();
        let at = target.and_then(|target| ids.iter().position(|id| *id == target)).unwrap_or(ids.len());
        ids.insert(at, dragged);
        self.placed = ids;
    }

    /// The glyphs of `list` in the order of the column that sorts.
    pub(crate) fn sorted(&mut self, ui: &Ui, cx: &Cx<'_>, list: Arc<List>) -> Arc<List> {
        let (Some((column, ascending)), Some(master)) = (self.sort, cx.master()) else {
            self.from = None;
            return list;
        };
        if !Arc::ptr_eq(&self.of, &list) {
            self.of = list.clone();
            self.order.forget();
        }
        let params = json!({ "query": query(&cx.stand.overview, master), "sort": { "column": column, "ascending": ascending }, "master": master });
        let Some(answer) = self.order.get(ui, cx, "fontView.visibleGlyphs", &params) else { return list };
        if self.from.as_ref().is_none_or(|from| !Rc::ptr_eq(from, &answer.value)) {
            let listed = answer.get("glyphs").and_then(Value::as_array);
            // The engine doesn't know what the window's own filters leave out.
            let shown = listed.into_iter().flatten().filter_map(Value::as_str).filter(|name| list.place(name).is_some());
            self.sorted = Arc::new(List::new(shown.map(str::to_owned).collect()));
            self.from = Some(answer.value);
        }
        self.sorted.clone()
    }

    /// The text of the cells of `names`.
    fn lines(&mut self, ui: &Ui, cx: &Cx<'_>, names: &[&str], master: &str) -> HashMap<String, Line> {
        if names.is_empty() {
            return HashMap::new();
        }
        let columns: Vec<&str> = self.shown().map(|column| column.id).filter(|id| *id != "char").collect();
        let params = json!({ "glyphs": names, "columns": columns, "master": master });
        let Some(answer) = self.rows.get(ui, cx, "fontView.listRows", &params) else { return HashMap::new() };
        let ids: Vec<&str> =
            answer.get("columns").and_then(Value::as_array).into_iter().flatten().filter_map(|column| column.get("id")?.as_str()).collect();
        let line = |row: &Value| {
            let texts = row.get("cells")?.as_array()?.iter().map(|cell| cell.as_str().unwrap_or("").to_owned());
            let derived = row.get("derived").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
            let cells = ids.iter().map(|id| (*id).to_owned()).zip(texts).collect();
            Some((row.get("glyph")?.as_str()?.to_owned(), Line { cells, derived }))
        };
        answer.get("rows").and_then(Value::as_array).into_iter().flatten().filter_map(line).collect()
    }

    /// Goes on to the next cell with a text in the row, or to the one before. A glyph that was renamed is found by what was
    /// typed.
    fn go_on(&self, cx: &Cx<'_>, name: &str, column: &'static str, typed: String, forward: bool) {
        let columns: Vec<&str> = self.shown().map(|column| column.id).collect();
        let (name, next) = (name.to_owned(), Rc::clone(&self.next));
        cx.look(move |session, _, _| {
            let there = session.font().is_ok_and(|font| font.glyph(&name).is_some());
            let glyph = if there { name } else { typed };
            let params = json!({ "column": column, "glyph": glyph, "direction": if forward { "tab" } else { "backtab" }, "columns": columns });
            let answer = session.query("fontView.nextCell", &params).unwrap_or_default();
            let word = |key: &str| answer.get(key).and_then(Value::as_str).map(str::to_owned);
            *next.borrow_mut() = word("glyph").zip(word("column"));
            None
        });
    }

    /// Opens the cell Tab goes on to.
    fn follow_tab(&mut self) {
        let Some((glyph, column)) = self.next.take() else { return };
        if let Some(column) = COLUMNS.iter().find(|own| own.id == column) {
            self.edit = Some(Edit { glyph, column: column.id, editor: Asked::default(), text: None });
        }
    }

    fn sort_by(&mut self, column: &'static str) {
        self.sort = match self.sort {
            // The position is the order of the font.
            _ if column == "id" => None,
            Some((now, ascending)) if now == column => Some((column, !ascending)),
            _ => Some((column, true)),
        };
    }

    fn headings(&mut self, ui: &mut Ui, rect: Rect) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.frame);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
        let way = Way::of(rect);
        let mut left = rect.left() - self.side;
        let mut switch = None;
        let mut sort = None;
        // Where the dragged heading would stand: the edge, and the column that follows.
        let mut target = (f32::INFINITY, None, 0.0);
        let pointer = ui.input(|input| input.pointer.interact_pos()).map(|at| way.pos(at));
        let mut let_go = false;
        let clip = ui.clip_rect().intersect(rect);
        let mut inner = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("headings"));
        inner.set_clip_rect(clip);
        let columns: Vec<&'static Column> = self.shown().collect();
        left += columns.iter().map(|column| column.width).sum::<f32>();
        for (column, at, over) in placed(&columns, rect.left() - self.side, rect.left()) {
            let counted = Rect::from_min_size(pos2(at, rect.top()), vec2(column.width, rect.height()));
            let own = way.rect(counted);
            if over {
                inner.painter().rect_filled(own, 0.0, look.frame);
            }
            let response = inner.interact(own.intersect(rect), inner.scope_id().with(column.id), Sense::click_and_drag());
            if response.drag_started_by(egui::PointerButton::Primary) {
                self.dragged = Some(column.id);
            }
            let_go |= response.drag_stopped();
            let far = pointer.map_or(f32::INFINITY, |at| (at.x - counted.left()).abs());
            if far < target.0 {
                target = (far, Some(column.id), counted.left());
            }
            if response.hovered() || self.dragged == Some(column.id) {
                inner.painter().rect_filled(own, 0.0, look.hover);
            }
            let sorted = self.sort.filter(|(by, _)| *by == column.id);
            let align = if column.number { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            let mut words = counted.shrink2(vec2(PAD, 0.0));
            if let Some((_, ascending)) = sorted {
                let at = pos2(counted.right() - 7.0, counted.center().y);
                icons::paint(inner.painter(), way.pos(at), if ascending { "chevron-up" } else { "chevron-down" }, 9.0, look.text);
                words.set_right(words.right() - 12.0);
            }
            let color = if sorted.is_some() { look.text } else { look.quiet };
            words_in(&inner, way.rect(words), column.label, FontId::proportional(size::SMALL), color, align);
            if response.clicked() {
                sort = Some(column.id);
            }
            context_menu(&mut inner, &response, "Heading of a table", |ui| {
                for column in self.columns() {
                    if menu_check(ui, column.label, Some(self.shows(column))) {
                        switch = Some(column.id);
                    }
                }
            });
        }
        if pointer.is_some_and(|at| (at.x - left).abs() < target.0) {
            target = (0.0, None, left);
        }
        if let Some(dragged) = self.dragged {
            inner.painter().vline(way.x(target.2), rect.y_range(), egui::Stroke::new(2.0, look.hold));
            if let_go || !inner.input(|input| input.pointer.primary_down()) {
                self.dragged = None;
                if let_go && target.1 != Some(dragged) {
                    self.place(dragged, target.1);
                }
            }
        }
        if let Some(column) = sort {
            self.sort_by(column);
        }
        if let Some(column) = switch {
            match self.switched.iter().position(|own| *own == column) {
                Some(at) => {
                    self.switched.remove(at);
                }
                None => self.switched.push(column),
            }
        }
    }
}

impl Glyphs {
    pub(crate) fn table(&mut self, ui: &mut Ui, page: Rect, cx: &Cx<'_>, list: &List) {
        let Some(doc) = cx.doc() else { return };
        let Some(master) = cx.master() else { return };
        self.table.follow_tab();
        let (head, body) = page.split_top_bottom_at_y(page.top() + size::control());
        let width: f32 = self.table.shown().map(|column| column.width).sum();
        self.page_rows = ((body.height() / size::row(ROW)).floor() as usize).max(1);

        let mut area = ScrollArea::both().auto_shrink(false);
        let way_back = way::from_right().then(|| (width - body.width()).max(0.0));
        if way_back != self.table.way_back {
            self.table.way_back = way_back;
            area = area.horizontal_scroll_offset(way_back.map_or(self.table.side, |all| (all - self.table.side).max(0.0)));
        }
        if let Some(place) = self.place_to_reveal(cx, list) {
            let top = place as f32 * size::row(ROW);
            if top < self.offset {
                area = area.vertical_scroll_offset(top);
            } else if top + size::row(ROW) > self.offset + body.height() {
                area = area.vertical_scroll_offset((top + size::row(ROW) - body.height()).max(0.0));
            }
        }
        // What is wider than the page grows to the right, where the scroll area counts it; each row turns by itself.
        let across = egui::Layout::top_down(egui::Align::Min);
        let mut inner = ui.new_child(UiBuilder::new().max_rect(body).id_salt("table").layout(across));
        inner.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let output = area.show_rows(&mut inner, size::row(ROW), list.len(), |ui, seen| {
            let names: Vec<&str> =
                list.names.iter().skip(seen.start).take(seen.len()).map(String::as_str).filter(|name| doc.font.glyph(name).is_some()).collect();
            let lines = self.table.lines(ui, cx, &names, master);
            let marks = self.marks.of(ui, cx, &names, master);
            for name in list.names.iter().skip(seen.start).take(seen.len()) {
                let (line, _) = ui.allocate_exact_size(vec2(width.max(ui.available_width()), size::row(ROW)), Sense::hover());
                let to_review = marks.get(name.as_str()).is_some_and(review::is_to_review);
                self.line(ui, line, cx, list, name, lines.get(name.as_str()), to_review, master);
            }
        });
        self.offset = output.state.clamped_offset().y;
        let side = output.state.clamped_offset().x;
        self.table.side = way_back.map_or(side, |all| all - side);
        self.table.headings(ui, head);
    }

    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, ui: &mut Ui, rect: Rect, cx: &Cx<'_>, list: &List, name: &str, line: Option<&Line>, to_review: bool, master: &str) {
        let Some(doc) = cx.doc() else { return };
        let Some(glyph) = doc.font.glyph(name) else { return };
        let look = Look::of(ui);
        let chosen = cx.stand.picked.contains(name);
        let response = ui.interact(rect, ui.scope_id().with(name), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, name));
        if chosen {
            ui.painter().rect_filled(rect, 0.0, look.chosen);
        } else if response.hovered() {
            ui.painter().rect_filled(rect, 0.0, look.hover);
        }
        let pointer = response.interact_pointer_pos();
        let mut under = None;
        let mut picture = Rect::NOTHING;
        let mut on_ring = false;
        let columns: Vec<&'static Column> = self.table.shown().collect();
        let way = Way::of(rect);
        for (column, at, over) in placed(&columns, rect.left(), way.rect(ui.clip_rect()).left()) {
            let counted = Rect::from_min_size(pos2(at, rect.top()), vec2(column.width, rect.height()));
            let own = way.rect(counted);
            // It covers what has scrolled under it.
            if over {
                ui.painter().rect_filled(own, 0.0, look.paper);
                if chosen {
                    ui.painter().rect_filled(own, 0.0, look.chosen);
                } else if response.hovered() {
                    ui.painter().rect_filled(own, 0.0, look.hover);
                }
            }
            if pointer.is_some_and(|at| own.contains(at)) {
                under = Some(column.id);
            }
            if column.id == "char" {
                picture = own;
                let place = Rect::from_center_size(own.center(), vec2(own.width(), ROW)).shrink(1.0);
                if !color_letters::colored_in(ui.painter(), doc, (name, master), place, look.ink) {
                    cx.letters.paint_in(ui.painter(), doc, name, master, place, look.ink);
                }
                if to_review {
                    let at = way.pos(counted.right_bottom() + vec2(-6.0, -6.0));
                    review_ring(ui.painter(), at, &look);
                    on_ring = ui.rect_contains_pointer(Rect::from_center_size(at, vec2(12.0, 12.0)));
                }
                continue;
            }
            if self.table.edit.as_ref().is_some_and(|edit| edit.glyph == name && edit.column == column.id) {
                self.edit_cell(ui, own, cx, name, master);
                continue;
            }
            let Some(line) = line else { continue };
            let text = cell_words(column.id, line.cells.get(column.id).map_or("", String::as_str));
            let derived = line.derived.iter().any(|id| id == column.id);
            let align = if column.number { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            let color = if derived { look.quiet } else { look.text };
            words_in(ui, own.shrink2(vec2(PAD, 0.0)), text, FontId::proportional(size::WORDS), color, align);
        }
        let response = if on_ring { response.on_hover_text(t(TO_REVIEW)) } else { response };
        if response.double_clicked() && pointer.is_some_and(|at| picture.contains(at)) {
            self.table.edit = None;
            self.open(name, cx, list);
        } else if response.clicked() {
            let plain = ui.input(|input| !input.modifiers.command && !input.modifiers.shift);
            let cell = under.filter(|id| !matches!(*id, "id" | "char" | "lastChanged"));
            match cell.filter(|_| chosen && plain && !glyph.info.locked) {
                Some("export") => cx.run("glyph.setExport", json!({ "glyphs": *self.edited(cx, name), "export": !glyph.export })),
                Some(column) => self.table.edit = Some(Edit { glyph: name.to_owned(), column, editor: Asked::default(), text: None }),
                None => {
                    self.table.edit = None;
                    self.choose(ui, name, cx, list);
                }
            }
        }
        if response.secondary_clicked() && !chosen {
            self.pick_one(name, cx);
        }
        context_menu(ui, &response, "Glyph cell", |ui| self.cell_menu(ui, cx, list));
    }

    /// The glyphs an edit in the row of `name` changes: all selected ones when it is one of them.
    fn edited(&self, cx: &Cx<'_>, name: &str) -> Rc<Vec<String>> {
        if cx.stand.picked.contains(name) { acting::chosen(cx) } else { Rc::new(vec![name.to_owned()]) }
    }

    /// The field or the choices in the place of a cell. Return or a choice takes it, Esc leaves the cell as it was.
    fn edit_cell(&mut self, ui: &mut Ui, rect: Rect, cx: &Cx<'_>, name: &str, master: &str) {
        let glyphs = self.edited(cx, name);
        let Some(edit) = &mut self.table.edit else { return };
        let column = edit.column;
        let several = if glyphs.len() > 1 { cx.stand.picked.version() } else { 0 };
        let about = format!("{column} {master} {name} {several}");
        let params = || json!({ "column": column, "glyphs": *glyphs, "master": master });
        let Some(answer) = edit.editor.get_about(ui, cx, "fontView.cellEditor", about, params) else { return };
        let current = answer.get("current").and_then(Value::as_str).unwrap_or("");
        let set = |text: &str| cx.run("fontView.setCell", json!({ "glyphs": *glyphs, "column": column, "text": text, "master": master }));
        match answer.get("kind").and_then(Value::as_str) {
            Some("text") => {
                let text = edit.text.get_or_insert_with(|| current.to_owned());
                let Some(ended) = field_in_place(ui, rect, "Cell", text) else { return };
                if ended != Typed::Left && text != current {
                    set(text);
                }
                let typed = std::mem::take(text);
                self.table.edit = None;
                if matches!(ended, Typed::Next | Typed::Previous) {
                    self.table.go_on(cx, name, column, typed, ended == Typed::Next);
                }
            }
            Some("choice") => {
                let choices: Vec<(&str, String)> = answer
                    .get("choices")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|choice| Some((choice.get("value")?.as_str()?, choice.get("label")?.as_str()?.to_owned())))
                    .collect();
                let now = choices.iter().position(|(value, _)| *value == current).unwrap_or(0);
                // The choice for no color is the app's.
                let shown = |(value, label): &(&str, String)| {
                    let word = if column == "color" && value.parse::<u8>().is_err() { ours(label) } else { cell_words(column, label) };
                    word.whole()
                };
                let labels: Vec<Label<'static>> = choices.iter().map(shown).collect();
                let mut cell = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("cell.choice"));
                // A color's value is its number; the choice for none has no circle.
                let at = if column == "color" {
                    let rows: Vec<Row> = labels.iter().map(|label| Row { name: label.shown().to_owned(), ..Row::default() }).collect();
                    let paint = |painter: &Painter, at: usize, place: Rect| {
                        if let Some(index) = choices.get(at).and_then(|(value, _)| value.parse().ok()) {
                            glyphcraft_kit::labels::paint(painter, place.center(), label_color(ColorLabel::Index(index)));
                        }
                    };
                    choose_label(&mut cell, "Color", now, &rows, rect.width(), &paint)
                } else {
                    pick(&mut cell, "glyphs.choice", now, &labels, rect.width())
                };
                if let Some(at) = at {
                    if let Some((value, _)) = choices.get(at) {
                        set(value);
                    }
                    self.table.edit = None;
                }
            }
            _ => self.table.edit = None,
        }
    }
}
