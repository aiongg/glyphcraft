//! What the pages Font, Masters and Exports share: the rows of the things they show, as the engine describes them, with a
//! field for each kind of value, further languages, and the search behind the **+**.
//!
//! A row is drawn from an [`Answer`] and changes what that answer is about. So a field that is still being edited when another
//! master is chosen goes to the master it was opened for.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use craft::ui::choice::Switch;
use craft::ui::contract::{Bind, Props as _, Show as _};
use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{check, clip_free, fresh, icon_button, longer, no_cut, pick, words};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::beside::About;
use glyphcraft_kit::engine::fontinfo::{Names, names};
use glyphcraft_kit::message::sign_at;
use glyphcraft_kit::{Cx, Label, Look, Now, Stand, Value, Way, fill, gap, json, ours, own, size, t, way};
use glyphcraft_widgets::fields::{Cursor, Line, Num, SEVERAL};
use glyphcraft_widgets::finder::{Choice, Finder};
use glyphcraft_widgets::form::{LABEL, note, row, tall_row, warn};
use glyphcraft_widgets::{Answer, Asked};

use crate::carry::{self, Arrived};
use crate::values::Values;
use crate::{entries, languages, palettes};

/// The language that counts for every language a name has no text in.
const MAIN: &str = "dflt";
/// The column of the names of rare entries, which are longer.
const ENTRY: f32 = 210.0;
/// The column of the names in a value that has several lines, such as one for each language.
const PART: f32 = 110.0;
const UNKNOWN: &str = "This entry is unknown. It is kept in the file and changes nothing in the export.";

/// Changes the font for the window, and keeps what the engine refused: the foot of the window says it.
#[derive(Clone, Default)]
pub struct Hand(Rc<RefCell<Said>>);

/// Whether a text that was given to the font ([`Hand::typed`]) is still to come there: a command or a drag can hold it up. The
/// work that brings it has the other end, and is gone once it is done or given up.
pub struct Underway(Weak<()>);

impl Underway {
    pub fn is_on(&self) -> bool {
        self.0.strong_count() > 0
    }
}

/// What stands at the foot of the window.
#[derive(Clone, Default)]
pub struct Said {
    pub words: String,
    /// It was done, and this is what else came of it.
    pub done: bool,
}

impl Hand {
    pub fn run(&self, cx: &Cx<'_>, command: &'static str, params: Value) {
        self.work(cx, move |session| session.execute(command, &params).map(|_| ()).map_err(|e| glyphcraft_kit::plain(&e)));
    }

    /// More than one command. Send them with [`batch`], so that one Undo takes them back; `session.one_step` is for work
    /// where a command needs the answer of the one before.
    pub fn work(&self, cx: &Cx<'_>, work: impl FnOnce(&mut Session) -> Result<(), String> + Clone + 'static) {
        let said = Rc::clone(&self.0);
        cx.work(move |session, _, stand| keep(&said, session, stand, |session| Said { words: work(session).err().unwrap_or_default(), done: false }));
    }

    /// Runs a command for a text that is given later than it was typed, after a pause or when the page goes. The font can take it
    /// much later, when this window may be gone: a text that it doesn't take is told of in the main window, too.
    pub fn typed(&self, cx: &Cx<'_>, command: &'static str, params: Value) -> Underway {
        let said = Rc::clone(&self.0);
        let way = Rc::new(());
        let underway = Underway(Rc::downgrade(&way));
        cx.typed(About::of(command, &params), move |session, _, stand| {
            let mut left_out = None;
            keep(&said, session, stand, |session| {
                let words = session.execute(command, &params).err().map(|e| glyphcraft_kit::plain(&e)).unwrap_or_default();
                left_out = (!words.is_empty()).then(|| format!("What you typed was left out: {words}"));
                Said { words, done: false }
            });
            drop(way);
            left_out
        });
        underway
    }

    /// Runs a command that can change more than was asked for, and says what its answer has under `warnings`.
    pub fn run_and_tell(&self, cx: &Cx<'_>, command: &'static str, params: Value) {
        self.work_and_tell(cx, move |session| {
            session.execute(command, &params).map(|answer| warnings(&answer)).map_err(|e| glyphcraft_kit::plain(&e))
        });
    }

    /// As [`Hand::work`], for work that gives what else came of it.
    pub fn work_and_tell(&self, cx: &Cx<'_>, work: impl FnOnce(&mut Session) -> Result<String, String> + Clone + 'static) {
        let said = Rc::clone(&self.0);
        cx.work(move |session, _, stand| {
            keep(&said, session, stand, |session| match work(session) {
                Ok(words) => Said { words, done: true },
                Err(words) => Said { words, done: false },
            })
        });
    }

    /// Says why something that was entered can't be used.
    pub fn say(&self, words: &str) {
        *self.0.borrow_mut() = Said { words: words.to_owned(), done: false };
    }

    /// Says what came of work that was done elsewhere, or why it was not done.
    pub fn tell(&self, came: Result<String, String>) {
        let done = came.is_ok();
        *self.0.borrow_mut() = Said { words: came.unwrap_or_else(|words| words), done };
    }

    pub fn said(&self) -> Said {
        self.0.borrow().clone()
    }

