//! 7.1.8, the page *Languages* of Features: which languages share a form of a letter, which have their own, and which lack one.

use std::collections::BTreeMap;
use std::rc::Rc;

use egui::{Align, Align2, FontId, Layout, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{check, icon_button, search, words, words_in};
use glyphcraft_kit::engine::features::auto::split_locl;
use glyphcraft_kit::engine::model::{Font, Shape};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Cx, Front, Label, Look, Way, fill, gap, json, own, size, way};
use glyphcraft_widgets::finder::Finder;

use crate::languages;
use crate::sheet::Hand;

/// The languages whose forms have names of their own: the letter, the languages, and the glyphs that can be the form, the usual
/// one first.
const KNOWN: &[(&str, &[&str], &[&str])] = &[
    ("i", &["TRK", "AZE", "CRT", "KAZ", "TAT"], &["idotaccent", "i.TRK", "i.loclTRK"]),
    ("Scedilla", &["ROM", "MOL"], &["Scommaaccent"]),
    ("scedilla", &["ROM", "MOL"], &["scommaaccent"]),
    ("Tcedilla", &["ROM", "MOL"], &["Tcommaaccent"]),
    ("tcedilla", &["ROM", "MOL"], &["tcommaaccent"]),
];
const NAME: f32 = 130.0;
const CELL: f32 = 92.0;
const HIGH: f32 = 68.0;
const WORDS: f32 = 18.0;

