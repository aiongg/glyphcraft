//! 23.5.1 New from Languages: character sets and languages to tick, and how many glyphs a font with them has.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use egui::{Align2, FontId, Sense, vec2};
use glyphcraft_kit::controls::{check, words_in};
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::language_list::folded;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, gap, json, size};
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::form;

/// The height of a row of the list, and of a title in it.
const ROW: f32 = size::CONTROL;

#[derive(Default)]
pub struct Languages {
    find: String,
    cursor: Cursor,
    asked: bool,
    known: Rc<RefCell<Known>>,
}

/// What can be ticked, and what is.
#[derive(Default)]
struct Known {
    sets: Vec<Row>,
    languages: Vec<Row>,
    ticked: BTreeSet<Key>,
    /// How many glyphs a font with these has, or why that can't be told.
    count: Option<(BTreeSet<Key>, Result<u64, String>)>,
    problem: String,
}

/// A character set or a language: which of them, its script and its id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Set(String, String),
    Language(String, String),
}

struct Row {
    key: Key,
    name: String,
    /// What a language calls itself, or how many glyphs a set has.
    note: String,
    /// Its names, as a search compares them.
    names: String,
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

impl Known {
    fn read(session: &mut Session) -> Result<Known, String> {
        let sets = session.query("glyphData.glyphSets", &json!({})).map_err(|e| plain(&e))?;
        let languages = session.query("settings.listLanguages", &json!({})).map_err(|e| plain(&e))?;
        let mut known = Known::default();
        let mut scripts: HashMap<String, String> = HashMap::new();
        for script in list(&sets, "scripts") {
            let (id, script_name) = (text(script, "script"), text(script, "name"));
            for set in list(script, "sets") {
                let own = text(set, "name");
                let name = if own.starts_with(&script_name) { own } else { format!("{script_name}: {own}") };
                known.sets.push(Row {
                    key: Key::Set(id.clone(), text(set, "id")),
                    names: folded(&name),
                    note: set.get("glyphs").and_then(Value::as_u64).map(glyphs).unwrap_or_default(),
                    name,
                });
            }
            scripts.insert(id, script_name);
        }
        let rows: Vec<&Value> = list(&languages, "languages").collect();
        let mut times: HashMap<String, usize> = HashMap::new();
        for row in &rows {
            *times.entry(text(row, "name")).or_default() += 1;
        }
        for row in rows {
            let (id, script, own) = (text(row, "id"), text(row, "script"), text(row, "ownName"));
            let mut name = text(row, "name");
            let names = folded(&format!("{name} {own} {id}"));
            // One that is written in several scripts stands there once for each.
            if times.get(&name).is_some_and(|times| *times > 1) {
                name = format!("{name} ({})", scripts.get(&script).unwrap_or(&script));
            }
            known.languages.push(Row { key: Key::Language(script, id), note: if own == name { String::new() } else { own }, name, names });
        }
        // The last choice is ticked again; before the first one, what a font of the first script begins with.
        let last = sets.get("last").filter(|last| !last.is_null());
        for pick in list(last.unwrap_or(&sets), if last.is_some() { "scripts" } else { "picks" }) {
            let script = text(pick, "script");
            known.ticked.extend(list(pick, "glyphSets").filter_map(Value::as_str).map(|id| Key::Set(script.clone(), id.to_owned())));
        }
        let keys = last.into_iter().flat_map(|last| list(last, "languages")).filter_map(Value::as_str).filter_map(|key| key.split_once('/'));
        known.ticked.extend(keys.map(|(script, id)| Key::Language(script.to_owned(), id.to_owned())));
        // One of the person's own languages can be gone since then.
        let there: BTreeSet<&Key> = known.sets.iter().chain(&known.languages).map(|row| &row.key).collect();
        known.ticked = std::mem::take(&mut known.ticked).into_iter().filter(|key| there.contains(key)).collect();
        Ok(known)
    }

    /// The choice as the commands take it.
    fn params(ticked: &BTreeSet<Key>) -> Value {
        let mut scripts: Vec<(&str, Vec<&str>)> = Vec::new();
        let mut languages = Vec::new();
        for key in ticked {
            match key {
                Key::Set(script, id) => match scripts.last_mut().filter(|(last, _)| last == script) {
                    Some((_, sets)) => sets.push(id),
                    None => scripts.push((script, vec![id])),
                },
                Key::Language(script, id) => languages.push(format!("{script}/{id}")),
            }
        }
        let scripts: Vec<Value> = scripts.into_iter().map(|(script, sets)| json!({ "script": script, "glyphSets": sets })).collect();
        json!({ "scripts": scripts, "languages": languages })
    }

