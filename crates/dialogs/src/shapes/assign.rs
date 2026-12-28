//! Background from File: the menu row, and 23.1.5, which asks for the glyph of a font that lacks the letter's name.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::controls::{list_row, search, words};
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, RowDef, RowState, Ui, Value, json, plain, size};
use glyphcraft_widgets::{files_in, form};

use super::{has_letters, letters};

const WIDE: f32 = 280.0;

pub const ROWS: [RowDef; 1] = [RowDef::new("path.background-from-file", choose_files).when(state).needs("Open a letter or select glyphs first")];

fn state(cx: &Cx<'_>) -> RowState {
    if !has_letters(cx) { RowState::OFF } else { RowState::ON }
}

fn choose_files(cx: &Cx<'_>) {
    let kinds = vec![("Fonts and pictures".to_owned(), files_in::FONTS.into_iter().chain(files_in::PICTURES).collect())];
    cx.pick_files(FilePick { title: "Background from File".to_owned(), kinds, ..FilePick::default() }, |cx, files| {
        // Several pictures alone go to the glyphs they are named after.
        let by_name = files.len() > 1 && !files.iter().any(|file| files_in::is_font(file));
        let glyphs = Some(letters(cx)).filter(|glyphs| !by_name && !glyphs.is_empty());
        files_in::backgrounds(cx, files, glyphs, None, false);
    });
}

#[derive(Default)]
pub struct Choose {
    /// The glyphs of the font were asked for.
    asked: bool,
    names: Rc<RefCell<Vec<String>>>,
    typed: String,
    chosen: Option<String>,
}

impl Choose {
    fn ask(&mut self, cx: &Cx<'_>) {
        let file = cx.stand.question.as_ref().and_then(|question| question.params.get("files")?.get(0).cloned());
        let Some(file) = file else { return };
        self.asked = true;
        let names = Rc::clone(&self.names);
        cx.work(move |session, _, _| match session.execute("layers.backgroundSource", &json!({ "file": file })) {
            Ok(reply) => {
                let all = reply.get("glyphs").and_then(Value::as_array).into_iter().flatten();
                *names.borrow_mut() = all.filter_map(Value::as_str).map(str::to_owned).collect();
                None
            }
            Err(e) => Some(plain(&e)),
        });
    }

    /// The names that contain what was typed.
    fn found(&self) -> Vec<String> {
        let typed = self.typed.to_lowercase();
        self.names.borrow().iter().filter(|name| name.to_lowercase().contains(&typed)).cloned().collect()
    }

    /// The glyph the main button takes: the chosen one while it is listed, else the first.
    fn taken(&self) -> Option<String> {
        let found = self.found();
        self.chosen.clone().filter(|name| found.contains(name)).or_else(|| found.first().cloned())
    }
}

impl Part for Choose {
    fn room(&self) -> Room {
        Room::Size([WIDE, 340.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let first = !self.asked;
        if first {
            self.ask(cx);
        }
        search(ui, "Glyph", &mut self.typed, first, ui.available_width());
        let found = self.found();
        let taken = self.taken();
        let (list, high) = form::listing(ui, size::CONTROL, found.len());
        list.show_rows(ui, high, found.len(), |ui, seen| {
            let look = Look::of(ui);
            for name in found.iter().skip(seen.start).take(seen.len()) {
                let on = taken.as_ref() == Some(name);
                let (rect, response) = list_row(ui, ("glyph", name), on, high);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, name));
                words(ui, rect, name, look.text);
                if response.clicked() {
                    self.chosen = Some(name.clone());
                }
            }
        });
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Add" || self.taken().is_some()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Add" {
            return true;
        }
        let (Some(question), Some(name)) = (&cx.stand.question, self.taken()) else { return true };
        let mut params = question.params.clone();
        if let Some(map) = params.as_object_mut() {
            map.insert("sourceGlyph".to_owned(), json!(name));
        }
        cx.work(move |session, _, _| match session.execute("layers.backgroundFromFile", &params) {
            Ok(reply) => files_in::behind(&reply),
            Err(e) => Some(plain(&e)),
        });
        true
    }
}
