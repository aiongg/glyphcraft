//! 22.2.7 Tables: what a finished font holds, each table as a tree.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;

use egui::{Align, FontId, Layout, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{button, list_row, search, words, words_in};
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, Value, gap, icons, json, size};
use glyphcraft_widgets::{Asked, form};

/// The width of the list of tables.
const LIST: f32 = 150.0;
/// The most rows of a tree at once.
const ROWS: u64 = 10_000;

#[derive(Default)]
pub struct Tables {
    file: Rc<RefCell<Option<PathBuf>>>,
    /// The file the rest is about.
    shown: Option<PathBuf>,
    table: String,
    open: BTreeSet<String>,
    find: String,
    list: Asked,
    tree: Asked,
}

impl Part for Tables {
    fn room(&self) -> Room {
        Room::Size([760.0, 600.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let file = self.file.borrow().clone();
        if file != self.shown {
            *self = Tables { file: Rc::clone(&self.file), shown: file.clone(), ..Tables::default() };
        }
        let look = Look::of(ui);
        ui.horizontal(|ui| {
            if button(ui, "Choose File…") {
                choose(cx, Rc::clone(&self.file));
            }
            if let Some(name) = file.as_ref().and_then(|file| file.file_name()) {
                ui.label(egui::RichText::new(name.to_string_lossy()).size(size::WORDS).color(look.quiet));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| search(ui, "Find name or value", &mut self.find, false, 200.0));
            }
        });
        let Some(file) = file else { return };
        ui.add_space(gap::S);
        let Some(answer) = self.list.get(ui, cx, "tables.list", &json!({ "font": file, "face": 0 })) else { return };
        let tables: Vec<(&str, u64)> = answer
            .pointer("/faces/0/tables")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|table| Some((table.get("tag")?.as_str()?, table.get("length").and_then(Value::as_u64).unwrap_or(0))))
            .collect();
        if tables.is_empty() {
            ui.label(egui::RichText::new("This is not a font that can be read.").size(size::WORDS).color(look.warn));
            return;
        }
        if !tables.iter().any(|table| table.0 == self.table) {
            self.table = tables.first().map_or_else(String::new, |table| table.0.to_owned());
        }
        let height = form::listing_room(ui, 0.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(LIST, height), Layout::top_down(Align::Min), |ui| {
                ui.set_width(LIST);
                egui::ScrollArea::vertical().id_salt("tables").max_height(height).show(ui, |ui| {
                    for &(tag, length) in &tables {
                        let chosen = tag == self.table;
                        let (rect, response) = list_row(ui, ("table", tag), chosen, size::CONTROL);
                        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, chosen, tag));
                        words(ui, rect, tag, if chosen { look.hold } else { look.text });
                        let bytes = if length < 1024 { format!("{length} B") } else { format!("{} KB", length / 1024) };
                        words_in(
                            ui,
                            rect.shrink2(vec2(gap::S, 0.0)),
                            &bytes,
                            FontId::proportional(size::SMALL),
                            look.quiet,
                            egui::Align2::RIGHT_CENTER,
                        );
                        if response.clicked() && !chosen {
                            self.table = tag.to_owned();
                            self.open.clear();
                        }
                    }
                });
            });
            let (rule, _) = ui.allocate_exact_size(vec2(gap::L, height), Sense::hover());
            ui.painter().vline(rule.center().x, rule.y_range(), look.rule());
            ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::top_down(Align::Min), |ui| self.tree(ui, cx, &file));
        });
    }
}

impl Tables {
    fn tree(&mut self, ui: &mut Ui, cx: &Cx<'_>, file: &PathBuf) {
        let asked = json!({ "font": file, "face": 0, "table": self.table, "expanded": self.open, "search": self.find, "count": ROWS });
        let Some(answer) = self.tree.get(ui, cx, "tables.tree", &asked) else { return };
        let look = Look::of(ui);
        if let Some(why) = answer.get("error").and_then(Value::as_str) {
            ui.label(egui::RichText::new(why).size(size::WORDS).color(look.warn));
        }
        let rows: Vec<&Value> = answer.get("rows").and_then(Value::as_array).into_iter().flatten().collect();
        if rows.is_empty() {
            let why = if self.find.is_empty() { "The bytes of this table have no names here." } else { "Nothing found." };
            ui.label(egui::RichText::new(why).size(size::WORDS).color(look.quiet));
            return;
        }
        egui::ScrollArea::vertical().id_salt(("tree", &self.table)).auto_shrink(false).show_rows(ui, size::CONTROL, rows.len(), |ui, seen| {
            for row in rows.iter().take(seen.end).skip(seen.start) {
                let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default();
                let flag = |key: &str| row.get(key).and_then(Value::as_bool) == Some(true);
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text("name")));
                if response.hovered() {
                    ui.painter().rect_filled(rect, size::RADIUS, look.hover);
                }
                let depth = row.get("depth").and_then(Value::as_u64).unwrap_or(0).min(40) as f32;
                let left = rect.left() + depth * gap::L;
                if flag("hasChildren") {
                    let arrow = if flag("open") { "chevron-down" } else { "chevron-right" };
                    icons::paint(ui.painter(), pos2(left + size::ICON / 2.0, rect.center().y), arrow, 12.0, look.icon);
                }
                let start = left + size::ICON + gap::XS;
                let middle = (rect.left() + rect.width() * 0.5).max(start + 80.0);
                words(ui, egui::Rect::from_min_max(pos2(start, rect.top()), pos2(middle - gap::S, rect.bottom())), text("name"), look.text);
                words(ui, egui::Rect::from_min_max(pos2(middle, rect.top()), rect.max), text("value"), look.quiet);
                if response.clicked() && flag("hasChildren") {
                    let path = text("path");
                    if !self.open.remove(path) {
                        self.open.insert(path.to_owned());
                    }
                }
            }
        });
    }
}

fn choose(cx: &Cx<'_>, file: Rc<RefCell<Option<PathBuf>>>) {
    let kinds = vec![("Fonts".to_owned(), vec!["ttf", "otf", "ttc", "otc", "woff", "woff2"])];
    let pick = FilePick { saves: false, title: "Choose Font".to_owned(), kinds, name: None };
    cx.pick(pick, move |_, path| {
        *file.borrow_mut() = Some(path.to_path_buf());
        None
    });
}
