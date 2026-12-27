//! 23.2.11 Paste Special: what to take from the copied glyphs, and onto which glyphs.
//!
//! The dialog asks for the text of the clipboard when it opens, and takes another one with ⌘V. The list is what the command itself
//! answers on a copy of the font.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use egui::{Align, Align2, Event, FontId, Label, Layout, RichText, Sense, ViewportId, vec2};
use glyphcraft_kit::controls::{ask_paste, check, fresh, words_in};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::part::Room;
use glyphcraft_kit::{Cx, Front, Look, Part, Ui, Value, gap, json, plain, size};
use glyphcraft_widgets::acting::targets;
use glyphcraft_widgets::choose::radios;
use glyphcraft_widgets::form;

use super::{character, names, picture};

const COMMAND: &str = "edit.pasteSpecial";
/// The clipboard has answered after so many frames, or it is empty.
const FRAMES: u32 = 10;
/// Where dialogs are no windows of their own, they stay in the font's window after so many frames.
const MEASURED: u32 = 3;
/// The height of one glyph of the list.
const ROW: f32 = 30.0;

/// What can be taken: the label and the engine's word for it. The first is all of them, and stands alone.
const PARTS: [(&str, &str); 9] = [
    ("Everything", "all"),
    ("This Master", "activeLayer"),
    ("Background", "background"),
    ("Left", "lsb"),
    ("Right", "rsb"),
    ("Width", "width"),
    ("Links", "metricsKeys"),
    ("Glyph Properties", "properties"),
    ("Kerning Groups", "kerningGroups"),
];
/// The most warnings that are shown.
const WARNINGS: usize = 3;
/// How many of them stand in a row.
const COLUMNS: usize = 3;

/// What is chosen.
#[derive(Clone, Copy, PartialEq)]
struct Wish {
    /// Onto the selected glyphs, not those of the same name.
    selected: bool,
    /// Which of [`PARTS`].
    parts: [bool; PARTS.len()],
    components: bool,
}

/// What a preview is of: the font, its state, what is chosen and the selected glyphs.
type Key = (u64, u64, Wish, Vec<String>);

#[derive(Default)]
struct Preview {
    /// The copy of the font with the glyphs pasted, for their pictures.
    copy: Option<Session>,
    letters: Letters,
    rows: Vec<Row>,
    changed: usize,
    new: usize,
    out: usize,
    /// What else the engine says, such as which masters have no partner.
    warnings: Vec<String>,
    problem: Option<String>,
}

struct Row {
    name: String,
    character: Option<char>,
    note: String,
    wrong: bool,
}

pub struct Paste {
    wish: Wish,
    /// The copied glyphs, as the clipboard has them.
    copied: Option<Rc<str>>,
    /// The clipboard was asked, and the frames since the dialog opened.
    asked: bool,
    waited: u32,
    of: Option<Key>,
    preview: Rc<RefCell<Preview>>,
}

impl Default for Paste {
    fn default() -> Paste {
        let mut parts = [false; PARTS.len()];
        parts[0] = true;
        let wish = Wish { selected: false, parts, components: false };
        Paste { wish, copied: None, asked: false, waited: 0, of: None, preview: Rc::default() }
    }
}

/// Words of the engine with a capital in front.
fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// The names of the copied glyphs in a text; none if it is something else.
fn copied_names(text: &str) -> Vec<String> {
    let Ok(clip) = text.parse::<Value>() else { return Vec::new() };
    let glyphs = clip.get("glyphs").and_then(Value::as_array).into_iter().flatten();
    glyphs.filter_map(|copied| copied.get("glyph")?.get("name")?.as_str().map(str::to_owned)).collect()
}