#[derive(Clone, PartialEq, Eq)]
enum Cell {
    /// The language has no form, and the letter is the normal one.
    Normal,
    /// A form of its own: this glyph.
    Own(String),
    /// This glyph is made of another one and nothing else.
    Same(String, String),
    /// This glyph is there and nothing is drawn in it.
    Empty(String),
    /// The font lacks the glyph.
    Missing(&'static str),
}

struct Row {
    letter: String,
    character: Option<char>,
    cells: Vec<Cell>,
}

/// How many languages have a column.
pub fn languages(font: &Font) -> usize {
    make(font, &[], "").columns.iter().map(Vec::len).sum()
}

/// The languages of a column have the same forms everywhere.
struct Table {
    columns: Vec<Vec<String>>,
    rows: Vec<Row>,
}

#[derive(Default)]
pub struct Forms {
    query: String,
    lacking: bool,
    /// Languages that were added and have no form yet.
    added: Vec<String>,
    language: Finder,
    /// The table of one state of the font with these added languages, and the letter searched for.
    made: Option<((u64, u64, Vec<String>, String), Rc<Table>)>,
    /// How far the table is scrolled sideways, from its first column on.
    slid: f32,
    /// How far it can be scrolled, in a window that reads from the right: the first column stands at the end of the way there.
    way_back: Option<f32>,
}

impl Forms {
    /// Searches for a letter, among all of them.
    pub fn find(&mut self, letter: String) {
        (self.query, self.lacking) = (letter, false);
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
        let (Some(doc), Some(font)) = (cx.doc(), cx.font()) else { return };
        let Some(master) = font.masters.first().map(|master| master.id.as_str()) else { return };
        let look = Look::of(ui);
        let mut add = false;
        ui.horizontal(|ui| {
            search(ui, "Character or Glyph Name", &mut self.query, false, 220.0);
            if let Some(on) = check(ui, "Only Missing Forms", self.lacking) {
                self.lacking = on;
            }
            add = icon_button(ui, "plus", "Add a language", true);
        });
        ui.add_space(gap::s());
        let key = (doc.id, doc.revision, self.added.clone(), self.query.trim().to_owned());
        let table = match &self.made {
            Some((of, table)) if *of == key => Rc::clone(table),
            _ => {
                let table = Rc::new(make(font, &self.added, &key.3));
                self.made = Some((key, Rc::clone(&table)));
                table
            }
        };
        if add {
            self.language.open(ui);
        }
        if self.language.is_open() {
            let taken: Vec<&str> = table.columns.iter().flatten().map(String::as_str).collect();
            if let Some(tag) = self.language.show(ui, "Add a language", &languages::choices(&taken)) {
                self.added.push(tag);
            }
        }
        let rows: Vec<&Row> = table.rows.iter().filter(|row| !self.lacking || row.cells.iter().any(is_lacking)).collect();
        if rows.is_empty() || table.columns.is_empty() {
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
            let sentence = match () {
                () if self.lacking => "No form is missing.",
                () if !self.query.trim().is_empty() && table.rows.is_empty() => "The font has no such letter.",
                () => "Add a language with +, then search for the letter that gets another form.",
            };
            return words(ui, place, sentence, look.quiet);
        }
        self.heads(ui, &table);
        let wide = NAME + CELL * (table.columns.len() + 1) as f32;
        let mut area = ScrollArea::both().auto_shrink(false);
        let way_back = way::from_right().then(|| (wide - ui.available_width()).max(0.0));
        if way_back != self.way_back {
            self.way_back = way_back;
            area = area.horizontal_scroll_offset(way_back.map_or(self.slid, |all| (all - self.slid).max(0.0)));
        }
        let show = |ui: &mut Ui, range: std::ops::Range<usize>| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let left = ui.max_rect().left();
            for row in rows.get(range).unwrap_or_default() {
                let (line, _) = ui.allocate_exact_size(vec2(wide.max(ui.available_width()), HIGH), Sense::hover());
                let (way, rect) = (Way::of(line), line.with_max_x(line.left() + wide));
                ui.painter().hline(way.rect(rect).x_range(), rect.bottom(), look.rule());
                let name = Rect::from_min_size(rect.min, vec2(NAME - gap::s(), HIGH));
                let upper = Rect::from_min_max(name.min, pos2(name.right(), name.center().y));
                let shown = row.character.map_or_else(String::new, |c| c.to_string());
                words_in(ui, way.rect(upper), own(shown), FontId::proportional(size::WORDS), look.text, Align2::LEFT_BOTTOM);
                let lower = Rect::from_min_max(pos2(name.left(), name.center().y), name.max);
                words_in(ui, way.rect(lower), own(&row.letter), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_TOP);
                let place = |column: usize| {
                    let counted = Rect::from_min_size(pos2(rect.left() + NAME + CELL * column as f32, rect.top()), vec2(CELL, HIGH));
                    way.rect(counted.shrink(2.0))
                };
                let draw = |ui: &Ui, place: Rect, glyph: &str, color| {
                    let picture = Rect::from_min_max(place.min, pos2(place.right(), place.bottom() - WORDS));
                    cx.letters.paint_in(ui.painter(), doc, glyph, master, picture, color);
                };
                draw(ui, place(0), &row.letter, look.text);
                for (at, cell) in row.cells.iter().enumerate() {
                    let tag = table.columns.get(at).and_then(|tags| tags.first()).map(String::as_str).unwrap_or_default();
                    ui.push_id((&row.letter, tag), |ui| {
                        self.cell(ui, cx, hand, place(at + 1), row, cell, tag, &draw);
                    });
                }
            }
            left
        };
        // What is wider than the page grows to the right, where the scroll area counts it; each row turns by itself.
        let out = ui.with_layout(Layout::top_down(Align::Min), |ui| area.show_rows(ui, HIGH, rows.len(), show)).inner;
        let side = out.inner_rect.left() - out.inner;
        self.slid = way_back.map_or(side, |all| all - side);
    }

