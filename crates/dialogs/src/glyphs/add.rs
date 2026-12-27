//! 23.2.1 Add Glyphs: one field, and a list of what it will add. Plain words such as `small a` stand for the glyph they
//! describe best; other glyphs that fit are offered under the list.
//!
//! The list is what the command itself answers on a copy of the font, so it can't differ from what happens.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use egui::{Align2, FontId, Sense, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::Shape;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, gap, json, size};
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::{NameField, form};

use super::{add_glyphs, names, picture};

const COMMAND: &str = "glyph.addGlyphs";
/// The height of one glyph of the list.
const ROW: f32 = 30.0;

#[derive(Default)]
pub struct Add {
    text: String,
    cursor: Cursor,
    /// The glyphs whose names or descriptions fit the text.
    found: NameField,
    /// The font and the text a preview was last asked for.
    asked: Option<Key>,
    preview: Rc<RefCell<Preview>>,
}

/// A font, its state and the text of the field without spaces at its ends.
type Key = (u64, u64, String);

/// What the text in the field does to the font.
#[derive(Default)]
struct Preview {
    /// What it was worked out for.
    of: Option<Key>,
    /// The copy of the font with the glyphs added, for their pictures.
    copy: Option<Session>,
    letters: Letters,
    rows: Vec<Row>,
    new: usize,
    there: Vec<String>,
    /// Why the text adds nothing.
    problem: Option<String>,
}

#[derive(Default)]
struct Row {
    name: String,
    code: String,
    character: Option<char>,
    note: String,
    /// The note in full, for its tip, where the row has room for less.
    full: String,
    wrong: bool,
}

impl Preview {
    /// Adds the glyphs of `text` to a copy of the font and keeps what came of it.
    fn of(session: &Session, text: &str, master: Option<&str>) -> Preview {
        if text.is_empty() {
            return Preview::default();
        }
        let worked = session.detached().and_then(|copy| {
            let mut copy = Session::from(copy.session());
            let answer = copy.execute(COMMAND, &json!({ "text": text }))?;
            Ok((copy, answer))
        });
        let (mut copy, answer) = match worked {
            Ok(worked) => worked,
            Err(e) => return Preview { problem: Some(plain(&e)), ..Preview::default() },
        };
        let added = names(&answer, "added");
        let there = names(&answer, "existing");
        let rows = rows(&mut copy, master, &answer, &added, &there);
        Preview { new: added.len(), there, rows, copy: Some(copy), ..Preview::default() }
    }
}

impl Add {
    /// What the list is to show now. Spaces alone change nothing, and a large range takes a moment.
    fn key(&self, cx: &Cx<'_>) -> Option<Key> {
        cx.doc().map(|doc| (doc.id, doc.revision, self.meant()))
    }

    /// The text as the command gets it.
    fn meant(&self) -> String {
        self.found.described().map_or_else(|| self.text.split_whitespace().collect::<Vec<_>>().join(" "), str::to_owned)
    }

    /// Has the preview worked out again when the font or the text is another.
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let key = self.key(cx);
        if key.is_none() || self.asked == key {
            return;
        }
        self.asked.clone_from(&key);
        let (preview, master) = (Rc::clone(&self.preview), cx.master().map(str::to_owned));
        cx.work(move |session, _, _| {
            let text = key.as_ref().map_or("", |(.., text)| text.as_str());
            let next = Preview::of(session, text, master.as_deref());
            *preview.borrow_mut() = Preview { of: key, ..next };
            None
        });
        ui.ctx().request_repaint();
    }

    /// What will be added, and under it what else fits. Gives the text of the field after a click on one of those.
    fn list(&self, ui: &mut Ui, cx: &Cx<'_>) -> Option<String> {
        let (look, preview) = (Look::of(ui), self.preview.borrow());
        if let Some(problem) = &preview.problem {
            form::warn(ui, problem);
            return self.found.suggest(ui, cx);
        }
        if self.text.trim().is_empty() {
            ui.add_space(gap::S);
            ui.add(
                egui::Label::new(egui::RichText::new("names, characters, uni0E01, A:Z, e+acutecomb=eacute").size(size::SMALL).color(look.quiet))
                    .wrap(),
            );
            return None;
        }
        ui.add_space(gap::S);
        let mut count = format!("{} new", preview.new);
        if !preview.there.is_empty() {
            count.push_str(&format!(", {} in the font", preview.there.len()));
        }
        ui.label(egui::RichText::new(count).size(size::SMALL).color(look.quiet));
        let drawn = preview.copy.as_ref().and_then(|copy| copy.active()).zip(cx.master());
        let (list, height) = form::listing_above(ui, self.found.suggestions_height(), ROW, preview.rows.len());
        list.show_rows(ui, height, preview.rows.len(), |ui, shown| {
            for row in preview.rows.get(shown).unwrap_or_default() {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let (place, rest) = rect.split_left_right_at_x(rect.left() + ROW);
                if let Some((doc, master)) = drawn {
                    picture(ui, place, &preview.letters, doc, &row.name, master, row.character);
                }
                let (name, rest) = rest.split_left_right_at_x(rest.left() + (rest.width() * 0.34).max(90.0));
                // A sentence about a name without a code takes the column of the code too.
                let (code, note) = rest.split_left_right_at_x(rest.left() + if row.code.is_empty() { 0.0 } else { 48.0 });
                let small = FontId::proportional(size::SMALL);
                words_in(ui, name.shrink2(vec2(gap::S, 0.0)), &row.name, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
                words_in(ui, code, &row.code, small.clone(), look.quiet, Align2::LEFT_CENTER);
                let color = if row.wrong { look.warn } else { look.quiet };
                words_in(ui, note, &row.note, small, color, Align2::LEFT_CENTER);
                if row.wrong {
                    response.on_hover_text(if row.full.is_empty() { &row.note } else { &row.full });
                }
            }
        });
        self.found.suggest(ui, cx)
    }
}