impl Preview {
    fn of(session: &Session, params: &Value) -> Preview {
        let worked = session.detached().and_then(|copy| {
            let mut copy = Session::from(copy.session());
            let answer = copy.execute(COMMAND, params)?;
            Ok((copy, answer))
        });
        let (copy, answer) = match worked {
            Ok(worked) => worked,
            Err(e) => return Preview { problem: Some(plain(&e)), ..Preview::default() },
        };
        let Some(font) = copy.active().map(|doc| &doc.font) else { return Preview::default() };
        let (changed, mut new) = (names(&answer, "glyphs"), names(&answer, "added"));
        // Those the pasted ones are built with come along.
        new.extend(names(&answer, "baseGlyphs"));
        let row = |name: &String, note: &str| Row { name: name.clone(), character: character(font, name), note: note.to_owned(), wrong: false };
        let mut rows: Vec<Row> = changed.iter().map(|name| row(name, "")).chain(new.iter().map(|name| row(name, "new"))).collect();
        let places: HashMap<String, usize> = rows.iter().enumerate().map(|(at, row)| (row.name.clone(), at)).collect();
        let mut out = 0;
        for skipped in answer.get("skipped").and_then(Value::as_array).into_iter().flatten() {
            let said = |key: &str| skipped.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
            let (name, note) = (said("glyph"), said("reason"));
            // One that is pasted can lack a part of it.
            if let Some(row) = places.get(&name).and_then(|at| rows.get_mut(*at)) {
                (row.note, row.wrong) = (note, true);
            } else {
                out += 1;
                rows.push(Row { character: character(font, &name), name, note, wrong: true });
            }
        }
        rows.sort_by_key(|row| !row.wrong);
        let warnings = names(&answer, "warnings").iter().take(WARNINGS).map(|said| sentence(said)).collect();
        Preview { rows, warnings, changed: changed.len(), new: new.len(), out, copy: Some(copy), ..Preview::default() }
    }

    fn count(&self) -> String {
        let mut said = vec![match self.changed {
            1 => "1 glyph changes".to_owned(),
            count => format!("{count} glyphs change"),
        }];
        if self.new > 0 {
            said.push(format!("{} new", self.new));
        }
        if self.out > 0 {
            said.push(format!("{} left out", self.out));
        }
        said.join(", ")
    }
}

impl Paste {
    /// Takes the text of the clipboard.
    fn read(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if !fresh(ui) {
            return;
        }
        // The first frame of a dialog is drawn in the font's window, to measure it. The text would go there.
        if !self.asked && (ui.ctx().viewport_id() != ViewportId::ROOT || self.waited >= MEASURED) {
            self.asked = true;
            ask_paste(ui.ctx());
        }
        if self.waited <= FRAMES {
            self.waited = self.waited.saturating_add(1);
            ui.ctx().request_repaint();
        }
        let text =
            ui.input(|input| input.events.iter().rev().find_map(|event| if let Event::Paste(text) = event { Some(text.clone()) } else { None }));
        let Some(text) = text.filter(|text| self.copied.as_deref() != Some(text)) else { return };
        let names = copied_names(&text);
        let targets = targets(cx);
        // Copied glyphs that are not among the selected ones are meant for these.
        self.wish.selected = self.wish.components || (!targets.is_empty() && !targets.iter().any(|target| names.contains(target)));
        self.copied = (!names.is_empty()).then(|| text.into());
        self.of = None;
    }

    /// What the command gets, or why there is nothing to do.
    fn params(&self, cx: &Cx<'_>, targets: &[String]) -> Result<Value, &'static str> {
        let Some(copied) = &self.copied else { return Err("") };
        let Wish { selected, parts, components } = self.wish;
        if selected && targets.is_empty() {
            return Err("No glyph is selected");
        }
        let mode = match (components, selected) {
            (true, _) => "asComponents",
            (false, true) => "selected",
            (false, false) => "sameName",
        };
        let mut params = json!({ "json": &**copied, "mode": mode });
        let Some(map) = params.as_object_mut() else { return Err("") };
        if let Some(master) = cx.master() {
            map.insert("master".to_owned(), json!(master));
        }
        if selected {
            map.insert("targets".to_owned(), json!(targets));
        }
        if components {
            map.insert("allMasters".to_owned(), json!(true));
        } else {
            let parts: Vec<&str> = PARTS.iter().zip(parts).filter(|(_, on)| *on).map(|((_, part), _)| *part).collect();
            if parts.is_empty() {
                return Err("Choose what to take");
            }
            map.insert("parts".to_owned(), json!(parts));
        }
        Ok(params)
    }

    /// Has the preview worked out again when the font, the selection or what is chosen is another.
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        let targets = targets(cx);
        let key = (doc.id, doc.revision, self.wish, targets);
        if self.of.as_ref() == Some(&key) {
            return;
        }
        let params = self.params(cx, &key.3);
        self.of = Some(key);
        let preview = Rc::clone(&self.preview);
        match params {
            Ok(params) => cx.work(move |session, _, _| {
                *preview.borrow_mut() = Preview::of(session, &params);
                None
            }),
            Err(why) => *preview.borrow_mut() = Preview { problem: Some(why.to_owned()), ..Preview::default() },
        }
        ui.ctx().request_repaint();
    }

