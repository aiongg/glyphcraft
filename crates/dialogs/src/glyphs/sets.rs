//! Every language, country, script and character set, to pick from: the window that 23.2.3 Add Glyph Sets and 23.5.1 New from
//! Languages share. What each needs and what the font has of it, the engine says (`fontView.listGlyphSets`,
//! `fontView.describeGlyphSets`).

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use glyphcraft_glyphquery::MAX_ENTRIES;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::glyphdata::sets::is_mark;
use glyphcraft_kit::{Cx, Room, Ui, Value, json, size};
use glyphcraft_widgets::blocks::pick_list::head;
use glyphcraft_widgets::blocks::{Count, Entry, Fill, GlyphStrip, PickList, Sign};
use glyphcraft_widgets::form;

const TABS: &[&str] = &["Languages", "Countries", "Scripts", "Character Sets"];
/// What an accent stands on in place of its letter.
const RING: char = '\u{25CC}';

#[derive(Default)]
pub struct Sets {
    /// For a font that is only to be made: nothing is there yet.
    new_font: bool,
    asked: bool,
    known: Rc<RefCell<Known>>,
}

struct Known {
    list: PickList,
    problem: Option<String>,
    /// The entry in hand and its letters.
    now: Option<(String, Vec<Sign>)>,
    /// What is ticked, and what the font lacks of it.
    lacks: Option<(BTreeSet<String>, Lacks)>,
}

/// What the font lacks of all that is ticked.
#[derive(Clone, Copy, Default)]
pub struct Lacks {
    pub composed: u64,
    pub empty: u64,
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten()
}

/// The rows of the list from the answer of the engine.
fn entries(answer: &Value, new_font: bool) -> Vec<Entry> {
    let kind = |row: &Value| row.get("kind").and_then(Value::as_str).unwrap_or_default().to_owned();
    let mut times: HashMap<String, usize> = HashMap::new();
    let mut scripts: HashMap<String, String> = HashMap::new();
    let mut only: HashMap<String, String> = HashMap::new();
    for row in list(answer, "entries") {
        match kind(row).as_str() {
            "language" => {
                *times.entry(text(row, "name")).or_default() += 1;
                if let Some((script, _)) = text(row, "id").split_once('/') {
                    only.insert(script.to_owned(), text(row, "name"));
                }
            }
            "script" => {
                scripts.insert(text(row, "id"), text(row, "name"));
            }
            _ => {}
        }
    }
    let entry = |row: &Value| {
        let (id, mut name, own) = (text(row, "id"), text(row, "name"), text(row, "ownName"));
        let group = text(row, "group");
        let mut find = text(row, "find");
        let (tab, note) = match kind(row).as_str() {
            "language" => {
                // One that is written in several scripts stands there once for each.
                let script = id.split_once('/').and_then(|(script, _)| scripts.get(script));
                let note = if own == name { String::new() } else { own };
                if let Some(script) = script.filter(|_| times.get(&name).is_some_and(|times| *times > 1)) {
                    name = format!("{name} ({script})");
                }
                (0, note)
            }
            "country" => (1, list(row, "languages").filter_map(Value::as_str).collect::<Vec<_>>().join(", ")),
            "script" => {
                let note = match number(row, "languageCount") {
                    0 => String::new(),
                    1 => only.get(&id).cloned().unwrap_or_default(),
                    many => format!("{many} languages"),
                };
                find = format!("{find}\n{}", glyphcraft_kit::engine::language_list::folded(&note));
                (2, if note == name { String::new() } else { note })
            }
            _ => (3, if name.starts_with(&group) { String::new() } else { group.clone() }),
        };
        let (has, needs) = (number(row, "has"), number(row, "needs"));
        let count = match needs {
            0 => Count::None,
            _ if new_font => Count::Number(needs),
            _ => Count::Of(has, needs),
        };
        let fixed = !new_font && row.get("listed").and_then(Value::as_bool).unwrap_or(false);
        Entry { id, name, note, find, tab, group, count, fixed }
    };
    list(answer, "entries").map(entry).collect()
}

impl Default for Known {
    /// The search and the tabs are there before the engine has answered.
    fn default() -> Known {
        Known { list: picking(Vec::new()), problem: None, now: None, lacks: None }
    }
}

fn picking(entries: Vec<Entry>) -> PickList {
    PickList::new(entries).searched().tabs(TABS).most(MAX_ENTRIES)
}

