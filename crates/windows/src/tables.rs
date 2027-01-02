//! 22.2.7 Tables: what a finished font holds. The tables at the left by plain names, at the right the chosen one as a person
//! reads it, with glyphs where it is about glyphs, or every value as it stands in the file. A second file stands beside the
//! first.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use egui::{Align, Align2, FontId, Layout, Rect, RichText, ScrollArea, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{Face, button, icon_button, icon_toggle, list_row, search, words_as_in, words_in};
use glyphcraft_kit::engine::LastExport;
use glyphcraft_kit::menu::{menu_line, menu_row, menu_words};
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, Value, Way, fill, gap, json, own, size, t, told, way};

mod asked;
mod names;
mod rows;
mod tree;
mod views;

use asked::{Ask, Got};

/// The width of the list of tables, and in a narrow window.
const LIST: f32 = 236.0;
const LIST_NARROW: f32 = 196.0;
/// The items of one page of a view, and the files remembered.
const PAGE: usize = 200;
const RECENT: usize = 10;

thread_local! {
    /// The files looked into since the program started, the last first.
    static RECENTLY: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// A file and the font chosen in it.
#[derive(Clone, PartialEq)]
struct Shown {
    path: PathBuf,
    face: usize,
}

#[derive(Default)]
struct Files {
    first: Option<Shown>,
    second: Option<Shown>,
}

#[derive(Default)]
pub struct Tables {
    files: Rc<RefCell<Files>>,
    table: String,
    raw: bool,
    find: String,
    differing: bool,
    /// The rows of glyphs, and the outlines asked for as they come into view.
    rows: rows::Rows,
    outlines: Ask,
    /// The records of the tree that are open.
    open: BTreeSet<String>,
    /// The first item of the page asked for.
    from: usize,
    view: Ask,
    tree: Ask,
    /// The font file of the last export, asked for while no file is shown.
    exported: Rc<RefCell<Option<PathBuf>>>,
}

impl Part for Tables {
    fn room(&self) -> Room {
        Room::Size([980.0, 560.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        dropped(ui, &self.files);
        let look = Look::of(ui);
        let all = ui.available_rect_before_wrap().expand(gap::m());
        let (first, second) = {
            let files = self.files.borrow();
            (files.first.clone(), files.second.clone())
        };
        let Some(first) = first else {
            let exported = Rc::clone(&self.exported);
            cx.work(move |session, _, _| {
                let last = session.slot::<LastExport>().and_then(|last| last.files.first().cloned());
                *exported.borrow_mut() = last;
                None
            });
            let middle = Rect::from_center_size(all.center(), vec2(420.0_f32.min(all.width()), 90.0));
            ui.scope_builder(UiBuilder::new().max_rect(middle).layout(Layout::top_down(Align::Center)), |ui| {
                ui.label(RichText::new(t("Choose a font file (.ttf, .otf, .woff2)")).size(size::WORDS).color(look.quiet));
                if button(ui, "Choose File…") {
                    choose(cx, Rc::clone(&self.files), false);
                }
                let last = self.exported.borrow().clone();
                if let Some(last) = last {
                    let name = last.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                    if button(ui, fill!("Show {name}, Exported Last", name)) {
                        set(&self.files, false, &last);
                        ui.ctx().request_repaint();
                    }
                }
            });
            return;
        };

        let asked = self.asked(&first, second.as_ref());
        let got = self.view.get(ui, cx, "tables.view", &asked);
        let width = if all.width() < 760.0 { LIST_NARROW } else { LIST };
        let way = Way::of(all);
        let edge = all.left() + width;
        let left = way.rect(Rect::from_min_size(all.min, vec2(width, all.height())));
        let right = way.rect(Rect::from_min_max(pos2(edge + gap::l(), all.top() + gap::m()), all.max - vec2(gap::l(), 0.0)));
        ui.painter().rect_filled(left, 0.0, look.band);
        ui.painter().vline(way.x(edge), left.y_range(), look.rule());

        if let Some(got) = got.as_deref() {
            self.list(ui, left, got);
        }
        ui.scope_builder(UiBuilder::new().max_rect(right).layout(way::layout(Layout::top_down(Align::Min))), |ui| {
            ui.set_clip_rect(right.expand(2.0).intersect(ui.clip_rect()));
            self.bar(ui, cx, &first, second.as_ref(), got.as_deref());
            ui.add_space(gap::s());
            let Some(got) = got.as_deref() else { return };
            let answer = match &got.answer {
                Ok(answer) => answer,
                Err(why) => {
                    ui.label(RichText::new(t("This is not a font that can be read.")).size(size::WORDS).color(look.warn));
                    ui.add(egui::Label::new(RichText::new(told(why)).size(size::SMALL).color(look.quiet)).wrap());
                    return;
                }
            };
            if let Some(error) = answer.get("error").and_then(Value::as_str) {
                ui.add(egui::Label::new(RichText::new(told(error)).size(size::WORDS).color(look.warn)).truncate());
            }
            // An answer about the table chosen before is not drawn.
            if got.params.get("table").and_then(Value::as_str) != Some(self.table.as_str()) {
                return;
            }
            let kind = answer.get("view").and_then(Value::as_str).unwrap_or_default();
            // A table that could not be read has its message and nothing else, unless every value is asked for.
            if !self.raw && kind == "raw" && answer.get("error").is_some() {
                return;
            }
            if self.raw || kind == "raw" {
                let asked = self.tree_asked(&first, second.as_ref());
                let rows = self.tree.get(ui, cx, "tables.tree", &asked);
                tree::show(ui, rows.as_deref().filter(|rows| rows.params.get("table") == asked.get("table")), &self.find, &mut self.open);
            } else {
                let looked = views::Looked { got, two: second.is_some(), table: &self.table };
                if let Some(from) = views::show(ui, &looked, &mut self.rows) {
                    self.from = from / PAGE * PAGE;
                }
                if !self.rows.wanted().is_empty() {
                    let asked = self.about(&first, second.as_ref(), json!({ "outlines": self.rows.wanted() }));
                    if let Some(page) = self.outlines.get(ui, cx, "tables.view", &asked).filter(|page| page.params == asked) {
                        if self.rows.take(&page) {
                            ui.ctx().request_repaint();
                        }
                    }
                }
            }
        });
    }
}

impl Tables {
    /// The question for either query, with the second file when there is one.
    fn about(&self, first: &Shown, second: Option<&Shown>, mut asked: Value) -> Value {
        if let Some(map) = asked.as_object_mut() {
            map.insert("font".into(), json!(first.path));
            map.insert("face".into(), json!(first.face));
            map.insert("table".into(), json!(self.table));
            if let Some(second) = second {
                map.insert("other".into(), json!(second.path));
                map.insert("otherFace".into(), json!(second.face));
                map.insert("differing".into(), json!(self.differing));
            }
        }
        asked
    }

    fn asked(&self, first: &Shown, second: Option<&Shown>) -> Value {
        self.about(first, second, json!({ "find": self.find, "from": self.from, "count": PAGE * 2 }))
    }

    fn tree_asked(&self, first: &Shown, second: Option<&Shown>) -> Value {
        self.about(first, second, json!({ "expanded": self.open, "search": self.find, "count": 10_000 }))
    }

    /// The tables of the files at the left. Chooses the first when the one chosen is in neither.
    fn list(&mut self, ui: &mut Ui, left: Rect, got: &Got) {
        let look = Look::of(ui);
        let Some(tables) = got.answer.as_ref().ok().and_then(|answer| answer.get("tables")?.as_array()) else { return };
        let mut rows: Vec<(&str, u64)> = tables
            .iter()
            .filter_map(|table| {
                let tag = table.get("tag")?.as_str()?;
                let length = table.get("a").and_then(Value::as_u64).or_else(|| table.get("b").and_then(Value::as_u64))?;
                Some((tag, length))
            })
            .collect();
        rows.sort_by(|a, b| names::place(a.0).cmp(&names::place(b.0)).then_with(|| a.0.cmp(b.0)));
        if !rows.iter().any(|row| row.0 == self.table) {
            self.choose_table(rows.first().map_or("", |row| row.0));
            ui.ctx().request_repaint();
        }
        let area = left.shrink2(vec2(gap::s(), gap::s()));
        ui.scope_builder(UiBuilder::new().max_rect(area).layout(way::layout(Layout::top_down(Align::Min))), |ui| {
            ScrollArea::vertical().id_salt("tables").auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for &(tag, length) in &rows {
                    let chosen = tag == self.table;
                    let (rect, response) = list_row(ui, ("table", tag), chosen, 28.0);
                    let name = names::plain(tag);
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, chosen, if name.is_empty() { tag } else { t(name) }));
                    let (inner, way) = (rect.shrink2(vec2(gap::s(), 0.0)), Way::of(rect));
                    // A narrow list leaves the sizes out, for the names to be whole.
                    let sized = rect.width() > LIST_NARROW;
                    let tag_at = inner.right() - if sized { 92.0 } else { 36.0 };
                    let font = FontId::proportional(size::WORDS);
                    let named = Rect::from_min_max(inner.min, pos2(tag_at - gap::xs(), inner.bottom()));
                    let tagged = Rect::from_min_max(pos2(tag_at, inner.top()), inner.max);
                    let face = if chosen { Face::Bold } else { Face::Plain };
                    if name.is_empty() {
                        words_as_in(ui, way.rect(named), own(tag), face, size::WORDS, look.text, Align2::LEFT_CENTER);
                    } else {
                        words_as_in(ui, way.rect(named), name, face, size::WORDS, look.text, Align2::LEFT_CENTER);
                        words_in(ui, way.rect(tagged), own(tag), font, look.quiet, Align2::LEFT_CENTER);
                    }
                    if sized {
                        words_in(ui, inner, own(bytes(length)), FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
                    }
                    if response.clicked() {
                        self.choose_table(tag);
                    }
                }
            });
        });
    }

    fn choose_table(&mut self, tag: &str) {
        if self.table != tag {
            tag.clone_into(&mut self.table);
            self.forget_place();
        }
    }

    fn forget_place(&mut self) {
        self.open.clear();
        self.from = 0;
    }

    /// The row above: the files, find, and the switches.
    fn bar(&mut self, ui: &mut Ui, cx: &Cx<'_>, first: &Shown, second: Option<&Shown>, got: Option<&Got>) {
        let answer = got.and_then(|got| got.answer.as_ref().ok());
        let two = second.is_some();
        ui.horizontal(|ui| {
            ui.set_height(size::control());
            let room = ui.available_width();
            let buttons = if two { 2.0 } else { 1.0 };
            let find_width = (room * 0.2).clamp(90.0, 140.0);
            // What the files take after find and the buttons.
            let rest = room - find_width - (buttons + 1.0) * (size::control() + gap::s()) - gap::l();
            let file_width = (rest / if two { 2.0 } else { 1.0 }).clamp(90.0, 290.0);
            self.file(ui, cx, false, first, answer, file_width);
            match second {
                Some(second) => self.file(ui, cx, true, second, answer, file_width),
                None => {
                    if icon_button(ui, "plus", "Add a file to compare", true) {
                        choose(cx, Rc::clone(&self.files), true);
                    }
                }
            }
            ui.with_layout(way::from_end(Align::Center), |ui| {
                if icon_toggle(ui, "script", "Every value as it stands in the file", self.raw) {
                    self.raw = !self.raw;
                }
                if two && icon_toggle(ui, "filter", "Only what differs", self.differing) {
                    self.differing = !self.differing;
                    self.from = 0;
                }
                if search(ui, "Find", &mut self.find, false, find_width) {
                    self.from = 0;
                }
            });
        });
    }

    /// The menu of one of the two files, and the fonts of a collection beside it.
    fn file(&mut self, ui: &mut Ui, cx: &Cx<'_>, second: bool, shown: &Shown, answer: Option<&Rc<Value>>, width: f32) {
        let about = answer.and_then(|answer| answer.get("files")?.get(usize::from(second)));
        let name = shown.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let weight = about.and_then(|about| about.get("size")?.as_u64()).map(bytes).unwrap_or_default();
        let faces: Vec<&str> = about.and_then(|about| about.get("faces")?.as_array()).into_iter().flatten().filter_map(Value::as_str).collect();
        // `Some(None)` takes the file away.
        let mut picked: Option<Option<PathBuf>> = None;
        let mut other = false;
        let mut face = None;
        let recent: Vec<PathBuf> = RECENTLY.with_borrow(Clone::clone);
        ui.push_id(second, |ui| {
            menu_words(ui, if second { "Second file" } else { "File" }, own(format!("{name}   {weight}")), width, |ui| {
                for path in &recent {
                    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                    if menu_row(ui, own(&name), true) {
                        picked = Some(Some(path.clone()));
                    }
                }
                menu_line(ui);
                if menu_row(ui, "Choose File…", true) {
                    other = true;
                }
                if second && menu_row(ui, "Remove", true) {
                    picked = Some(None);
                }
            });
            if faces.len() > 1 {
                let now = faces.get(shown.face).copied().unwrap_or_default();
                menu_words(ui, "Font in the collection", own(now), width.min(160.0), |ui| {
                    for (at, name) in faces.iter().enumerate() {
                        if menu_row(ui, own(*name), true) {
                            face = Some(at);
                        }
                    }
                });
            }
        });
        if other {
            choose(cx, Rc::clone(&self.files), second);
        }
        if let Some(face) = face {
            let mut files = self.files.borrow_mut();
            if let Some(shown) = if second { files.second.as_mut() } else { files.first.as_mut() } {
                shown.face = face;
            }
            drop(files);
            self.forget_place();
            ui.ctx().request_repaint();
        }
        if let Some(path) = picked {
            match path {
                Some(path) => set(&self.files, second, &path),
                None => self.files.borrow_mut().second = None,
            }
            self.differing = false;
            self.forget_place();
            ui.ctx().request_repaint();
        }
    }
}