/// A row for each glyph the command named, those with something wrong first.
fn rows(copy: &mut Session, master: Option<&str>, answer: &Value, added: &[String], there: &[String]) -> Vec<Row> {
    let mut rows = Vec::new();
    let list = |key: &str| answer.get(key).and_then(Value::as_array).into_iter().flatten();
    let said = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    for skipped in list("skipped") {
        rows.push(Row { name: said(skipped, "item"), note: said(skipped, "reason"), wrong: true, ..Row::default() });
    }
    // A glyph that could not be built from its parts is added empty.
    let unbuilt: HashMap<String, String> = list("notComposed").map(|one| (said(one, "glyph"), said(one, "reason"))).collect();
    let composed: HashSet<String> = names(answer, "composed").into_iter().collect();
    let advice = advice(copy, added);
    let mut nameless = Vec::new();
    for (name, is_new) in added.iter().map(|name| (name, true)).chain(there.iter().map(|name| (name, false))) {
        let Some(font) = copy.active().map(|doc| &doc.font) else { break };
        let Some(glyph) = font.glyph(name) else { continue };
        let code = glyph.unicodes.first().copied();
        let mut row = Row {
            name: name.clone(),
            code: code.map(|code| format!("{code:04X}")).unwrap_or_default(),
            character: code.and_then(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace()),
            ..Row::default()
        };
        if !is_new {
            "in the font".clone_into(&mut row.note);
        } else if let Some(reason) = unbuilt.get(name) {
            // The row already starts with the name.
            row.note = reason.strip_prefix(&format!("`{name}` ")).unwrap_or(reason).to_owned();
            row.wrong = true;
        } else if let Some((short, full)) = advice.get(name) {
            row.note.clone_from(short);
            row.full.clone_from(full);
            row.wrong = true;
        } else if composed.contains(name) {
            let layer = master.and_then(|master| glyph.layer(master));
            let parts = layer.into_iter().flat_map(|layer| layer.shapes.iter()).filter_map(|shape| match shape {
                Shape::Component(part) => Some(part.glyph.as_str()),
                _ => None,
            });
            row.note = parts.collect::<Vec<_>>().join(" + ");
        } else if code.is_none() && !name.starts_with('_') && !name.contains(['.', '_']) {
            nameless.push(rows.len());
        }
        rows.push(row);
    }
    // A name the glyph data doesn't know stands for no character, and no feature takes it up.
    for at in nameless {
        let Some(row) = rows.get_mut(at) else { continue };
        let found = copy.query("glyphData.lookup", &json!({ "name": row.name })).ok();
        if found.is_some_and(|found| found.get("found").is_some_and(Value::is_null)) {
            "unknown name".clone_into(&mut row.note);
            row.wrong = true;
        }
    }
    rows.sort_by_key(|row| !row.wrong);
    rows
}

/// What is wrong with the endings of the new names, so that no feature reaches the glyph, by name: short, with the likely
/// name, and in full.
fn advice(copy: &mut Session, added: &[String]) -> HashMap<String, (String, String)> {
    let forms: Vec<&String> = added.iter().filter(|name| name.contains('.')).collect();
    if forms.is_empty() {
        return HashMap::new();
    }
    let found = copy.query("glyph.nameAdvice", &json!({ "names": forms })).unwrap_or_default();
    let list = found.get("names").and_then(Value::as_array).into_iter().flatten();
    list.filter_map(|one| {
        let said = |key: &str| one.get(key).and_then(Value::as_str);
        let full = said("message")?;
        let why = match said("kind") {
            Some("order") => "Wrong order",
            Some("language") => "No such language",
            _ => "No feature uses it",
        };
        let short = said("likely").map_or_else(|| full.to_owned(), |likely| format!("{why}. Did you mean {likely}?"));
        Some((said("glyph")?.to_owned(), (short, full.to_owned())))
    })
    .collect()
}

impl Part for Add {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        fields::finding(ui, "Name field", &mut self.text, "Find Glyph", &self.cursor, ui.available_width());
        self.found.follow(ui, cx, &self.text);
        self.look(ui, cx);
        if let Some(text) = self.list(ui, cx) {
            self.text = text;
        }
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Add" {
            return true;
        }
        let preview = self.preview.borrow();
        if preview.of != self.key(cx) || (preview.new == 0 && preview.there.is_empty()) {
            // Nothing to add: the field says why, or the list does.
            return false;
        }
        let params = json!({ "text": self.meant() });
        if preview.there.is_empty() {
            add_glyphs(cx, COMMAND, params, "keep");
        } else {
            let question = Question { command: COMMAND, params, names: preview.there.clone() };
            cx.desk(move |_, stand| stand.question = Some(question));
            cx.open("23.2.2");
        }
        true
    }
}