    fn lines(&self, find: &str) -> Vec<Line<'_>> {
        let find = folded(find.trim());
        let mut lines = Vec::new();
        for (title, rows) in [("Character Sets by Region", &self.sets), ("Languages", &self.languages)] {
            let mut found = rows.iter().filter(|row| row.names.contains(&find)).peekable();
            if found.peek().is_some() {
                lines.push(Line::Title(title));
                lines.extend(found.map(Line::Row));
            }
        }
        lines
    }

    /// The number of glyphs and the names of all that is ticked.
    fn summary(&self) -> String {
        let Some((_, count)) = &self.count else { return String::new() };
        let names: Vec<&str> =
            self.sets.iter().chain(&self.languages).filter(|row| self.ticked.contains(&row.key)).map(|row| row.name.as_str()).collect();
        match count {
            _ if names.is_empty() => "Nothing ticked".to_owned(),
            Ok(count) => format!("{} · {}", glyphs(*count), names.join(", ")),
            Err(problem) => problem.clone(),
        }
    }
}

fn glyphs(count: u64) -> String {
    if count == 1 { "1 glyph".to_owned() } else { format!("{count} glyphs") }
}

impl Languages {
    /// Reads the lists once, and has the glyphs counted again when something was ticked.
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let known = Rc::clone(&self.known);
        if !std::mem::replace(&mut self.asked, true) {
            cx.work(move |session, _, _| {
                *known.borrow_mut() = Known::read(session).unwrap_or_else(|problem| Known { problem, ..Known::default() });
                None
            });
            ui.ctx().request_repaint();
            return;
        }
        let ticked = self.known.borrow().ticked.clone();
        if self.known.borrow().count.as_ref().is_some_and(|(of, _)| *of == ticked) {
            return;
        }
        cx.work(move |session, _, _| {
            let count = session.query("file.newFontGlyphs", &Known::params(&ticked)).map_err(|e| plain(&e));
            let count = count.map(|answer| answer.get("glyphs").and_then(Value::as_u64).unwrap_or_default());
            known.borrow_mut().count = Some((ticked, count));
            None
        });
        ui.ctx().request_repaint();
    }
}

impl Part for Languages {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let look = Look::of(ui);
        fields::finding(ui, "Search", &mut self.find, "Find language or character set", &self.cursor, ui.available_width());
        self.look(ui, cx);
        let mut turned = None;
        {
            let known = self.known.borrow();
            if !known.problem.is_empty() {
                form::warn(ui, &known.problem);
                return;
            }
            let small = FontId::proportional(size::SMALL);
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            words_in(ui, line, &known.summary(), small.clone(), look.quiet, Align2::LEFT_CENTER);
            let lines = known.lines(&self.find);
            ui.spacing_mut().item_spacing.y = 0.0;
            let (list, height) = form::listing(ui, ROW, lines.len());
            list.show_rows(ui, height, lines.len(), |ui, shown| {
                for line in lines.get(shown).unwrap_or_default() {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                    let row = match line {
                        Line::Title(title) => {
                            words_in(ui, rect, title, small.clone(), look.quiet, Align2::LEFT_CENTER);
                            continue;
                        }
                        Line::Row(row) => row,
                    };
                    let (name, note) = rect.split_left_right_at_x(rect.left() + rect.width() * 0.62);
                    let on = known.ticked.contains(&row.key);
                    let id = egui::Id::unique(("language", format!("{:?}", row.key)));
                    let mut own =
                        ui.new_child(egui::UiBuilder::new().max_rect(name).id_salt(id).layout(egui::Layout::left_to_right(egui::Align::Center)));
                    if check(&mut own, &row.name, on).is_some() {
                        turned = Some(row.key.clone());
                    }
                    // A name in a script the app has no letters for would be a row of boxes.
                    if !ui.fonts_mut(|fonts| fonts.has_glyphs(&small, &row.note)) {
                        continue;
                    }
                    words_in(ui, note.shrink2(vec2(gap::S, 0.0)), &row.note, small.clone(), look.quiet, Align2::LEFT_CENTER);
                }
            });
        }
        if let Some(key) = turned {
            let ticked = &mut self.known.borrow_mut().ticked;
            if !ticked.remove(&key) {
                ticked.insert(key);
            }
        }
    }

    fn room(&self) -> Room {
        Room::Size([460.0, 480.0])
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Create" || !self.known.borrow().ticked.is_empty()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button == "Create" {
            let params = Known::params(&self.known.borrow().ticked);
            cx.work(move |session, _, _| session.execute("file.newFromGlyphSets", &params).err().map(|e| plain(&e)));
        }
        true
    }
}