    /// The names of the languages; they stay in view.
    fn heads(&self, ui: &mut Ui, table: &Table) {
        let look = Look::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
        let way = Way::of(rect);
        ui.scope(|ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(rect));
            let place = |at: usize| {
                let left = rect.left() + NAME + CELL * at as f32 - self.slid;
                way.rect(Rect::from_min_size(pos2(left, rect.top()), vec2(CELL - gap::xs(), size::control())))
            };
            words_in(ui, place(0), "Normal", FontId::proportional(size::SMALL), look.quiet, Align2::CENTER_CENTER);
            for (at, tags) in table.columns.iter().enumerate() {
                let names: Vec<Label<'_>> = tags.iter().map(|tag| languages::shown(tag)).collect();
                let names: Vec<&str> = names.iter().map(Label::shown).collect();
                let first = names.first().copied().unwrap_or_default();
                let more = names.len().saturating_sub(1);
                let title = if more == 0 { first.to_owned() } else { format!("{first} + {more}") };
                words_in(ui, place(at + 1), own(title), FontId::proportional(size::SMALL), look.text, Align2::CENTER_CENTER);
                ui.interact(place(at + 1), ui.scope_id().with(at), Sense::hover()).on_hover_text(names.join(", "));
            }
        });
        let end = (rect.left() + NAME + CELL * (table.columns.len() + 1) as f32 - self.slid).min(rect.right());
        ui.painter().hline(way.rect(rect.with_max_x(end)).x_range(), rect.bottom(), look.rule());
    }

    #[allow(clippy::too_many_arguments)]
    fn cell(
        &self,
        ui: &mut Ui,
        cx: &Cx<'_>,
        hand: &Hand,
        place: Rect,
        row: &Row,
        cell: &Cell,
        tag: &str,
        draw: &dyn Fn(&Ui, Rect, &str, egui::Color32),
    ) {
        let look = Look::of(ui);
        let response = ui.interact(place, ui.scope_id().with("cell"), Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(place, size::RADIUS, look.hover);
        }
        let language = languages::shown(tag);
        let (glyph, said, ink) = match cell {
            Cell::Normal => (None, own(""), look.quiet),
            Cell::Own(glyph) => (Some(glyph.as_str()), own(""), look.text),
            Cell::Same(glyph, of) if *of == row.letter => (Some(glyph.as_str()), Label::from("as Normal"), look.quiet),
            Cell::Same(glyph, of) => {
                let with = split_locl(of).map_or_else(|| own(of), |(_, tag)| languages::shown(tag));
                (Some(glyph.as_str()), fill!("as {with}", with), look.quiet)
            }
            Cell::Empty(glyph) => (Some(glyph.as_str()), Label::from("Not Drawn"), look.warn),
            Cell::Missing(_) => (None, Label::from("Missing"), look.warn),
        };
        if !matches!(cell, Cell::Missing(_)) {
            draw(ui, place, glyph.unwrap_or(&row.letter), if matches!(cell, Cell::Own(_) | Cell::Same(..)) { look.text } else { look.quiet });
        }
        let under = Rect::from_min_max(pos2(place.left(), place.bottom() - WORDS), place.max);
        words_in(ui, under, said, FontId::proportional(size::SMALL), ink, Align2::CENTER_CENTER);
        let new = match cell {
            Cell::Missing(name) => Some(((*name).to_owned(), "glyph.addGlyphs", json!({"text": name}))),
            Cell::Normal => {
                let suffix = format!("locl{tag}");
                Some((format!("{}.{suffix}", row.letter), "glyph.duplicateGlyph", json!({"glyphs": [row.letter], "suffix": suffix})))
            }
            _ => None,
        };
        let mut add = false;
        // The + stands there as long as the pointer is in the cell.
        if new.is_some() && ui.rect_contains_pointer(place) {
            let corner = Rect::from_min_size(pos2(place.right() - size::control(), place.top()), vec2(size::control(), size::control()));
            let corner = Way::of(place).rect(corner);
            let tip = fill!("Add a form for {language}", language);
            add = ui.scope_builder(egui::UiBuilder::new().max_rect(corner), |ui| icon_button(ui, "plus", tip, true)).inner;
        }
        let open = |glyph: &str| {
            let glyph = glyph.to_owned();
            cx.desk(move |desk, stand| {
                if let Some(tab) = desk.open(&[glyph]) {
                    stand.front = Front::Tab(tab);
                }
            });
        };
        let name = glyph.unwrap_or(&row.letter);
        if response.double_clicked() {
            open(name);
        }
        context_menu(ui, &response, own(format!("{language}: {name}")), |ui| {
            if menu_row(ui, "Open", !matches!(cell, Cell::Missing(_))) {
                open(name);
            }
            if menu_row(ui, "Add a Form", new.is_some()) {
                add = true;
            }
        });
        let tip = match (&new, glyph) {
            (Some((name, ..)), _) if matches!(cell, Cell::Missing(_)) => fill!("{language} needs {name}", language, name),
            (Some(_), _) => fill!("{language} has the normal form", language),
            (None, glyph) => own(glyph.unwrap_or_default()),
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{language}: {}", row.letter)));
        response.on_hover_text(tip.shown());
        if let (true, Some((_, command, params))) = (add, new) {
            hand.run(cx, command, params);
        }
    }
}

