//! 23.4.3 Add Glyphs from another font: which of the glyphs only that font has come along with its master.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use egui::Ui;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::{DocState, Session};
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Label, Part, Room, Value, json, size};
use glyphcraft_widgets::blocks::{Cell, CellGrid, Drawn, grouped};

use crate::sheet::warnings;

const COMMAND: &str = "font.master.addFromOtherFont";

/// The masters that are added, as the command names them, and the glyphs that are asked about.
#[derive(Clone, Default)]
pub struct Offer {
    pub sources: Vec<Value>,
    pub glyphs: Arc<Vec<String>>,
    /// The font they come from, what it is called, and the master its glyphs are shown in.
    pub font: u64,
    pub title: String,
    pub master: String,
}

impl Offer {
    /// The masters `masters` of the open font `doc`, with the glyphs that `own` lacks.
    pub fn new(doc: &DocState, masters: &[String], own: &glyphcraft_kit::engine::model::Font) -> Offer {
        let glyphs = doc.font.glyphs.iter().filter(|glyph| own.glyph(&glyph.name).is_none()).map(|glyph| glyph.name.clone());
        let family = doc.font.family_name.trim();
        let from = format!("document:{}", doc.id);
        Offer {
            sources: masters.iter().map(|master| json!({"font": from, "master": master})).collect(),
            glyphs: Arc::new(glyphs.collect()),
            font: doc.id,
            title: if family.is_empty() { doc.shown_name() } else { family.to_owned() },
            master: masters.first().cloned().unwrap_or_default(),
        }
    }
}

/// Asks which glyphs to add; the dialog then adds the master too.
pub fn ask(cx: &Cx<'_>, about: &Offer) {
    let params = json!({"sources": about.sources, "font": about.font, "title": about.title, "master": about.master});
    let names = about.glyphs.to_vec();
    cx.desk(move |_, stand| stand.question = Some(Question { command: COMMAND, params, names }));
    cx.open("23.4.3");
}

/// The glyphs as the other font has them.
#[derive(Default)]
struct Found {
    cells: CellGrid,
    /// A copy of that font, for their pictures.
    copy: Option<Session>,
    letters: Letters,
}

impl Found {
    fn read(session: &Session, font: u64, names: Vec<String>) -> Found {
        let copy = session.detached_from(font).ok().map(|away| Session::from(away.session()));
        let doc = copy.as_ref().and_then(|copy| copy.active());
        let cell = |name: String| {
            let code = doc.and_then(|doc| doc.font.glyph(&name)).and_then(|glyph| glyph.unicodes.first().copied());
            Cell { letter: code.and_then(char::from_u32).map(String::from).unwrap_or_default(), name, code, state: None }
        };
        let cells = CellGrid::new(names.into_iter().map(cell).collect()).drawn().fitted();
        Found { cells, copy, letters: Letters::default() }
    }
}

#[derive(Default)]
pub struct OtherGlyphs {
    about: Option<Value>,
    found: Rc<RefCell<Found>>,
}

impl OtherGlyphs {
    fn text(&self, key: &str) -> Option<&str> {
        self.about.as_ref()?.get(key)?.as_str()
    }
}

impl Part for OtherGlyphs {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        if let Some(question) = cx.stand.question.as_ref().filter(|question| question.command == COMMAND && self.about.is_none()) {
            self.about = Some(question.params.clone());
            let font = question.params.get("font").and_then(Value::as_u64).unwrap_or_default();
            let (names, found) = (question.names.clone(), Rc::clone(&self.found));
            cx.work(move |session, _, _| {
                *found.borrow_mut() = Found::read(session, font, names);
                None
            });
        }
        self.text("title").map(|title| glyphcraft_kit::fill!("Add Glyphs from {title}", title))
    }

    fn room(&self) -> Room {
        Room::Size([520.0, size::LISTED])
    }

    fn show(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        let mut found = self.found.borrow_mut();
        let Found { cells, copy, letters } = &mut *found;
        if cells.is_empty() {
            // They are there in the next frame.
            ui.ctx().request_repaint();
        }
        let doc = copy.as_ref().and_then(|copy| copy.active());
        cells.show(ui, doc.zip(self.text("master")).map(|(doc, master)| Drawn { letters, doc, master }));
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Add" || self.found.borrow().cells.count() > 0
    }

    /// The button says how many come in.
    fn label(&self, button: &str, _: &Cx<'_>) -> Option<Label<'static>> {
        let count = self.found.borrow().cells.count();
        (button == "Add" && count > 0).then(|| glyphcraft_kit::fill!("Add {count}", count = grouped(count as u64)))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(about) = self.about.take() else { return true };
        let found = self.found.borrow();
        let glyphs: Vec<&str> = found.cells.chosen().filter(|_| button == "Add").map(|cell| cell.name.as_str()).collect();
        let params = json!({"sources": about.get("sources"), "addGlyphs": glyphs});
        cx.work(move |session, _, _| match session.execute(COMMAND, &params) {
            Ok(answer) => Some(warnings(&answer)).filter(|words| !words.is_empty()),
            Err(e) => Some(plain(&e)),
        });
        true
    }
}