    pub fn clear(&self) {
        *self.0.borrow_mut() = Said::default();
    }
}

/// Keeps what `work` says. What is refused because a command works on the font says nothing, as the message of that command does,
/// and neither does what is done again later.
fn keep(said: &RefCell<Said>, session: &mut Session, stand: &Stand, work: impl FnOnce(&mut Session) -> Said) -> Option<String> {
    let (away, held) = (session.refused_away(), session.refused_held());
    let words = work(session);
    if session.refused_away() == away && !(stand.comes_again && session.refused_held() != held) {
        *said.borrow_mut() = words;
    }
    None
}

/// Several commands as one change: one step of Undo called `label`, and the engine looks over the font once for all of them.
pub fn batch(session: &mut Session, label: &str, steps: Vec<(&str, Value)>) -> Result<(), String> {
    if steps.is_empty() {
        return Ok(());
    }
    let steps: Vec<Value> = steps.into_iter().map(|(command, params)| json!({"command": command, "params": params})).collect();
    let done = session.execute("command.batch", &json!({"label": label, "steps": steps}));
    done.map(|_| ()).map_err(|e| {
        let words = glyphcraft_kit::plain(&e);
        // Without the number of the step and the name of its command.
        let own = words.split_once("`) failed: ").map_or(&*words, |(_, own)| own);
        let own = own.split_once(": ").filter(|(name, _)| name.contains('.') && !name.contains(' ')).map_or(own, |(_, own)| own);
        let mut letters = own.chars();
        letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
    })
}

/// The step that changes one row of one thing: `at` is a master's id or the place of an export.
pub fn row_step(scope: &str, at: &Value, key: &str, edit: Value) -> (&'static str, Value) {
    ("font.info.editRow", json!({"scope": scope, "targets": [at], "row": {"kind": "param", "key": key}, "edit": edit}))
}

/// What an answer has under `warnings`, a line for each.
pub fn warnings(answer: &Value) -> String {
    answer
        .get("warnings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(glyphcraft_kit::sentence)
        .collect::<Vec<_>>()
        .join("\n")
}

/// One row of the engine's answer.
#[derive(Clone, Copy)]
pub struct Row<'a>(pub &'a Value);

impl<'a> Row<'a> {
    pub fn text(self, key: &str) -> &'a str {
        self.0.get(key).and_then(Value::as_str).unwrap_or_default()
    }

    pub fn key(self) -> &'a str {
        self.text("key")
    }

    pub fn label(self) -> &'a str {
        entries::label(self.key()).unwrap_or_else(|| self.text("label"))
    }

    /// [`Row::label`] as it shows. An unknown entry keeps the name it has in the file.
    pub fn title(self) -> Label<'a> {
        if self.is("unknown") { own(self.label()) } else { ours(self.label()) }
    }

    pub fn is(self, key: &str) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn is_field(self) -> bool {
        self.text("kind") == "field"
    }

    pub fn number(self, key: &str) -> Option<f64> {
        self.0.get(key).and_then(Value::as_f64)
    }

    /// The number under `key` that all things of the row have, or how far apart theirs are.
    pub fn now(self, key: &str) -> Now {
        let range = self.0.get("ranges").map_or(&self.0["range"], |ranges| &ranges[key]);
        Now::told(self.number(key), range)
    }

    pub fn occurrence(self) -> u64 {
        self.0.get("occurrence").and_then(Value::as_u64).unwrap_or(0)
    }

    pub fn editor(self, key: &str) -> Option<&'a Value> {
        self.0.get("editor")?.get(key)
    }

    pub fn editor_kind(self) -> &'a str {
        self.editor("kind").and_then(Value::as_str).unwrap_or_default()
    }

    fn list(self, key: &str) -> Vec<String> {
        let items = self.editor(key).and_then(Value::as_array);
        items.map(|items| items.iter().map(plain).collect()).unwrap_or_default()
    }

    /// `None` when the things the row is of have different values.
    pub fn value(self) -> Option<&'a Value> {
        if self.is("mixed") { None } else { self.0.get("value") }
    }

    /// The text of each language.
    pub fn languages(self) -> Vec<(&'a str, &'a str)> {
        let all = self.editor("languages").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        all.iter().filter_map(|entry| Some((entry.get("language")?.as_str()?, entry.get("value")?.as_str()?))).collect()
    }

    /// What the engine warns of, and why it wouldn't take the value.
    pub fn sentences(self) -> impl Iterator<Item = &'a str> {
        let warnings = self.0.get("warnings").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        warnings.iter().filter_map(Value::as_str).chain(self.0.get("refusal").and_then(Value::as_str))
    }

    /// The rows of a list of the answer.
    pub fn all(answer: &'a Value, list: &str) -> Vec<Row<'a>> {
        answer.get(list).and_then(Value::as_array).map(|rows| rows.iter().map(Row).collect()).unwrap_or_default()
    }

    pub fn find(answer: &'a Value, list: &str, key: &str) -> Option<Row<'a>> {
        Row::all(answer, list).into_iter().find(|row| row.key() == key)
    }
}

/// The text of a name that counts for all languages; `None` when the chosen ones differ.
pub fn main_text(field: Row<'_>) -> Option<String> {
    if field.is("mixed") {
        return None;
    }
    Some(match field.value() {
        Some(_) if field.editor_kind() == "languages" => {
            field.languages().iter().find(|(tag, _)| *tag == MAIN).map_or("", |(_, text)| *text).to_owned()
        }
        value => value.map(plain).unwrap_or_default(),
    })
}

/// The sentences under a field. Of many, which come from many chosen masters or exports, the first stands for all.
pub fn tell<'a>(ui: &mut Ui, sentences: impl Iterator<Item = &'a str>) {
    let all: Vec<&str> = sentences.collect();
    let shown = if all.len() > 2 { 1 } else { all.len() };
    all.iter().take(shown).for_each(|sentence| warn(ui, sentence));
    if all.len() > shown {
        warn(ui, &format!("And {} more", all.len().saturating_sub(shown)));
    }
}

