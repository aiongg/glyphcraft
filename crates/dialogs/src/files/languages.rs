//! 23.5.1 New from Languages: character sets and languages to tick, and how many glyphs a font with them has.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use egui::{Align2, FontId, Sense, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, json, size};
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::form;
use glyphcraft_widgets::language_list::{Key, LanguageList, glyphs, turn};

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
    list: LanguageList,
    ticked: BTreeSet<Key>,
    /// How many glyphs a font with these has, or why that can't be told.
    count: Option<(BTreeSet<Key>, Result<u64, String>)>,
    problem: String,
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
        let mut known = Known { list: LanguageList::of(&sets, &languages), ..Known::default() };
        // The last choice is ticked again; before the first one, what a font of the first script begins with.
        let last = sets.get("last").filter(|last| !last.is_null());
        for pick in list(last.unwrap_or(&sets), if last.is_some() { "scripts" } else { "picks" }) {
            let script = text(pick, "script");
            known.ticked.extend(list(pick, "glyphSets").filter_map(Value::as_str).map(|id| Key::Set(script.clone(), id.to_owned())));
        }
        let keys = last.into_iter().flat_map(|last| list(last, "languages")).filter_map(Value::as_str).filter_map(|key| key.split_once('/'));
        known.ticked.extend(keys.map(|(script, id)| Key::Language(script.to_owned(), id.to_owned())));
        // One of the person's own languages can be gone since then.
        let there: BTreeSet<&Key> = known.list.keys().collect();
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
                // This list has no scripts.
                Key::Script(_) => {}
            }
        }
        let scripts: Vec<Value> = scripts.into_iter().map(|(script, sets)| json!({ "script": script, "glyphSets": sets })).collect();
        json!({ "scripts": scripts, "languages": languages })
    }

    /// The number of glyphs and the names of all that is ticked.
    fn summary(&self) -> String {
        let Some((_, count)) = &self.count else { return String::new() };
        let names = self.list.names(&self.ticked);
        match count {
            _ if names.is_empty() => "Nothing ticked".to_owned(),
            Ok(count) => format!("{} · {}", glyphs(*count), names.join(", ")),
            Err(problem) => problem.clone(),
        }
    }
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
        let turned;
        {
            let known = self.known.borrow();
            if !known.problem.is_empty() {
                form::warn(ui, &known.problem);
                return;
            }
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
            words_in(ui, line, &known.summary(), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
            turned = known.list.show(ui, &self.find, &known.ticked);
        }
        if let Some(key) = turned {
            turn(&mut self.known.borrow_mut().ticked, key);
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