/// A size in bytes as the lists give it.
fn bytes(length: u64) -> String {
    match length {
        0..1024 => format!("{length} B"),
        1024..10_485_760 => format!("{} KB", length.saturating_add(512) / 1024),
        _ => format!("{} MB", length.saturating_add(524_288) / 1_048_576),
    }
}

fn set(files: &RefCell<Files>, second: bool, path: &Path) {
    RECENTLY.with_borrow_mut(|recent| {
        recent.retain(|other| other != path);
        recent.insert(0, path.to_path_buf());
        recent.truncate(RECENT);
    });
    let shown = Some(Shown { path: path.to_path_buf(), face: 0 });
    let mut files = files.borrow_mut();
    if second && files.first.is_some() {
        files.second = shown;
    } else {
        files.first = shown;
    }
}

/// Files dropped on the window: one takes the place of the first, two stand beside each other.
fn dropped(ui: &Ui, files: &RefCell<Files>) {
    let paths: Vec<PathBuf> = ui.input(|input| input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect());
    for (at, path) in paths.iter().filter(|path| !path.as_os_str().is_empty()).take(2).enumerate() {
        set(files, at > 0, path);
    }
}

fn choose(cx: &Cx<'_>, files: Rc<RefCell<Files>>, second: bool) {
    let kinds = vec![(t("Fonts").to_owned(), vec!["ttf", "otf", "ttc", "otc", "woff", "woff2"])];
    let pick = FilePick { saves: false, title: t("Choose Font").to_owned(), kinds, name: None };
    cx.pick(pick, move |_, path| {
        set(&files, second, path);
        None
    });
}
