//! 23.2.1 Add Glyphs: one field, and a row for each glyph it stands for. Plain words such as `small a` stand for the glyph they
//! describe best; other glyphs that fit are offered under the rows.
//!
//! The rows are what the command itself answers on a copy of the font, so they can't differ from what happens.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use glyphcraft_kit::cx::{plain, quoted};
use glyphcraft_kit::dialog::{groups_apart, rows_apart};
use glyphcraft_kit::engine::model::Shape;
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::{DocState, Session};
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::state::Question;
use glyphcraft_kit::tongue::{self, Tongue};
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, Value, json, told_as};
use glyphcraft_widgets::blocks::{Drawn, GlyphRow, GlyphRows, GlyphState, Remark, grouped};
use glyphcraft_widgets::ending::ending_words;
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::{NameField, about_glyph};

use super::{add_glyphs, names};

const COMMAND: &str = "glyph.addGlyphs";
/// What stands in the field while it is empty.
const EXAMPLES: &str = "names, characters, uni0E01, A:Z, e+acutecomb=eacute, a+030D";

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

/// A font, its state, the text of the field without spaces at its ends, and the language: the rows say what each glyph is.
type Key = (u64, u64, String, Option<u64>);

/// What the text in the field does to the font.
#[derive(Default)]
struct Preview {
    /// What it was worked out for.
    of: Option<Key>,
    /// The copy of the font with the glyphs added, for their pictures.
    copy: Option<Session>,
    letters: Letters,
    rows: Vec<GlyphRow>,
    new: usize,
    there: Vec<String>,
}

fn refused(name: String, reason: String) -> GlyphRow {
    // The row already starts with the name; what the reason goes on with is under the pointer.
    let own = reason.strip_prefix(&format!("`{name}` is not a valid glyph name: ")).unwrap_or(&reason);
    let short = quoted(own.split_once("; ").map_or(own, |(first, _)| first));
    GlyphRow { name, remark: Some(Remark { short, full: quoted(&reason), refused: true }), ..GlyphRow::default() }
}

fn warned(short: &str, full: &str) -> Remark {
    Remark { short: short.to_owned(), full: full.to_owned(), refused: false }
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
            Err(e) => return Preview { rows: vec![refused(String::new(), plain(&e))], ..Preview::default() },
        };
        let added = names(&answer, "added");
        let there = names(&answer, "existing");
        let rows = rows(&mut copy, master, &answer, &added, &there);
        Preview { new: added.len(), there, rows, copy: Some(copy), ..Preview::default() }
    }
}

impl Add {
    /// What the rows are to show now. Spaces alone change nothing, and a large range takes a moment.
    fn key(&self, cx: &Cx<'_>) -> Option<Key> {
        cx.doc().map(|doc| (doc.id, doc.revision, self.meant(), tongue::with(Tongue::generation)))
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
            let text = key.as_ref().map_or("", |(_, _, text, _)| text.as_str());
            let next = Preview::of(session, text, master.as_deref());
            *preview.borrow_mut() = Preview { of: key, ..next };
            None
        });
        ui.ctx().request_repaint();
    }

    /// What will be added, and under it what else fits. Gives the text of the field after a click on one of those.
    fn list(&self, ui: &mut Ui, cx: &Cx<'_>) -> Option<String> {
        let preview = self.preview.borrow();
        let copy = preview.copy.as_ref().and_then(|copy| copy.active());
        let drawn = copy.zip(cx.master()).map(|(doc, master)| Drawn { letters: &preview.letters, doc, master });
        let found = if self.text.trim().is_empty() { Vec::new() } else { self.found.suggestions() };
        let also: Vec<GlyphRow> = found
            .into_iter()
            .map(|one| GlyphRow {
                name: one.name,
                code: one.code,
                about: one.about,
                character: one.character,
                state: one.in_font.then_some(GlyphState::There),
                ..GlyphRow::default()
            })
            .collect();
        let taken = GlyphRows::new(&preview.rows).also(&also).show(ui, drawn)?;
        also.get(taken).map(|one| self.found.with(&one.name))
    }
}

/// What a glyph looks like while it has no drawing: its own character, or for a form such as `a.ss01` that of the letter.
fn character(doc: &DocState, data: &GlyphData, name: &str, code: Option<u32>) -> Option<char> {
    let base = name.split_once('.').map(|(base, _)| base).filter(|base| !base.is_empty());
    let of_base = || {
        let base = base?;
        let own = doc.font.glyph(base).and_then(|glyph| glyph.unicodes.first().copied());
        own.or_else(|| data.lookup(base, &[]).unicode.map(|unicode| unicode.value))
    };
    code.or_else(of_base).and_then(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace())
}

