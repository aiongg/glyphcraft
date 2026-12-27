//! 23.2.12 List Filter: glyph names as text, in the order the grid shows them.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align, Align2, FontId, Layout, Rect, Sense, pos2, vec2};
use glyphcraft_glyphquery::{Filter, list_names, name_list_characters};
use glyphcraft_kit::controls::{button, words_in};
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::model::glyphdata::sets::is_mark;
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, gap, json, size};
use glyphcraft_widgets::{fields, form};

use super::super::picture;
use super::{Named, character, glyphs, sentence};

/// The most letters of the text, and the lines of it that are seen.
const MOST: usize = 200_000;
const LINES: usize = 5;
/// The least width of a glyph, the height of its picture and of the name under it.
const CELL: f32 = 68.0;
const PICTURE: f32 = 42.0;
const LINE: f32 = 15.0;
/// What an accent the font lacks stands on in place of its letter.
const RING: char = '\u{25CC}';

#[derive(Default)]
pub struct List {
    named: Named,
    text: String,
    /// The font, its state and the text the names were last read for.
    asked: Option<Key>,
    read: Rc<RefCell<Read>>,
}

type Key = (u64, u64, String);

/// What the text says.
#[derive(Default)]
struct Read {
    /// The glyphs, those the font lacks first.
    rows: Vec<Row>,
    lacking: usize,
    problem: Option<String>,
}

struct Row {
    name: String,
    /// The character of a glyph the font lacks, an accent on its circle; `None` for one the font has.
    sign: Option<String>,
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
        let row = |name: String| {
            let sign = font.glyph(&name).is_none().then(|| {
                let code = data.lookup(&name, &[]).unicode.map(|unicode| unicode.value);
                let shown = code.and_then(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace());
                shown.map_or_else(String::new, |c| if is_mark(&data, c.into()) { format!("{RING}{c}") } else { c.to_string() })
            });
            Row { name, sign }
        };
        let mut rows: Vec<Row> = names.into_iter().map(row).collect();
        rows.sort_by_key(|row| row.sign.is_none());
        let lacking = rows.iter().filter(|row| row.sign.is_some()).count();
        Ok(Read { rows, lacking, ..Read::default() })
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
            let next = Read::new(session, &key.2).unwrap_or_else(|e| Read { problem: Some(plain(&e)), ..Read::default() });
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

/// How many glyphs the text names, and those the font lacks with the button that adds them; `true` when it was pressed.
fn head(ui: &mut Ui, read: &Read) -> bool {
    let look = Look::of(ui);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), size::CONTROL), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(size::CONTROL);
        ui.spacing_mut().item_spacing.x = gap::S;
        ui.label(egui::RichText::new(glyphs(read.rows.len())).size(size::SMALL).color(look.quiet));
        if read.lacking == 0 {
            return false;
        }
        ui.label(egui::RichText::new(format!("{} not in the font", read.lacking)).size(size::SMALL).color(look.warn));
        button(ui, "Add")
    })
    .inner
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

fn cell(ui: &Ui, cx: &Cx<'_>, row: &Row, rect: Rect) {
    let look = Look::of(ui);
    let (place, name) = rect.shrink(1.0).split_top_bottom_at_y(rect.bottom() - LINE);
    match (&row.sign, cx.doc().zip(cx.master())) {
        (Some(sign), _) => {
            let font = FontId::proportional(PICTURE * 0.6);
            // A computer can have no font for a script; the name stands alone then.
            if ui.fonts_mut(|fonts| sign.chars().all(|c| fonts.has_glyph(&font, c))) {
                ui.painter().text(place.center(), Align2::CENTER_CENTER, sign, font, look.pale);
            }
        }
        (None, Some((doc, master))) => picture(ui, place, cx.letters, doc, &row.name, master, character(doc, &row.name)),
        (None, None) => {}
    }
    let color = if row.sign.is_some() { look.warn } else { look.quiet };
    words_in(ui, name.shrink2(vec2(2.0, 0.0)), &row.name, FontId::proportional(size::SMALL), color, Align2::CENTER_CENTER);
}

impl Part for List {
    fn room(&self) -> Room {
        Room::Size([520.0, 400.0])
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
        ui.add_space(gap::S);
        form::tall_row(ui, "Glyph names", fields::page_height(LINES), |ui| {
            let width = ui.available_width();
            fields::page(ui, "Glyph names", &mut self.text, "", MOST, LINES, width);
        });
        self.look(ui, cx);
        let read = self.read.borrow();
        ui.add_space(gap::S);
        if let Some(problem) = &read.problem {
            form::warn(ui, problem);
            return;
        }
        if head(ui, &read) {
            add(cx, read.rows.iter().take(read.lacking).map(|row| row.name.as_str()));
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let columns = ((ui.available_width() / CELL).floor() as usize).max(1);
        let lines = read.rows.len().div_ceil(columns);
        let (list, height) = form::listing(ui, PICTURE + LINE, lines);
        list.show_rows(ui, height, lines, |ui, shown| {
            for line in shown {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let wide = rect.width() / columns as f32;
                for (column, row) in read.rows.iter().skip(line.saturating_mul(columns)).take(columns).enumerate() {
                    cell(ui, cx, row, Rect::from_min_size(pos2(rect.left() + column as f32 * wide, rect.top()), vec2(wide, height)));
                }
            }
        });
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Done" || self.named.ready() && self.read.borrow().problem.is_none()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Done" {
            return true;
        }
        if !self.ready(button, cx) {
            return false;
        }
        self.named.keep(cx, "fontView.addListFilter", "glyphs", json!([self.text]));
        true
    }
}