/// What is wrong with a text that the engine takes as it is.
pub fn caution(key: &str, text: &str) -> Option<&'static str> {
    let text = text.trim();
    // A name such as {{{familyName}}} stands for the value of another field.
    if text.is_empty() || text.contains("{{{") {
        return None;
    }
    match key {
        "designerURL" | "manufacturerURL" | "licenseURL" if !["https://", "http://"].iter().any(|start| text.starts_with(start)) => {
            Some("A web address starts with https://.")
        }
        "vendorID" if text.chars().count() != 4 => Some("A Vendor ID has four characters."),
        _ => None,
    }
}

/// A number that is stored as one or as text.
pub fn as_number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str()?.parse().ok())
}

/// A value as one line of words.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Bool(on) => if *on { "Yes" } else { "No" }.to_owned(),
        other => other.to_string(),
    }
}

/// What the open search adds.
enum Adding {
    Entry,
    /// A name the font doesn't have yet.
    Field,
    /// A language of the field `key`; it starts with a copy of `text`.
    Language {
        key: String,
        text: String,
        taken: Vec<String>,
        about: Rc<Value>,
    },
}

/// The rows of one scope of the font: `font`, `master` or `instance`.
pub struct Sheet {
    scope: &'static str,
    rows: Asked,
    offered: Asked,
    described: Asked,
    finder: Finder,
    adding: Option<Adding>,
    /// The row that was just added gets the cursor.
    focus: Option<(String, Cursor)>,
    /// The rows on show are still those of what was chosen before.
    late: Cell<bool>,
    values: Values,
    /// The rows chosen for Copy, and what they are of.
    marked: Vec<Mark>,
    of: Option<Rc<Value>>,
    /// What a paste brought, for the page to go on with.
    pub arrived: Arrived,
}

/// A row as Copy names it.
#[derive(Clone, PartialEq)]
pub struct Mark {
    kind: &'static str,
    key: String,
    index: u64,
}

const LINE: &str = "line";
const STEM: &str = "stem";

impl Mark {
    /// A line letters stand on, by its place in the font.
    pub fn line(index: usize) -> Mark {
        Mark { kind: LINE, key: String::new(), index: index as u64 }
    }

    /// A stem, by its place in the font.
    pub fn stem(index: usize) -> Mark {
        Mark { kind: STEM, key: String::new(), index: index as u64 }
    }

    pub fn of(row: Row<'_>) -> Mark {
        Mark { kind: if row.is_field() { "field" } else { "param" }, key: row.key().to_owned(), index: row.occurrence() }
    }
}

impl Sheet {
    pub fn new(scope: &'static str) -> Sheet {
        let focus = (scope == "font").then(|| ("familyName".to_owned(), Cursor::default()));
        Sheet {
            scope,
            rows: Asked::default(),
            offered: Asked::default(),
            described: Asked::default(),
            finder: Finder::default(),
            adding: None,
            focus,
            late: Cell::new(false),
            values: Values::default(),
            marked: Vec::new(),
            of: None,
            arrived: Arrived::default(),
        }
    }

    /// The rows of `targets`: ids of masters, places of exports, nothing for the font.
    pub fn answer(&self, ui: &Ui, cx: &Cx<'_>, targets: Option<Value>) -> Option<Answer> {
        let mut params = json!({"scope": self.scope});
        if let (Some(targets), Some(params)) = (targets, params.as_object_mut()) {
            params.insert("targets".to_owned(), targets);
        }
        let answer = self.rows.get(ui, cx, "font.info.rows", &params);
        self.late.set(answer.as_ref().is_some_and(|answer| *answer.asked != params));
        answer
    }

    /// Draws a row that a click on its name chooses, with the command key beside others. `name` is where the name stands, from
    /// the start of the row.
    fn markable(&mut self, ui: &mut Ui, row: Row<'_>, name: std::ops::Range<f32>, add: impl FnOnce(&mut Self, &mut Ui)) {
        self.markable_as(ui, &[Mark::of(row)], row.label(), Some(name), add);
    }

