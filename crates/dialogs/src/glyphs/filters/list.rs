//! 23.2.12 List Filter: glyph names as text, and the letters of those the font has. The names it lacks are red in the text.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use glyphcraft_glyphquery::{Filter, list_names, name_list_characters};
use glyphcraft_kit::controls::button;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Cx, Part, Room, Ui, gap, json};
use glyphcraft_widgets::blocks::{Drawn, GlyphStrip, Sign};
use glyphcraft_widgets::{fields, form};

use super::super::shown;
use super::{Named, sentence, signs};

/// The most letters of the text, and the lines of it that are seen.
const MOST: usize = 200_000;
const LINES: usize = 4;

#[derive(Default)]
pub struct List {
    named: Named,
    text: String,
    /// The font, its state and the text the names were last read for.
    asked: Option<Key>,
    read: Rc<RefCell<Read>>,
    /// The letters of the names last read.
    signs: Vec<Sign>,
}

type Key = (u64, u64, String);

/// What the text says.
#[derive(Default)]
struct Read {
    /// The glyphs of the font.
    there: Vec<String>,
    /// Those the font lacks, and how each stands in the text if that is as its character.
    lacking: Vec<String>,
    as_characters: Vec<String>,
    problem: Option<String>,
    /// Not yet taken over into the letters.
    new: bool,
}

impl Read {
    fn new(session: &Session, text: &str) -> Result<Read, EngineError> {
        let names = match list_names([text]) {
            Ok(names) => names,
            Err(e) => return Ok(Read { problem: Some(sentence(&e)), ..Read::default() }),
        };
        let data = session.glyph_data()?;
        let font = session.font()?;
        let names = name_list_characters(names, &data, |name| font.glyph(name).is_some());
        let (there, lacking): (Vec<String>, Vec<String>) = names.into_iter().partition(|name| font.glyph(name).is_some());
        let character = |name: &String| {
            let code = data.lookup(name, &[]).unicode.map(|unicode| unicode.value);
            let shown = shown(&data, code.and_then(char::from_u32));
            shown.chars().last().map(String::from)
        };
        let as_characters = lacking.iter().filter_map(character).filter(|c| !c.is_ascii()).collect();
        Ok(Read { there, lacking, as_characters, problem: None, new: true })
    }
}

impl List {
    /// Has the text read again when it or the font is another.
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.asked.as_ref().is_some_and(|(font, revision, text)| (*font, *revision) == (doc.id, doc.revision) && *text == self.text) {
            return;
        }
        let key = (doc.id, doc.revision, self.text.clone());
        self.asked = Some(key.clone());
        let read = Rc::clone(&self.read);
        cx.work(move |session, _, _| {
            let next = Read::new(session, &key.2).unwrap_or_else(|e| Read { problem: Some(plain(&e)), new: true, ..Read::default() });
            *read.borrow_mut() = next;
            None
        });
        ui.ctx().request_repaint();
    }

    /// The names of the selected glyphs, in the order of the font.
    fn selected(cx: &Cx<'_>) -> String {
        let glyphs = cx.font().into_iter().flat_map(|font| font.glyphs.iter());
        glyphs.map(|glyph| glyph.name.as_str()).filter(|name| cx.stand.picked.contains(*name)).collect::<Vec<_>>().join(" ")
    }
}

/// Adds the glyphs the font lacks. The command reads a `:`, `+` or `=` as more than a name.
fn add<'a>(cx: &Cx<'_>, names: impl Iterator<Item = &'a str>) {
    let (names, odd): (Vec<&str>, Vec<&str>) = names.partition(|name| !name.contains([':', '+', '=']));
    let odd = odd.first().map(|name| format!("“{name}” can’t be the name of a glyph"));
    let params = json!({ "text": names.join(" "), "onExisting": "keep", "keepNames": true });
    cx.work(move |session, _, _| {
        if params.get("text").is_some_and(|text| text == "") {
            return odd;
        }
        match session.execute("glyph.addGlyphs", &params) {
            Ok(answer) => {
                let skipped = answer.get("skipped").and_then(|skipped| skipped.get(0)).and_then(|one| one.get("reason"));
                skipped.and_then(|reason| reason.as_str()).map(str::to_owned).or(odd)
            }
            Err(e) => Some(plain(&e)),
        }
    });
}

impl Part for List {
    fn room(&self) -> Room {
        Room::Size([500.0, 420.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if let Some(filter) = self.named.begin(ui, cx, "list") {
            self.text = match filter {
                Some(Filter::List { glyphs, .. }) => glyphs.join(" "),
                _ => List::selected(cx),
            };
        }
        if !self.named.begun {
            return;
        }
        self.named.row(ui);
        let wrong: HashSet<String> = {
            let read = self.read.borrow();
            read.lacking.iter().chain(&read.as_characters).cloned().collect()
        };
        form::tall_row(ui, "Glyphs", fields::page_height(LINES), |ui| {
            let width = ui.available_width();
            fields::names_page(ui, "Glyphs", &mut self.text, LINES, MOST, wrong, width);
        });
        self.look(ui, cx);
        let mut read = self.read.borrow_mut();
        if std::mem::take(&mut read.new) {
            self.signs = signs(cx, read.there.iter().map(String::as_str));
        }
        ui.add_space(gap::s());
        match &read.problem {
            Some(problem) => form::refusal(ui, problem),
            None => GlyphStrip::new(&self.signs).show_large(ui, Drawn::of(cx)),
        }
    }

    /// Adds the glyphs whose names are red.
    fn options(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let read = self.read.borrow();
        let lacking = read.lacking.len();
        if lacking > 0 && button(ui, glyphcraft_kit::count!(lacking, "Add {n} missing", "Add {n} missing")) {
            add(cx, read.lacking.iter().map(String::as_str));
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Save" || self.named.ready() && self.read.borrow().problem.is_none()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Save" {
            return true;
        }
        if !self.ready(button, cx) {
            return false;
        }
        self.named.keep(cx, "fontView.addListFilter", "glyphs", json!([self.text]));
        true
    }
}
