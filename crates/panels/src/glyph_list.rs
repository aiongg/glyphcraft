//! 20.1.3 Glyphs: find a glyph and put it into the line. A double click writes it at the cursor with the Text tool, and
//! otherwise puts it in the place of the open letter.

use glyphcraft_glyphquery::closeness;
use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align, Align2, FontId, Layout, Rect, ScrollArea, Sense, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{icon_button, search, words_in};
use glyphcraft_kit::menu::context_menu;
use glyphcraft_kit::menu::{menu_button_on, menu_check};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, gap, icons, json, size};
use glyphcraft_widgets::asked::{Answer, COMPARED};
use glyphcraft_widgets::glyph_menu;
use glyphcraft_widgets::name_field::put;
use glyphcraft_widgets::offer::{self, ADD_GLYPHS, Taken};
use glyphcraft_widgets::{Asked, GlyphCell, Marks, Named, Offer, Signs};

use crate::kerning::Dragged;

/// The side of a small cell at least; the cells of a row share its width.
const CELL: f32 = 36.0;
/// The most entries of the menu.
const MOST_ENTRIES: usize = 500;

/// An entry of the sidebar, as the menu of the funnel lists it.
struct Entry {
    path: String,
    name: String,
    /// How far it stands under its parent.
    depth: usize,
}

#[derive(Default)]
pub struct GlyphList {
    typed: String,
    /// The sidebar entry whose glyphs are shown, as its place in `entries`; the first stands for all.
    entry: usize,
    entries: Vec<Entry>,
    menu: Asked,
    menu_from: Option<Rc<Value>>,
    list: Asked,
    list_from: Option<Rc<Value>>,
    names: Vec<String>,
    marks: Marks,
    /// The letter the list was last scrolled to.
    shown: Option<String>,
    /// The glyphs to add when the search finds none.
    offer: Offer,
    /// The glyph that was added from here last, or that was to be shown: marked until another letter is opened.
    added: Rc<RefCell<Option<String>>>,
}

impl Part for GlyphList {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let room = ui.available_rect_before_wrap();
        let (list, foot) = room.split_top_bottom_at_y((room.bottom() - size::FOOT).max(room.top()));
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| self.list(ui, cx));
        ui.painter().hline(foot.x_range(), foot.top() + 0.5, Look::of(ui).rule());
        let mut foot = ui.new_child(UiBuilder::new().max_rect(foot).layout(Layout::right_to_left(Align::Center)).id_salt("foot"));
        foot.add_space(gap::XS);
        if icon_button(&mut foot, "plus", "Add Glyphs\u{2026}", cx.doc().is_some()) {
            cx.open(ADD_GLYPHS);
        }
    }
}