    /// As [`Sheet::markable`], for a row that stands for `marks`: a line, a stem, or several entries at once. Without
    /// `name` the row begins with the field of its name, which a click with the command key chooses.
    pub fn markable_as(
        &mut self,
        ui: &mut Ui,
        marks: &[Mark],
        label: &str,
        name: Option<std::ops::Range<f32>>,
        add: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let is_chosen = |sheet: &Self| marks.first().is_some_and(|mark| sheet.marked.contains(mark));
        let ground = ui.painter().add(egui::Shape::Noop);
        let row = Rect::from_min_size(way::next(ui), vec2(ui.available_width(), size::control()));
        add(self, ui);
        let Some(first) = marks.first() else { return };
        if is_chosen(self) {
            let whole = Rect::from_min_max(row.min, pos2(row.right(), ui.min_rect().bottom())).expand2(vec2(gap::xs(), 0.0));
            ui.painter().set(ground, egui::Shape::rect_filled(whole, size::RADIUS, Look::of(ui).chosen));
        }
        if name.is_none() && !ui.input(|input| input.modifiers.command) {
            return;
        }
        let name = name.unwrap_or(0.0..LABEL);
        let place = Rect::from_min_size(row.min + vec2(name.start, 0.0), vec2(name.end - name.start, size::control()));
        let response = ui.interact(Way::of(row).rect(place), ui.scope_id().with(("mark", first.kind, &first.key, first.index)), Sense::click());
        let chosen = is_chosen(self);
        // A stem has a name of the font.
        let label = if first.kind == STEM { own(label) } else { ours(label) };
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, chosen, fill!("Select {label}", label).shown()));
        if response.clicked() && fresh(ui) {
            if !ui.input(|input| input.modifiers.command) {
                self.marked = marks.to_vec();
            } else if chosen {
                self.marked.retain(|other| !marks.contains(other));
            } else {
                self.marked.extend(marks.iter().cloned());
            }
            // The keys are for the row now, not for a field.
            ui.memory_mut(|memory| {
                if let Some(field) = memory.focused() {
                    memory.surrender_focus(field);
                }
            });
        }
    }

    /// 8.7: Copy for the chosen rows, or for the whole masters or exports when no row is chosen; Paste for what `about`
    /// names, while no field has the keys.
    fn keys(&mut self, ui: &Ui, cx: &Cx<'_>, hand: &Hand, about: &Rc<Value>) {
        if self.of.as_ref() != Some(about) {
            self.of = Some(Rc::clone(about));
            self.marked.clear();
            self.values.close();
        }
        if !clip_free(ui) {
            return;
        }
        no_cut(ui);
        for event in ui.input(|input| input.events.clone()) {
            match event {
                egui::Event::Copy
                    if !self.marked.is_empty() || self.scope != "font" && about["targets"].as_array().is_none_or(|all| !all.is_empty()) =>
                {
                    let places = |kind: &str| self.marked.iter().filter(|mark| mark.kind == kind).map(|mark| mark.index).collect::<Vec<u64>>();
                    let (lines, stems) = (places(LINE), places(STEM));
                    let rows = self.marked.iter().filter(|mark| ![LINE, STEM].contains(&mark.kind));
                    let rows: Vec<Value> = rows.map(|mark| json!({"kind": mark.kind, "key": mark.key, "index": mark.index})).collect();
                    let (whole, about, ctx) = (self.marked.is_empty(), Rc::clone(about), ui.ctx().clone());
                    hand.work(cx, move |session| {
                        let text =
                            if whole { carry::copy_whole(session, &about)? } else { carry::copy_rows(session, &about, &rows, &lines, &stems)? };
                        ctx.copy_text(text);
                        // The clipboard gets it with the next frame.
                        ctx.request_repaint();
                        Ok(())
                    });
                }
                egui::Event::Paste(text) => {
                    let (about, arrived) = (Rc::clone(about), Rc::clone(&self.arrived));
                    hand.work_and_tell(cx, move |session| carry::paste(session, &about, &text, &arrived));
                }
                _ => {}
            }
        }
    }

    /// The field of `key` takes the cursor when it is shown.
    pub fn focus(&mut self, key: &str) {
        self.focus = Some((key.to_owned(), Cursor::default()));
    }

    pub fn edit(&self, cx: &Cx<'_>, hand: &Hand, about: &Value, row: Row<'_>, edit: &Value) {
        let of = json!({"kind": if row.is_field() { "field" } else { "param" }, "key": row.key(), "occurrence": row.occurrence()});
        hand.run(cx, "font.info.editRow", with(about, &[("row", of), ("edit", edit.clone())]));
    }

    /// Whether what is shown is still about the entries before.
    pub fn is_late(&self) -> bool {
        self.late.get()
    }

    fn cursor(&mut self, key: &str) -> Option<Cursor> {
        if self.focus.as_ref().is_some_and(|(_, cursor)| cursor.granted()) {
            self.focus = None;
        }
        self.focus.as_ref().filter(|(wanted, _)| wanted == key && !self.late.get()).map(|(_, cursor)| cursor.clone())
    }

    /// Opens the search for everything that can be added.
    pub fn add_entry(&mut self, ui: &Ui) {
        self.adding = Some(Adding::Entry);
        self.finder.open(ui);
    }

    /// Opens the search for the names the font doesn't have.
    pub fn add_name(&mut self, ui: &Ui) {
        self.adding = Some(Adding::Field);
        self.finder.open(ui);
    }

    /// No field gets the cursor when the page opens.
    pub fn without_focus(mut self) -> Sheet {
        self.focus = None;
        self
    }

    /// The field of the value of a rare entry; gives the edits a person made.
    pub fn value_of(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, entry: Row<'_>) -> Vec<Value> {
        let cursor = self.cursor(entry.key());
        if self.values.show(ui, cx, hand, &answer.asked, entry) { Vec::new() } else { value(ui, cx, entry, cursor) }
    }

    /// The rows under the character list of the font.
    pub fn hint_values(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, name: f32) {
        self.values.list.hint_values(ui, cx, hand, name);
    }

    /// Chooses nothing, and copies and pastes for what `about` names.
    pub fn clipboard(&mut self, ui: &Ui, cx: &Cx<'_>, hand: &Hand, about: &Rc<Value>) {
        self.keys(ui, cx, hand, about);
    }

    /// A field of one of the properties a name has. `named` is where its other languages are kept, when that is another
    /// property.
    pub fn field(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, label: &str, field: Row<'_>, named: Option<&str>) {
        let name = LABEL.min(ui.available_width() * 0.4);
        self.markable(ui, field, 0.0..name, |sheet, ui| sheet.text_field(ui, cx, hand, answer, label, field, named));
    }

    fn text_field(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, label: &str, field: Row<'_>, named: Option<&str>) {
        let speaks = field.editor_kind() == "languages";
        let more = if speaks { Some(field) } else { named.and_then(|key| Row::find(answer, "general", key)) };
        let owner = if speaks { Some(field.key()) } else { named };
        let spoken: Vec<(&str, &str)> = more.map(Row::languages).unwrap_or_default();
        let several = field.is("mixed");
        let text = match field.value() {
            _ if several => None,
            Some(_) if speaks => Some(spoken.iter().find(|(tag, _)| *tag == MAIN).map_or("", |(_, text)| *text).to_owned()),
            value => Some(value.map(plain).unwrap_or_default()),
        };
        let cursor = self.cursor(field.key());
        let removable = field.is("removable");
        let lines = if matches!(field.key(), "descriptions" | "licenses" | "sampleTexts" | "copyrights") { 2 } else { 1 };
        let mut entered = None;
        let (mut remove, mut speak) = (false, false);
        ui.push_id(field.key(), |ui| {
            let line = Line::new(ours(label), text.as_deref()).lines(lines).cursor(cursor);
            tall_row(ui, ours(label), line.height(), |ui| {
                let width = ui.available_width() - 2.0 * (size::control() + gap::s());
                entered = line.show(ui, width);
                if owner.is_some() {
                    speak = icon_button(ui, "language", "Add a language", true);
                } else {
                    ui.allocate_exact_size(vec2(size::control(), size::control()), Sense::hover());
                }
                if removable {
                    remove = icon_button(ui, "minus", "Remove", true);
                }
            });
            tell(ui, field.sentences().chain(text.as_deref().and_then(|text| caution(field.key(), text))));
        });
        let about = &answer.asked;
        if let Some(text) = entered {
            let edit = if speaks { json!({"kind": "value", "language": MAIN, "value": text}) } else { json!({"kind": "value", "value": text}) };
            self.edit(cx, hand, about, field, &edit);
        }
        if remove {
            self.edit(cx, hand, about, field, &json!({"kind": "remove"}));
        }
        if let (true, Some(owner)) = (speak, owner) {
            let taken = spoken.iter().map(|(tag, _)| (*tag).to_owned()).collect();
            self.adding = Some(Adding::Language { key: owner.to_owned(), text: text.unwrap_or_default(), taken, about: Rc::clone(about) });
            self.finder.open(ui);
        }
        if let Some(more) = more.filter(|_| !several) {
            self.language_rows(ui, cx, hand, about, more);
        }
    }

    /// A row for each further language of the field `more`.
    pub fn language_rows(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, about: &Rc<Value>, more: Row<'_>) {
        let all: Vec<(&str, &str)> = more.languages().into_iter().filter(|(tag, _)| *tag != MAIN).collect();
        let names: Vec<Label<'_>> = all.iter().map(|(tag, _)| ours(languages::name(tag))).collect();
        let column = PART + longer(ui, &names);
        for ((tag, text), name) in all.iter().zip(&names) {
            let cursor = self.cursor(&format!("{}/{tag}", more.key()));
            let (mut entered, mut remove) = (None, false);
            ui.push_id((more.key(), *tag), |ui| {
                row(ui, "", |ui| {
                    let (place, _) = ui.allocate_exact_size(vec2(column, size::control()), Sense::hover());
                    words(ui, place, name, Look::of(ui).quiet);
                    let width = ui.available_width() - 2.0 * (size::control() + gap::s());
                    entered = Line::new(name, Some(text)).cursor(cursor).show(ui, width);
                    ui.allocate_exact_size(vec2(size::control(), size::control()), Sense::hover());
                    remove = icon_button(ui, "minus", "Remove this language", true);
                });
            });
            if let Some(text) = entered {
                self.edit(cx, hand, about, more, &json!({"kind": "value", "language": tag, "value": text}));
            }
            if remove {
                self.edit(cx, hand, about, more, &json!({"kind": "removeLanguage", "language": tag}));
            }
        }
    }

    /// Opens the search for a language of the field `key`, which starts with a copy of `text`; `taken` are those it has.
    pub fn add_language(&mut self, ui: &Ui, about: &Rc<Value>, key: &str, taken: Vec<String>, text: String) {
        self.adding = Some(Adding::Language { key: key.to_owned(), text, taken, about: Rc::clone(about) });
        self.finder.open(ui);
    }

    /// The field of one name, `width` wide and without its label, with `gray` in it while it is empty; gives nothing back, what is entered counts.
    #[expect(clippy::too_many_arguments, reason = "the answer, the field and how it looks")]
    pub fn name_line(
        &mut self,
        ui: &mut Ui,
        cx: &Cx<'_>,
        hand: &Hand,
        answer: &Answer,
        field: Row<'_>,
        width: f32,
        lines: usize,
        icon: Option<&str>,
        gray: Option<&'static str>,
    ) {
        let speaks = field.editor_kind() == "languages";
        let text = main_text(field);
        let mut line = Line::new(ours(field.label()), text.as_deref()).lines(lines).cursor(self.cursor(field.key()));
        if let Some(icon) = icon {
            line = line.icon(icon);
        }
        if let Some(gray) = gray {
            line = line.gray(gray);
        }
        if let Some(text) = line.show(ui, width) {
            let edit = if speaks { json!({"kind": "value", "language": MAIN, "value": text}) } else { json!({"kind": "value", "value": text}) };
            self.edit(cx, hand, &answer.asked, field, &edit);
        }
    }

    /// Rare entries. The name of an unknown one is gray, with a sign that says what that means.
    pub fn entries<'a>(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, entries: impl Iterator<Item = Row<'a>>) {
        for entry in entries {
            self.entry(ui, cx, hand, answer, entry);
        }
    }

    /// A rare entry: a switch, its name, a field for its kind of value, and −.
    fn entry(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, entry: Row<'_>) {
        // The switch at the start of the row stays free.
        let from = size::control() + 2.0 * gap::s();
        // So does the sign of an unknown one at the end of its name.
        let sign = if entry.is("unknown") { size::control() } else { 0.0 };
        let to = from + ENTRY.min(ui.available_width() * 0.35) - sign;
        self.markable(ui, entry, from..to, |sheet, ui| sheet.entry_row(ui, cx, hand, answer, entry));
    }

    fn entry_row(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, entry: Row<'_>) {
        let on = entry.is("enabled");
        let cursor = self.cursor(entry.key());
        let mut edits: Vec<Value> = Vec::new();
        ui.push_id((entry.key(), entry.occurrence()), |ui| {
            let height = height_of(entry);
            let width = ui.available_width();
            let align = if height > size::control() { Align::Min } else { Align::Center };
            ui.allocate_ui_with_layout(vec2(width, height), way::from_start(align), |ui| {
                ui.set_min_height(height);
                ui.spacing_mut().item_spacing.x = gap::s();
                if entry.is_field() {
                    ui.allocate_exact_size(vec2(size::control() + gap::s(), size::control()), Sense::hover());
                } else {
                    ui.allocate_ui_with_layout(vec2(size::control() + gap::s(), size::control()), way::from_start(Align::Center), |ui| {
                        ui.set_width(size::control() + gap::s());
                        let tip = t(if on { "Switch off" } else { "Switch on" });
                        let switch = Switch::new(Bind::given(on)).id_salt("on").tooltip(tip).show(ui);
                        if let Some(on) = switch.events.committed() {
                            edits.push(json!({"kind": "enabled", "value": *on}));
                        }
                    });
                }
                let (place, response) = ui.allocate_exact_size(vec2(ENTRY.min(width * 0.35), size::control()), Sense::hover());
                let label = entry.title();
                let known = !entry.is("unknown");
                let mut named = place;
                if !known {
                    let way = Way::of(place);
                    let (before, sign) = place.split_left_right_at_x(place.right() - size::control());
                    let sign = way.rect(sign);
                    named = way.rect(before);
                    let under = ui.interact(sign, ui.scope_id().with("unknown"), Sense::hover());
                    sign_at(ui, sign, under, UNKNOWN);
                }
                words(ui, named, &label, if on && known { Look::of(ui).text } else { Look::of(ui).quiet });
                response.on_hover_text(label.shown());
                let width = ui.available_width() - size::control() - gap::s();
                ui.allocate_ui_with_layout(vec2(width, height), way::layout(Layout::top_down(Align::Min)), |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = gap::xs();
                    if !self.values.show(ui, cx, hand, &answer.asked, entry) {
                        edits.extend(value(ui, cx, entry, cursor));
                    }
                });
                if entry.is("removable") && icon_button(ui, "minus", "Remove", true) {
                    edits.push(json!({"kind": "remove"}));
                }
            });
            tell(ui, entry.sentences());
        });
        for edit in edits {
            self.edit(cx, hand, &answer.asked, entry, &edit);
        }
    }

    /// Shows the open search and adds what was taken. `switches` are entries that are settings of the font, by the key of
    /// the setting; the one taken is given back.
    pub fn finder(
        &mut self,
        ui: &mut Ui,
        cx: &Cx<'_>,
        hand: &Hand,
        about: &Rc<Value>,
        switches: &[(&str, &'static str, &'static str)],
    ) -> Option<String> {
        self.keys(ui, cx, hand, about);
        match self.adding.take()? {
            Adding::Field => {
                let offered = self.offered.get(ui, cx, "font.info.listFields", &json!({"scope": self.scope}));
                let choices = entries::fields(offered.as_deref());
                if let Some(key) = self.finder.show(ui, "Add a name", &choices) {
                    let (_, key) = key.split_once(':')?;
                    self.focus(key);
                    hand.run(cx, "font.info.addField", with(about, &[("key", json!(key))]));
                } else if self.finder.is_open() {
                    self.adding = Some(Adding::Field);
                }
            }
            Adding::Entry => {
                let offered = self.offered.get(ui, cx, "font.info.listFields", &json!({"scope": self.scope}));
                let described = self.described.get(ui, cx, "font.customParameters.describe", &json!({"scope": self.scope}));
                let mut choices = entries::fields(offered.as_deref());
                choices.extend(switches.iter().map(|(key, name, what)| Choice {
                    key: format!("switch:{key}"),
                    name: t(name).to_owned(),
                    also: (*name).to_owned(),
                    what: t(what).to_owned(),
                }));
                choices.extend(entries::entries(described.as_deref()));
                if let Some(key) = self.finder.show(ui, "Add an entry", &choices) {
                    let (kind, key) = key.split_once(':')?;
                    self.focus(key);
                    match kind {
                        "field" => hand.run(cx, "font.info.addField", with(about, &[("key", json!(key))])),
                        "switch" => return Some(key.to_owned()),
                        _ => {
                            let mut more = vec![("name", json!(key))];
                            more.extend(entries::first_value(key).map(|value| ("value", value)));
                            hand.run(cx, "font.customParameters.add", with(about, &more));
                        }
                    }
                } else if self.finder.is_open() {
                    self.adding = Some(Adding::Entry);
                }
            }
            Adding::Language { key, text, taken, about } => {
                let known: Vec<&str> = taken.iter().map(String::as_str).collect();
                if let Some(tag) = self.finder.show(ui, "Add a language", &languages::choices(&known)) {
                    self.focus(&format!("{key}/{tag}"));
                    let of = json!({"kind": "field", "key": key});
                    let edit = json!({"kind": "addLanguage", "language": tag, "value": text});
                    hand.run(cx, "font.info.editRow", with(&about, &[("row", of), ("edit", edit)]));
                } else if self.finder.is_open() {
                    self.adding = Some(Adding::Language { key, text, taken, about });
                }
            }
        }
        None
    }
}