fn is_lacking(cell: &Cell) -> bool {
    matches!(cell, Cell::Missing(_) | Cell::Empty(_))
}

/// What a glyph is beside the letters: drawn, made of another glyph, or empty. The first master counts.
fn cell_of(font: &Font, glyph: &str) -> Cell {
    let master = font.masters.first().map(|master| master.id.as_str()).unwrap_or_default();
    let shapes = font.glyph(glyph).and_then(|glyph| glyph.layer(master)).map(|layer| layer.shapes.as_slice()).unwrap_or_default();
    match shapes {
        [] => Cell::Empty(glyph.to_owned()),
        [Shape::Component(part)] if part.transform.is_identity() => Cell::Same(glyph.to_owned(), part.glyph.clone()),
        _ => Cell::Own(glyph.to_owned()),
    }
}

/// The table of all letters with a form for a language; with `query` the letters it names, also those without any.
fn make(font: &Font, added: &[String], query: &str) -> Table {
    let mut letters: BTreeMap<String, Vec<(String, Cell)>> = BTreeMap::new();
    for (letter, tags, names) in KNOWN {
        if font.glyph(letter).is_none() {
            continue;
        }
        let there = names.iter().find(|name| font.glyph(name).is_some());
        let cell = there.map_or_else(|| Cell::Missing(names.first().copied().unwrap_or_default()), |name| Cell::Own((*name).to_owned()));
        letters.insert((*letter).to_owned(), tags.iter().map(|tag| ((*tag).to_owned(), cell.clone())).collect());
    }
    for (letter, form, tag) in crate::regional::forms(font) {
        let own = letters.entry(letter).or_default();
        // The languages above have theirs from the glyphs named there.
        if !own.iter().any(|(known, _)| known == tag) {
            own.push((tag.to_owned(), cell_of(font, form)));
        }
    }
    let one = Some(query).filter(|query| query.chars().count() == 1).and_then(|query| query.chars().next());
    let is_wanted = |letter: &str| match one {
        _ if query.is_empty() => true,
        Some(one) => letter == query || font.glyph(letter).is_some_and(|glyph| glyph.unicodes.contains(&u32::from(one))),
        None => letter.contains(query),
    };
    if !query.is_empty() {
        let found = font.glyphs.iter().find(|glyph| glyph.name == query || one.is_some_and(|one| glyph.unicodes.contains(&u32::from(one))));
        if let Some(found) = found.filter(|glyph| split_locl(&glyph.name).is_none()) {
            letters.entry(found.name.clone()).or_default();
        }
    }
    let mut tags: Vec<String> = Vec::new();
    for (tag, _) in letters.values().flatten() {
        if !tags.contains(tag) {
            tags.push(tag.clone());
        }
    }
    tags.extend(added.iter().filter(|tag| !tags.contains(tag)).cloned().collect::<Vec<_>>());
    // The main language of those that share all their forms comes first.
    let main = |tag: &String| !KNOWN.iter().any(|(_, tags, _)| tags.first().is_some_and(|first| first == tag));
    tags.sort_by(|a, b| main(a).cmp(&main(b)).then_with(|| languages::name(a).cmp(languages::name(b))));
    let row = |tag: &String| -> Vec<&Cell> {
        letters.values().map(|cells| cells.iter().find(|(of, _)| of == tag).map_or(&Cell::Normal, |(_, cell)| cell)).collect()
    };
    let mut columns: Vec<(Vec<String>, Vec<&Cell>)> = Vec::new();
    for tag in tags {
        let cells = row(&tag);
        match columns.iter_mut().find(|(_, other)| *other == cells && !added.contains(&tag)) {
            Some((of, _)) => of.push(tag),
            None => columns.push((vec![tag], cells)),
        }
    }
    let rows = letters.keys().enumerate().filter(|(_, letter)| is_wanted(letter)).map(|(at, letter)| Row {
        letter: letter.clone(),
        character: font.glyph(letter).and_then(|glyph| glyph.unicodes.first().copied()).and_then(char::from_u32),
        cells: columns.iter().map(|(_, cells)| cells.get(at).map_or(Cell::Normal, |cell| (*cell).clone())).collect(),
    });
    let rows = rows.collect();
    Table { columns: columns.into_iter().map(|(tags, _)| tags).collect(), rows }
}