impl GlyphList {
    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
        ui.spacing_mut().item_spacing = vec2(gap::XS, gap::S);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - size::CONTROL - gap::XS).max(0.0);
            search(ui, "Find Glyph", &mut self.typed, false, width);
            self.funnel(ui);
        });
        self.chip(ui);
        self.read(ui, cx, master);
        if self.names.is_empty() {
            if self.list_from.is_some() {
                self.nothing(ui, cx);
            }
            return;
        }

        let room = ui.available_width();
        let columns = ((room / CELL).floor() as usize).max(1);
        let side = room / columns as f32;
        let rows = self.names.len().div_ceil(columns);
        let open = cx.letter();
        let mut scroll = ScrollArea::vertical().auto_shrink(false);
        // A letter that was opened elsewhere is brought into view.
        if open.map(str::to_owned) != self.shown {
            self.shown = open.map(str::to_owned);
            *self.added.borrow_mut() = None;
            if let Some(at) = open.and_then(|open| self.names.iter().position(|name| name == open)) {
                let offset = (at / columns) as f32 * side - (ui.available_height() - side) / 2.0;
                scroll = scroll.vertical_scroll_offset(offset.max(0.0));
            }
        }
        let added = self.added.borrow().clone();
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        scroll.show_rows(ui, side, rows, |ui, seen| {
            let from = seen.start.saturating_mul(columns);
            let cells: Vec<&str> = self.names.iter().skip(from).take(seen.len().saturating_mul(columns)).map(String::as_str).collect();
            let marks = self.marks.of(ui, cx, &cells, master);
            for row in cells.chunks(columns) {
                let (place, _) = ui.allocate_exact_size(vec2(room, side), egui::Sense::hover());
                for (column, name) in row.iter().copied().enumerate() {
                    let Some(glyph) = doc.font.glyph(name) else { continue };
                    let rect = Rect::from_min_size(pos2(place.left() + column as f32 * side, place.top()), vec2(side, side));
                    let chosen = added.as_deref().or(open) == Some(name);
                    let signs = Signs::of(doc, glyph, master).with(marks.get(name));
                    let cell = GlyphCell { glyph, chosen, current: false, named: false, more: &[], nameless: false, signs };
                    let response = cell.show(ui, rect, cx, master);
                    // Onto a group of the panel Kerning.
                    response.dnd_set_drag_payload(Dragged(vec![name.to_owned()]));
                    if response.double_clicked() {
                        put(cx, vec![Named { name: name.to_owned(), in_font: true }]);
                    }
                    context_menu(ui, &response, "Glyph", |ui| glyph_menu::rows(ui, cx, name));
                }
            }
            if egui::DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx()) {
                row_drag_given_up(ui);
            }
        });
    }

    /// In the place of the cells when there are none: the glyphs known by what was typed.
    fn nothing(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let room = ui.available_rect_before_wrap();
        match self.offer.show(ui, cx, room, &self.typed, "No glyph found") {
            Some(Taken::Add(name)) => {
                self.entry = 0;
                let marked = Rc::clone(&self.added);
                cx.work(move |session, _, stand| match offer::add(session, &name) {
                    Ok(added) => {
                        marked.borrow_mut().clone_from(&added.first().cloned());
                        if !added.is_empty() {
                            stand.picked = added.into_iter().collect();
                        }
                        None
                    }
                    Err(said) => Some(said),
                });
            }
            Some(Taken::Show(name)) => {
                self.entry = 0;
                *self.added.borrow_mut() = Some(name);
            }
            None => {}
        }
    }

    /// The button right of the search field, with the menu of what can be shown.
    fn funnel(&mut self, ui: &mut Ui) {
        let (entries, entry) = (&self.entries, &mut self.entry);
        menu_button_on(ui, "filter", "Which Glyphs", *entry > 0, |ui| {
            for (at, one) in entries.iter().enumerate() {
                if menu_check(ui, &format!("{}{}", "    ".repeat(one.depth), one.name), Some(at == *entry)) {
                    *entry = at;
                }
            }
        });
    }

    /// What is chosen, as `Letter › Latin`, until a click takes it off.
    fn chip(&mut self, ui: &mut Ui) {
        let Some(chosen) = self.entries.get(self.entry).filter(|_| self.entry > 0) else { return };
        let mut names = vec![chosen.name.as_str()];
        let mut depth = chosen.depth;
        for above in self.entries.iter().take(self.entry).skip(1).rev() {
            if above.depth < depth {
                depth = above.depth;
                names.push(above.name.as_str());
            }
        }
        names.reverse();
        let text = names.join(" › ");
        let look = Look::of(ui);
        let font = FontId::proportional(size::SMALL);
        let beside = 3.0 * gap::S + size::ICON;
        let wide = ui.painter().layout_no_wrap(text.clone(), font.clone(), look.text).size().x.ceil();
        let (rect, response) = ui.allocate_exact_size(vec2((wide + beside).min(ui.available_width()), size::CONTROL), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove Filter {text}")));
        ui.painter().rect_filled(rect, size::RADIUS, if response.hovered() { look.hover } else { look.band });
        words_in(ui, rect.with_min_x(rect.left() + gap::S).with_max_x(rect.right() - beside + gap::S), &text, font, look.text, Align2::LEFT_CENTER);
        icons::paint(ui.painter(), pos2(rect.right() - gap::S - size::ICON / 2.0, rect.center().y), "close", size::ICON, look.icon);
        if response.on_hover_text("Remove Filter").clicked() {
            self.entry = 0;
        }
    }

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
            let chosen = self.entries.get(self.entry).map(|entry| entry.path.clone());
            self.entries = vec![Entry { path: String::new(), name: "All Glyphs".to_owned(), depth: 0 }];
            entries(&answer["sidebar"], 0, &mut self.entries);
            self.entry = self.entries.iter().position(|entry| Some(&entry.path) == chosen.as_ref()).unwrap_or(0);
            self.menu_from = Some(answer.value);
        }

        let path = self.entries.get(self.entry).map(|entry| entry.path.as_str()).filter(|path| !path.is_empty());
        let mut question = json!({"master": master, "knownCompatibility": true, "work": COMPARED, "entries": path.into_iter().collect::<Vec<_>>()});
        if !self.typed.trim().is_empty()
            && let Some(question) = question.as_object_mut()
        {
            question.insert("search".to_owned(), json!({"query": self.typed.trim()}));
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
            // The exact name first; the others stay in the order of the font.
            if !self.typed.trim().is_empty() {
                self.names.sort_by_key(|name| closeness(name, &self.typed).min(2));
            }
            self.list_from = Some(answer.value);
        }
    }
}

/// The entries of the sidebar as rows of a menu: path and label, a child set in under its parent. The languages of a script are
/// left out: there can be more than a thousand.
fn entries(list: &Value, depth: usize, out: &mut Vec<Entry>) {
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
            out.push(Entry { path, name: label.to_owned(), depth });
        }
        entries(&item["children"], depth + usize::from(!section), out);
    }
}