/// `about`, the scope and the targets of an answer, with more parameters.
pub fn with(about: &Value, more: &[(&str, Value)]) -> Value {
    let mut params = about.as_object().cloned().unwrap_or_default();
    params.extend(more.iter().map(|(key, value)| ((*key).to_owned(), value.clone())));
    Value::Object(params)
}

/// How many lines the field of an entry has.
fn lines_of(entry: Row<'_>) -> usize {
    match entry.editor_kind() {
        "lines" => 3,
        "code" => 4,
        _ => 1,
    }
}

fn height_of(entry: Row<'_>) -> f32 {
    let rows = match entry.editor_kind() {
        // A line for a palette's name and one for its colors, at least.
        _ if entry.key() == palettes::ENTRY => 2,
        "multiMenu" => entry.list("choices").len(),
        "dict" => entry.value().and_then(Value::as_object).map_or(1, |entries| entries.len()),
        "localized" | "languages" => entry.languages().len(),
        _ => return Line::new("", None).lines(lines_of(entry)).height(),
    };
    let rows = rows.max(1) as f32;
    rows * size::control() + (rows - 1.0) * gap::xs()
}

/// The field for the value of an entry; gives the edits a person made.
fn value(ui: &mut Ui, cx: &Cx<'_>, entry: Row<'_>, cursor: Option<Cursor>) -> Vec<Value> {
    let width = ui.available_width();
    let shown = entry.value();
    let name = entry.key();
    let set = |value: Value| vec![json!({"kind": "value", "value": value})];
    match entry.editor_kind() {
        "bool" => check(ui, "Yes", shown.is_some_and(|value| value.as_bool().unwrap_or_else(|| value.as_f64() == Some(1.0))))
            .map(|on| set(json!(on)))
            .unwrap_or_default(),
        "number" => {
            let number = shown.and_then(as_number);
            let field = match (shown, entry.now("value")) {
                (Some(_), _) => Num::new(own(name), number.unwrap_or(0.0)),
                (None, now @ Now::Several(_)) => Num::now(own(name), now),
                // Texts among them are no numbers.
                (None, Now::One(_)) => Num::shared(own(name), None),
            };
            field.show(ui, width.min(110.0)).map(|number| set(json!(number))).unwrap_or_default()
        }
        kind @ ("menu" | "master" | "axis") => {
            let now = if kind == "master" { entry.editor("master").map(plain) } else { shown.map(plain) }.unwrap_or_default();
            // What is stored, and what is shown.
            let choices: Vec<(String, Label<'static>)> = match kind {
                "master" => cx.font().map(|font| font.masters.iter().map(|m| (m.id.clone(), own(m.name.clone()))).collect()).unwrap_or_default(),
                "axis" => cx.font().map(|font| font.axes.iter().map(|a| (a.tag.clone(), own(a.name.clone()))).collect()).unwrap_or_default(),
                _ => entry.list("choices").into_iter().map(|choice| (choice.clone(), ours(choice))).collect(),
            };
            let mut labels: Vec<Label<'static>> = choices.iter().map(|(_, label)| label.clone()).collect();
            let at = choices.iter().position(|(stored, _)| *stored == now).unwrap_or_else(|| {
                labels.push(if shown.is_some() { own(now) } else { SEVERAL.into() });
                choices.len()
            });
            let picked = pick(ui, own(name), at, &labels, width.min(280.0)).and_then(|at| choices.get(at));
            picked.map(|(stored, _)| set(json!(stored))).unwrap_or_default()
        }
        "multiMenu" => {
            let on = entry.list("on");
            let has = |choice: &str| on.iter().any(|item| item.eq_ignore_ascii_case(choice));
            let choices = entry.list("choices");
            // The masters of a list that names some, or words of the app.
            let of_the_font = names::names_of(name) != Names::Nothing;
            let mut edits = Vec::new();
            for choice in &choices {
                let label = if of_the_font { own(choice) } else { ours(choice) };
                if let Some(now) = check(ui, label, has(choice)) {
                    let list: Vec<&String> = choices.iter().filter(|other| if *other == choice { now } else { has(other) }).collect();
                    edits = set(json!(list));
                }
            }
            edits
        }
        "dict" => {
            let mut edits = Vec::new();
            for (key, value) in shown.and_then(Value::as_object).into_iter().flatten() {
                part(ui, &own(key), PART, |ui, width| {
                    if let Some(text) = Line::new(own(key), Some(&plain(value))).show(ui, width) {
                        edits.push(json!({"kind": "value", "entry": key, "value": text}));
                    }
                });
            }
            edits
        }
        "localized" | "languages" => {
            let mut edits = Vec::new();
            let all = entry.languages();
            let name = |tag: &str| if tag == MAIN { Label::from("All languages") } else { ours(languages::name(tag)).whole() };
            let names: Vec<Label<'static>> = all.iter().map(|(tag, _)| name(tag)).collect();
            let column = PART + longer(ui, &names);
            for ((tag, text), name) in all.into_iter().zip(&names) {
                part(ui, name, column, |ui, width| {
                    if let Some(text) = Line::new(own(tag), Some(text)).cursor(cursor.clone().filter(|_| tag == MAIN)).show(ui, width) {
                        edits.push(json!({"kind": "value", "language": tag, "value": text}));
                    }
                });
            }
            edits
        }
        "text" | "lines" | "code" => {
            let text = shown.map(|value| match value {
                Value::Array(items) => items.iter().map(plain).collect::<Vec<_>>().join("\n"),
                other => plain(other),
            });
            let mut line = Line::new(own(name), text.as_deref()).lines(lines_of(entry)).cursor(cursor);
            if entry.editor_kind() == "code" {
                line = line.mono();
            }
            let entered = line.show(ui, width);
            entered
                .map(|text| set(if entry.editor_kind() == "lines" { json!(text.lines().collect::<Vec<_>>()) } else { json!(text) }))
                .unwrap_or_default()
        }
        _ => {
            let (place, _) = ui.allocate_exact_size(vec2(width, size::control()), Sense::hover());
            let said = match shown {
                None => Label::from(SEVERAL),
                Some(on) if on.is_boolean() => ours(plain(on)),
                Some(value) => own(plain(value)),
            };
            words(ui, place, said, Look::of(ui).quiet);
            Vec::new()
        }
    }
}