    /// A row of ticks in columns.
    fn ticks(&mut self, ui: &mut Ui, from: usize) {
        let width = (ui.available_width() / COLUMNS as f32).floor();
        ui.spacing_mut().item_spacing.x = 0.0;
        for (at, (label, _)) in PARTS.iter().enumerate().skip(from).take(COLUMNS) {
            let on = self.wish.parts.get(at).is_some_and(|on| *on);
            let now = ui.allocate_ui_with_layout(vec2(width, size::CONTROL), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(width);
                check(ui, label, on)
            });
            let Some(now) = now.inner else { continue };
            // Everything holds the others, so it is either that or some of them.
            for (other, part) in self.wish.parts.iter_mut().enumerate() {
                if other == at {
                    *part = now;
                } else if now && (at == 0 || other == 0) {
                    *part = false;
                }
            }
        }
    }
}

impl Part for Paste {
    fn room(&self) -> Room {
        Room::Size([548.0, 440.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.read(ui, cx);
        let look = Look::of(ui);
        form::row(ui, "Onto", |ui| {
            if let Some(at) = radios(ui, "Onto", usize::from(self.wish.selected), &["Glyphs of the Same Name", "Selected Glyphs"]) {
                self.wish.selected = at == 1;
                // A glyph can't be a component of itself.
                self.wish.components &= self.wish.selected;
            }
        });
        let takes = !self.wish.components;
        for from in (0..PARTS.len()).step_by(COLUMNS) {
            form::row(ui, if from == 0 { "What" } else { "" }, |ui| ui.add_enabled_ui(takes, |ui| self.ticks(ui, from)));
        }
        form::row(ui, "", |ui| {
            if let Some(now) = check(ui, "As Components", self.wish.components) {
                self.wish.components = now;
                self.wish.selected |= now;
            }
            ui.label(RichText::new("on top of what is there").size(size::SMALL).color(look.quiet));
        });
        ui.add_space(gap::S);
        if self.copied.is_none() {
            if self.waited > FRAMES {
                form::warn(ui, "No glyphs are copied. Copy some in the Glyphs view first.");
            }
            return;
        }
        self.look(ui, cx);
        let preview = self.preview.borrow();
        if let Some(problem) = &preview.problem {
            form::warn(ui, problem);
            return;
        }
        ui.label(RichText::new(preview.count()).size(size::SMALL).color(look.quiet));
        for warning in &preview.warnings {
            ui.add(Label::new(RichText::new(warning).size(size::SMALL).color(look.warn)).wrap());
        }
        let drawn = preview.copy.as_ref().and_then(|copy| copy.active()).zip(cx.master());
        let (list, height) = form::listing(ui, ROW, preview.rows.len());
        list.show_rows(ui, height, preview.rows.len(), |ui, shown| {
            for row in preview.rows.get(shown).unwrap_or_default() {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let (place, rest) = rect.split_left_right_at_x(rect.left() + ROW);
                if let Some((doc, master)) = drawn {
                    picture(ui, place, &preview.letters, doc, &row.name, master, row.character);
                }
                let (name, note) = rest.split_left_right_at_x(rest.left() + rest.width() * 0.4);
                words_in(ui, name.shrink2(vec2(gap::S, 0.0)), &row.name, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
                let color = if row.wrong { look.warn } else { look.quiet };
                words_in(ui, note, &row.note, FontId::proportional(size::SMALL), color, Align2::LEFT_CENTER);
                if row.wrong {
                    response.on_hover_text(&row.note);
                }
            }
        });
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        let preview = self.preview.borrow();
        button != "Paste" || (self.copied.is_some() && preview.changed + preview.new > 0)
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Paste" {
            return true;
        }
        let Ok(params) = self.params(cx, &targets(cx)) else { return false };
        cx.work(move |session, desk, stand| {
            let answer = match session.execute(COMMAND, &params) {
                Ok(answer) => answer,
                Err(e) => return Some(plain(&e)),
            };
            match stand.front {
                // What was pasted is selected.
                Front::Glyphs => stand.picked = names(&answer, "glyphs").into_iter().chain(names(&answer, "added")).collect(),
                Front::Tab(id) => {
                    if let Some(tab) = desk.tab_mut(id) {
                        tab.selection = Default::default();
                    }
                }
            }
            None
        });
        true
    }
}