/// A row for each glyph the command named, those with something wrong first.
fn rows(copy: &mut Session, master: Option<&str>, answer: &Value, added: &[String], there: &[String]) -> Vec<GlyphRow> {
    let list = |key: &str| answer.get(key).and_then(Value::as_array).into_iter().flatten();
    let said = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let mut rows: Vec<GlyphRow> = list("skipped").map(|skipped| refused(said(skipped, "item"), said(skipped, "reason"))).collect();
    // A glyph that could not be built from its parts is added empty.
    let unbuilt: HashMap<String, String> = list("notComposed").map(|one| (said(one, "glyph"), said(one, "reason"))).collect();
    let composed: HashSet<String> = names(answer, "composed").into_iter().collect();
    let advice = advice(copy, added);
    let all: Vec<&String> = added.iter().chain(there).collect();
    let described = copy.query("glyph.describe", &json!({ "glyphs": all })).unwrap_or_default();
    let described = described.get("glyphs").and_then(Value::as_array).into_iter().flatten();
    let mut about: HashMap<String, String> = described.map(|glyph| (said(glyph, "name"), about_glyph(glyph))).collect();
    let Ok(data) = copy.glyph_data() else { return rows };
    let mut nameless = Vec::new();
    for (name, is_new) in added.iter().map(|name| (name, true)).chain(there.iter().map(|name| (name, false))) {
        let Some(doc) = copy.active() else { break };
        let Some(glyph) = doc.font.glyph(name) else { continue };
        let code = glyph.unicodes.first().copied();
        let mut row = GlyphRow {
            name: name.clone(),
            about: about.remove(name).unwrap_or_default(),
            code: code.map(|code| format!("{code:04X}")).unwrap_or_default(),
            character: character(doc, &data, name, code),
            state: Some(if !is_new {
                GlyphState::There
            } else if composed.contains(name) {
                GlyphState::FromComponents
            } else {
                GlyphState::Empty
            }),
            ..GlyphRow::default()
        };
        if composed.contains(name) {
            let layer = master.and_then(|master| glyph.layer(master));
            let parts = layer.into_iter().flat_map(|layer| layer.shapes.iter()).filter_map(|shape| match shape {
                Shape::Component(part) => Some(part.glyph.clone()),
                _ => None,
            });
            row.parts = parts.collect();
        }
        if is_new {
            if let Some(reason) = unbuilt.get(name) {
                // The row already starts with the name.
                let reason = reason.strip_prefix(&format!("`{name}` ")).unwrap_or(reason);
                row.remark = Some(warned(reason, reason));
            } else if let Some((short, full)) = advice.get(name) {
                row.remark = Some(warned(short, full));
            } else if code.is_none() && !name.starts_with('_') && !name.contains(['.', '_']) && !composed.contains(name) {
                nameless.push(rows.len());
            }
        }
        rows.push(row);
    }
    // A name the glyph data doesn't know stands for no character, and no feature takes it up.
    for at in nameless {
        let Some(row) = rows.get_mut(at) else { continue };
        let found = copy.query("glyphData.lookup", &json!({ "name": row.name })).ok();
        if found.is_some_and(|found| found.get("found").is_some_and(Value::is_null)) {
            row.remark = Some(warned("Unknown name", "Unknown name: no character, and no feature uses it"));
        }
    }
    rows.sort_by_key(|row| row.remark.as_ref().map_or(2, |remark| u8::from(!remark.refused)));
    rows
}

/// What is wrong with the endings of the new names, so that no feature reaches the glyph, by name: the likely name or a few
/// words, and in full.
fn advice(copy: &mut Session, added: &[String]) -> HashMap<String, (String, String)> {
    let forms: Vec<&String> = added.iter().filter(|name| name.contains('.')).collect();
    if forms.is_empty() {
        return HashMap::new();
    }
    let found = copy.query("glyph.nameAdvice", &json!({ "names": forms })).unwrap_or_default();
    let list = found.get("names").and_then(Value::as_array).into_iter().flatten();
    list.filter_map(|one| Some((one.get("glyph")?.as_str()?.to_owned(), ending_words(one)?))).collect()
}

impl Part for Add {
    fn room(&self) -> Room {
        Room::Size([480.0, 320.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if let Some(text) = &cx.stand.add_text {
            self.text.clone_from(text);
            cx.desk(|_, stand| stand.add_text = None);
        }
        fields::typing_lines(ui, "Name field", &mut self.text, told_as(EXAMPLES), 2, &self.cursor, ui.available_width());
        self.found.follow(ui, cx, &self.text);
        self.look(ui, cx);
        ui.add_space(groups_apart() - rows_apart());
        if let Some(text) = self.list(ui, cx) {
            self.text = text;
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        let preview = self.preview.borrow();
        button != "Add" || preview.new > 0 || !preview.there.is_empty()
    }

    /// The button says how many are new.
    fn label(&self, button: &str, _: &Cx<'_>) -> Option<Label<'static>> {
        let new = self.preview.borrow().new;
        (button == "Add" && new > 0).then(|| glyphcraft_kit::fill!("Add {new}", new = grouped(new as u64)))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Add" {
            return true;
        }
        let preview = self.preview.borrow();
        if preview.of != self.key(cx) || (preview.new == 0 && preview.there.is_empty()) {
            // Nothing to add: the rows say why.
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