/// A line of a value that has several, its name in a `column` at the start.
fn part(ui: &mut Ui, name: &Label<'_>, column: f32, add: impl FnOnce(&mut Ui, f32)) {
    ui.push_id(name.english(), |ui| {
        ui.allocate_ui_with_layout(vec2(ui.available_width(), size::control()), way::from_start(Align::Center), |ui| {
            let (place, _) = ui.allocate_exact_size(vec2(column, size::control()), Sense::hover());
            words(ui, place, name, Look::of(ui).quiet);
            let width = ui.available_width();
            add(ui, width);
        });
    });
}

/// A quiet sentence under a row.
pub fn aside(ui: &mut Ui, sentence: &str) {
    note(ui, sentence, Look::of(ui).quiet);
}

/// A list at the start and a page at the end, a line between them. `add` is called for the list, then for the page.
pub fn side_by_side(ui: &mut Ui, mut add: impl FnMut(&mut Ui, bool)) {
    const LIST: f32 = 190.0;
    let (all, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let way = Way::of(all);
    let edge = all.left() + LIST;
    ui.painter().vline(way.x(edge + gap::s()), all.y_range(), Look::of(ui).rule());
    let left = Rect::from_min_max(all.min, pos2(edge, all.bottom()));
    let right = Rect::from_min_max(pos2(edge + 2.0 * gap::s(), all.top()), all.max);
    for (place, is_list) in [(left, true), (right, false)] {
        let across = way::layout(Layout::top_down(Align::Min));
        let mut side = ui.new_child(UiBuilder::new().id_salt(is_list).max_rect(way.rect(place)).layout(across));
        add(&mut side, is_list);
    }
}