impl Known {
    fn read(session: &mut Session, new_font: bool) -> Result<Known, String> {
        let params = if new_font { json!({ "newFont": true }) } else { json!({}) };
        let answer = session.query("fontView.listGlyphSets", &params).map_err(|e| plain(&e))?;
        let last = list(&answer, "last").filter_map(Value::as_str).map(str::to_owned);
        let list = picking(entries(&answer, new_font)).ticking(last);
        Ok(Known { list, ..Known::default() })
    }
}

/// The letters the engine names, an accent on its circle. For a new font none is missing: it gets them all.
fn signs(session: &mut Session, answer: &Value, new_font: bool) -> Result<Vec<Sign>, String> {
    let data = session.glyph_data_without_document().map_err(|e| plain(&e))?;
    let sign = |row: &Value| {
        let letter = text(row, "character").chars().next().filter(|c| !c.is_control() && !c.is_whitespace());
        let letter = letter.map_or_else(String::new, |c| if is_mark(&data, c.into()) { format!("{RING}{c}") } else { c.to_string() });
        let there = new_font || row.get("there").and_then(Value::as_bool).unwrap_or(false);
        Sign { letter, name: text(row, "name"), there }
    };
    Ok(list(answer, "characters").map(sign).collect())
}

impl Sets {
    pub fn of_new_font() -> Sets {
        Sets { new_font: true, ..Sets::default() }
    }

    /// Asks the engine for the list once, and again for the letters when another row is in hand, and for the numbers when
    /// something was ticked.
    fn ask(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let (known, new_font) = (Rc::clone(&self.known), self.new_font);
        if !std::mem::replace(&mut self.asked, true) {
            cx.work(move |session, _, _| {
                let read = Known::read(session, new_font).unwrap_or_else(|problem| Known { problem: Some(problem), ..Known::default() });
                let mut known = known.borrow_mut();
                let before = std::mem::take(&mut known.list);
                *known = Known { list: read.list.after(before), ..read };
                None
            });
            ui.ctx().request_repaint();
            return;
        }
        let mut open = self.known.borrow_mut();
        if let Some(id) = open.list.now().map(|entry| entry.id.clone()).filter(|id| open.now.as_ref().is_none_or(|(of, _)| of != id)) {
            open.now = Some((id.clone(), Vec::new()));
            let known = Rc::clone(&self.known);
            cx.work(move |session, _, _| {
                let params = json!({ "entries": [&id], "newFont": new_font });
                let found = session.query("fontView.describeGlyphSets", &params).map_err(|e| plain(&e));
                match found.and_then(|answer| signs(session, &answer, new_font)) {
                    Ok(signs) => {
                        known.borrow_mut().now = Some((id, signs));
                        None
                    }
                    Err(problem) => Some(problem),
                }
            });
            ui.ctx().request_repaint();
        }
        if !new_font && open.lacks.as_ref().is_none_or(|(of, _)| of != open.list.ticked()) {
            let ticked = open.list.ticked().clone();
            open.lacks = Some((ticked.clone(), Lacks::default()));
            if ticked.is_empty() {
                return;
            }
            let known = Rc::clone(&self.known);
            cx.work(move |session, _, _| match session.query("fontView.describeGlyphSets", &json!({ "entries": &ticked, "characters": false })) {
                Ok(answer) => {
                    let lacks = Lacks { composed: number(&answer, "composed"), empty: number(&answer, "empty") };
                    known.borrow_mut().lacks = Some((ticked, lacks));
                    None
                }
                Err(e) => Some(plain(&e)),
            });
            ui.ctx().request_repaint();
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.ask(ui, cx);
        let mut known = self.known.borrow_mut();
        let Known { list, problem, now, .. } = &mut *known;
        if let Some(problem) = problem {
            form::warn(ui, problem);
            return;
        }
        let mut beside = |ui: &mut Ui, entry: &Entry| {
            head(ui, &entry.name, &entry.count.words());
            if let Some((_, signs)) = now.as_ref().filter(|(of, _)| *of == entry.id) {
                GlyphStrip::new(signs).show(ui);
            }
        };
        list.show(ui, Fill::default().beside(&mut beside));
    }

    pub fn room() -> Room {
        Room::Size([size::PICKED + size::BESIDE, size::LISTED + 80.0])
    }

    pub fn ticked(&self) -> BTreeSet<String> {
        self.known.borrow().list.ticked().clone()
    }

    pub fn lacks(&self) -> Lacks {
        self.known.borrow().lacks.as_ref().map(|(_, lacks)| *lacks).unwrap_or_default()
    }

    /// Esc empties the search first.
    pub fn escape(&mut self) -> bool {
        self.known.borrow_mut().list.clear_search()
    }
}
