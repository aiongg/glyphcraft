//! 23.1.5 Assign Background: the drawing of another open font, or of another master, behind the letters one works on.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::controls::{caption, check, list_row, pick, words};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::{Cx, Look, Part, Room, RowDef, RowState, Ui, Value, gap, json, plain, size};
use glyphcraft_widgets::form;

use super::{has_letters, letters, listed};

const LIST: f32 = 220.0;
/// The switch that shows the background behind the open letter.
const SHOWN: &str = "view.show-background";

pub const ROWS: [RowDef; 1] =
    [RowDef::new("path.assign-background", |cx| cx.open("23.1.5")).when(state).needs("Open a letter or select glyphs first")];

fn state(cx: &Cx<'_>) -> RowState {
    if !has_letters(cx) { RowState::OFF } else { RowState::ON }
}

/// An open font.
struct Source {
    id: u64,
    title: String,
    /// The id and the name of each master.
    masters: Vec<(String, String)>,
}

impl Source {
    fn of(doc: &DocState) -> Source {
        let masters = doc.font.masters.iter().map(|master| (master.id.to_string(), doc.font.master_name(master).to_string())).collect();
        Source { id: doc.id, title: doc.shown_name(), masters }
    }
}

#[derive(Default)]
pub struct Assign {
    asked: bool,
    /// The open fonts, this one first.
    sources: Rc<RefCell<Vec<Source>>>,
    /// The place of the chosen font and of its master; `None` until one is chosen.
    source: Option<usize>,
    master: Option<usize>,
    outlines: Option<bool>,
}

impl Assign {
    fn ask(&mut self, cx: &Cx<'_>) {
        let Some(own) = cx.doc().map(|doc| doc.id) else { return };
        self.asked = true;
        let sources = Rc::clone(&self.sources);
        cx.work(move |session, _, _| {
            let mut all: Vec<Source> = session.documents().iter().map(Source::of).collect();
            all.sort_by_key(|source| source.id != own);
            *sources.borrow_mut() = all;
            None
        });
    }

    /// The chosen font: another one before this one is chosen.
    fn font(&self) -> usize {
        self.source.unwrap_or_else(|| usize::from(self.sources.borrow().len() > 1))
    }

    /// The chosen master of the font: at first the one of the same name, else the one at the same place.
    fn from(&self, cx: &Cx<'_>) -> usize {
        self.master.unwrap_or_else(|| {
            let sources = self.sources.borrow();
            let (Some(source), Some(font), Some(own)) = (sources.get(self.font()), cx.font(), cx.master()) else { return 0 };
            let at = font.masters.iter().position(|master| master.id == own).unwrap_or(0);
            let name = font.masters.get(at).map(|master| font.master_name(master).to_string());
            let same = source.masters.iter().position(|(id, _)| id == own).filter(|_| self.font() == 0);
            let named = || source.masters.iter().position(|(_, one)| Some(one) == name.as_ref());
            same.or_else(named).unwrap_or(if at < source.masters.len() { at } else { 0 })
        })
    }

    /// The components of another font would show the letters of this one.
    fn as_outlines(&self) -> bool {
        self.outlines.unwrap_or(self.font() != 0)
    }
}

impl Part for Assign {
    fn room(&self) -> Room {
        // The menus open inside the dialog.
        Room::Size([form::LABEL + LIST + 50.0, 340.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if !self.asked {
            self.ask(cx);
        }
        let (font, master) = (self.font(), self.from(cx));
        let (titles, masters) = {
            let sources = self.sources.borrow();
            let titles: Vec<String> = sources.iter().map(|source| source.title.clone()).collect();
            let masters: Vec<String> =
                sources.get(font).map(|source| source.masters.iter().map(|(_, name)| name.clone()).collect()).unwrap_or_default();
            (titles, masters)
        };
        if let Some(at) = form::row(ui, "Font", |ui| pick(ui, "Font", font, &titles, LIST)) {
            self.source = Some(at);
            self.master = None;
        }
        if let Some(on) = form::row(ui, "", |ui| check(ui, "Decompose Components", self.as_outlines())) {
            self.outlines = Some(on);
        }
        ui.add_space(gap::S);
        caption(ui, "Master");
        let (list, high) = form::listing(ui, size::CONTROL, masters.len());
        list.show_rows(ui, high, masters.len(), |ui, seen| {
            let look = Look::of(ui);
            for (at, name) in masters.iter().enumerate().skip(seen.start).take(seen.len()) {
                let (rect, response) = list_row(ui, ("master", at), at == master, high);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, at == master, name));
                words(ui, rect, name, look.text);
                if response.clicked() {
                    self.master = Some(at);
                }
            }
        });
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Assign" || !self.sources.borrow().is_empty() && !letters(cx).is_empty()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Assign" {
            return true;
        }
        let (Some(own), sources) = (cx.master().map(str::to_owned), self.sources.borrow()) else { return true };
        let Some(source) = sources.get(self.font()) else { return true };
        let Some((from, _)) = source.masters.get(self.from(cx)) else { return true };
        let params = json!({
            "font": format!("document:{}", source.id), "glyphs": letters(cx), "master": own, "masterMap": {own.clone(): from},
            "decompose": self.as_outlines(),
        });
        let title = source.title.clone();
        cx.switch(SHOWN, true);
        cx.work(move |session, _, _| match session.execute("path.assignBackground", &params) {
            Ok(answer) => told(&answer, &title),
            Err(e) => Some(plain(&e)),
        });
        true
    }
}

/// The letters that kept their background, and why.
fn told(answer: &Value, title: &str) -> Option<String> {
    let (mut lacks, mut others) = (Vec::new(), Vec::new());
    for entry in answer.get("skipped").and_then(Value::as_array).into_iter().flatten() {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default();
        match text("reason") {
            "the source has no glyph of this name" => lacks.push(text("glyph").to_owned()),
            why => others.push(format!("{} ({why})", text("glyph"))),
        }
    }
    let mut said = Vec::new();
    if !lacks.is_empty() {
        said.push(format!("{title} has no {}.", listed(&lacks)));
    }
    if !others.is_empty() {
        said.push(format!("Not changed: {}.", listed(&others)));
    }
    (!said.is_empty()).then(|| said.join(" "))
}
