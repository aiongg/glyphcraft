//! The list of character sets and languages with a box to tick before each, and what a language calls itself or how much a
//! set has after it.

use std::collections::{BTreeSet, HashMap};

use egui::{Align, Align2, FontId, Layout, Sense, Ui, UiBuilder, vec2};
use glyphcraft_kit::controls::{check, words_in};
use glyphcraft_kit::engine::language_list::folded;
use glyphcraft_kit::{Look, Value, gap, size};

use crate::form;

/// The height of a row of the list, and of a title in it.
const ROW: f32 = size::CONTROL;

/// What can be ticked: a script by its id, or a character set or a language by its script and its id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Script(String),
    Set(String, String),
    Language(String, String),
}

pub struct Row {
    key: Key,
    name: String,
    /// What stands after the name, in gray.
    note: String,
    /// Its names, as a search compares them.
    names: String,
    /// It is ticked in any case, and why.
    fixed: Option<&'static str>,
}

impl Row {
    pub fn new(key: Key, name: String, note: String) -> Row {
        Row { names: folded(&name), key, name, note, fixed: None }
    }

    /// The same row, ticked for good; `why` is said under the pointer.
    pub fn fixed(self, why: &'static str) -> Row {
        Row { fixed: Some(why), ..self }
    }
}

/// The rows under their titles.
#[derive(Default)]
pub struct LanguageList {
    sections: Vec<(&'static str, Vec<Row>)>,
}

enum Line<'a> {
    Title(&'a str),
    Row(&'a Row),
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten()
}

/// A number of glyphs in words.
pub fn glyphs(count: u64) -> String {
    if count == 1 { "1 glyph".to_owned() } else { format!("{count} glyphs") }
}

impl LanguageList {
    /// The list of what the queries `glyphData.glyphSets` and `settings.listLanguages` answered.
    pub fn of(sets: &Value, languages: &Value) -> LanguageList {
        let mut set_rows = Vec::new();
        let mut scripts: HashMap<String, String> = HashMap::new();
        for script in list(sets, "scripts") {
            let (id, script_name) = (text(script, "script"), text(script, "name"));
            for set in list(script, "sets") {
                let own = text(set, "name");
                let name = if own.starts_with(&script_name) { own } else { format!("{script_name}: {own}") };
                let note = set.get("glyphs").and_then(Value::as_u64).map(glyphs).unwrap_or_default();
                set_rows.push(Row::new(Key::Set(id.clone(), text(set, "id")), name, note));
            }
            scripts.insert(id, script_name);
        }
        let rows: Vec<&Value> = list(languages, "languages").collect();
        let mut times: HashMap<String, usize> = HashMap::new();
        for row in &rows {
            *times.entry(text(row, "name")).or_default() += 1;
        }
        let mut language_rows = Vec::with_capacity(rows.len());
        for row in rows {
            let (id, script, own) = (text(row, "id"), text(row, "script"), text(row, "ownName"));
            let mut name = text(row, "name");
            let names = folded(&format!("{name} {own} {id}"));
            // One that is written in several scripts stands there once for each.
            if times.get(&name).is_some_and(|times| *times > 1) {
                name = format!("{name} ({})", scripts.get(&script).unwrap_or(&script));
            }
            let note = if own == name { String::new() } else { own };
            language_rows.push(Row { key: Key::Language(script, id), name, note, names, fixed: None });
        }
        LanguageList { sections: vec![("Character Sets by Region", set_rows), ("Languages", language_rows)] }
    }

    /// Puts `rows` under a title of their own, before the languages.
    pub fn before_languages(&mut self, title: &'static str, rows: Vec<Row>) {
        self.sections.insert(self.sections.len().saturating_sub(1), (title, rows));
    }

    fn rows(&self) -> impl Iterator<Item = &Row> {
        self.sections.iter().flat_map(|(_, rows)| rows)
    }

    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.rows().map(|row| &row.key)
    }

    /// The names of all that is ticked.
    pub fn names(&self, ticked: &BTreeSet<Key>) -> Vec<&str> {
        self.rows().filter(|row| row.fixed.is_some() || ticked.contains(&row.key)).map(|row| row.name.as_str()).collect()
    }

    fn lines(&self, find: &str) -> Vec<Line<'_>> {
        let find = folded(find.trim());
        let mut lines = Vec::new();
        for (title, rows) in &self.sections {
            let mut found = rows.iter().filter(|row| row.names.contains(&find)).peekable();
            if found.peek().is_some() {
                lines.push(Line::Title(title));
                lines.extend(found.map(Line::Row));
            }
        }
        lines
    }

    /// Draws the rows whose names have `find`, in what is left of the dialog. Gives the row whose box was clicked.
    pub fn show(&self, ui: &mut Ui, find: &str, ticked: &BTreeSet<Key>) -> Option<Key> {
        let look = Look::of(ui);
        let small = FontId::proportional(size::SMALL);
        let mut turned = None;
        let lines = self.lines(find);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (list, height) = form::listing(ui, ROW, lines.len());
        list.show_rows(ui, height, lines.len(), |ui, shown| {
            for line in lines.get(shown).unwrap_or_default() {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let row = match line {
                    Line::Title(title) => {
                        words_in(ui, rect, title, small.clone(), look.quiet, Align2::LEFT_CENTER);
                        continue;
                    }
                    Line::Row(row) => row,
                };
                let (name, note) = rect.split_left_right_at_x(rect.left() + rect.width() * 0.62);
                let on = row.fixed.is_some() || ticked.contains(&row.key);
                let id = egui::Id::unique(("language", format!("{:?}", row.key)));
                let mut own = ui.new_child(UiBuilder::new().max_rect(name).id_salt(id).layout(Layout::left_to_right(Align::Center)));
                if own.add_enabled_ui(row.fixed.is_none(), |ui| check(ui, &row.name, on)).inner.is_some() {
                    turned = Some(row.key.clone());
                }
                if let Some(why) = row.fixed {
                    response.on_hover_text(why);
                }
                // A name in a script the app has no letters for would be a row of boxes.
                if !ui.fonts_mut(|fonts| fonts.has_glyphs(&small, &row.note)) {
                    continue;
                }
                words_in(ui, note.shrink2(vec2(gap::S, 0.0)), &row.note, small.clone(), look.quiet, Align2::LEFT_CENTER);
            }
        });
        turned
    }
}

/// Ticks what isn't ticked, and the other way round.
pub fn turn(ticked: &mut BTreeSet<Key>, key: Key) {
    if !ticked.remove(&key) {
        ticked.insert(key);
    }
}
