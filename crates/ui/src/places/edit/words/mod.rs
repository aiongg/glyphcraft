//! The panel Text: texts to put on the canvas, a line for each press.
//!
//! | Part | Holds |
//! |---|---|
//! | the field | a text, or `/name` for a glyph without a character: the names that begin so stand under it |
//! | Words | of the languages of the font, those with the held letter |
//! | Sample texts | the sample strings of the settings, with the held letter for their placeholders |
//! | My texts | what the person kept, on this computer or in the font |
//!
//! A new line looks like the one in use. It keeps the letter one holds where it has that letter, so the words stay where
//! they are while one tries several.

mod rows;

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::Rect as Area;
use craft::host::PickRequest;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Key, Ui, Vec2};
use glyphcraft_engine::sample_strings::{as_text, groups};
use glyphcraft_model::Font;
use glyphcraft_textlayout::{Item, PLACEHOLDER};
use serde_json::{Value, json};

use self::rows::{Dress, Lines, filled};
use super::texts::{Spot, spell};
use super::typing::{self, wrap};
use super::{Canvas, Edit, IMPORT_TEXTS, font_step, item};
use crate::app::plain_text;
use crate::places::PlaceCx;
use crate::places::kit::panel::{Choice, HeadIcon, List, MenuRow, Section, Strip, StripPick, body_and_foot, empty, foot, one};
use crate::places::kit::{self, Icon};
use crate::places::proof::texts::story_in;
use crate::places::shared::doc::{Doc, MAX_TEXT};
use crate::places::shared::mine::Texts;
use crate::places::shared::order::Order;
use crate::places::shared::scripts::main_of;
use crate::places::shared::words::Words;
use crate::places::tokens::part;

craft::ui::words! {
    /// The words of the panel Text.
    pub struct TextPanelWords {
        field: "glyphcraftTextPanel.field" = "Text or /glyph name";
        source: "glyphcraftTextPanel.source" = "Texts";
        words: "glyphcraftTextPanel.words" = "Words";
        words_with: template "glyphcraftTextPanel.wordsWith" = "Words with {letter}";
        samples: "glyphcraftTextPanel.samples" = "Sample texts";
        mine: "glyphcraftTextPanel.mine" = "My texts";
        add_line: "glyphcraftTextPanel.addLine" = "Add Line";
        keep: "glyphcraftTextPanel.keep" = "Add to My Texts";
        delete: "glyphcraftTextPanel.delete" = "Delete Text";
        lists: "glyphcraftTextPanel.lists" = "Word Lists…";
        import: "glyphcraftTextPanel.import" = "Import Texts…";
        lacking: "glyphcraftTextPanel.lacking" = "Not in this font";
        full: "glyphcraftTextPanel.full" = "No room for another line";
        /// The kind of file texts are read from.
        files: "glyphcraftTextPanel.files" = "Text";
        no_window: "glyphcraftTextPanel.noWindow" = "No file window here";
        not_read: template "glyphcraftTextPanel.notRead" = "Texts not read: {why}";
    }
}

/// The name of the person's texts in the font's record.
const RECORD: &str = "edit.mine";
/// The name of the text the place Space kept there, before Edit did its work.
const SPACED: &str = "space.texts";
/// Most texts a person keeps in a font or on the computer, and most characters of one.
pub const MOST: usize = 100;
const LONGEST: usize = 16_000;
/// Most letters found by the beginning of a name.
const FOUND: usize = 12;
/// The largest file of texts that is read, in bytes.
const MOST_READ: u64 = 1_000_000;
/// Whether there is a disk to read one from.
const DISK: bool = cfg!(not(target_arch = "wasm32"));

/// The letter one holds, as it was typed, and the character words are looked for with.
struct Held {
    item: Item,
    letter: Option<char>,
}

/// The letters whose names begin as the one that is typed.
struct Names {
    order: Rc<Order>,
    begin: String,
    found: Vec<Arc<str>>,
}

/// The rows of words, and what they were made of.
struct WordRows {
    held: Option<Item>,
    from: Rc<Vec<String>>,
    order: Rc<Order>,
    rows: Rc<Vec<String>>,
}

/// The sample strings the font can show, and what they were read from.
struct Samples {
    settings: u64,
    order: Rc<Order>,
    rows: Rc<Vec<String>>,
}

/// Where the rows of the panel come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Source {
    #[default]
    Words,
    Samples,
    Mine,
}

const SOURCES: [(Source, &str); 3] = [(Source::Words, "words"), (Source::Samples, "samples"), (Source::Mine, "mine")];

/// The state of the panel.
pub struct Panel {
    find: String,
    names: Option<Names>,
    source: Source,
    words: Words,
    word_rows: Option<WordRows>,
    samples: Option<Samples>,
    /// The texts on this computer, and those of the font.
    own: Vec<String>,
    kept: Texts,
    /// What the font has under the name Space had for it.
    spaced: Texts,
    /// The row that was pressed last.
    on: Option<String>,
    /// The text written on the canvas last, and the letters it was written as ([`set_of`]).
    put: Option<(String, Vec<Item>)>,
    lines: Lines,
    /// What the menu and a file that was chosen say.
    says: Option<Arc<TextPanelWords>>,
}

impl Default for Panel {
    fn default() -> Self {
        Panel {
            find: String::new(),
            names: None,
            source: Source::default(),
            words: Words::default(),
            word_rows: None,
            samples: None,
            own: Vec::new(),
            kept: Texts::new(RECORD, LONGEST),
            spaced: Texts::new(SPACED, LONGEST),
            on: None,
            put: None,
            lines: Lines::default(),
            says: None,
        }
    }
}

/// The rows behind the three dots.
pub fn menu_rows(_: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let words = Env::of(ui).words::<TextPanelWords>();
    vec![MenuRow::new("lists", words.lists.as_str()), MenuRow::new("import", words.import.as_str()).off(!DISK)]
}

pub fn picked(edit: &mut Edit, row: &'static str, cx: &mut PlaceCx<'_>) {
    match row {
        "lists" => cx.fire(CommandRef::with_params("app.settings", json!({ "section": crate::dialogs::word_lists::SECTION }))),
        "import" => {
            let Some(words) = edit.text_panel.says.clone() else { return };
            let title = words.import.as_str().trim_end_matches('…');
            let request = PickRequest::open("document").title(title).filter(words.files.as_str(), &["txt"]);
            cx.pick_for(request, TextPanelWords::english().no_window.as_str(), IMPORT_TEXTS, json!({}));
        }
        _ => {}
    }
}

/// The letters of `items` that a line keeps however it is broken: all but its spaces and breaks.
fn set_of(items: &[Item]) -> impl Iterator<Item = &Item> {
    items.iter().filter(|item| !matches!(item, Item::LineBreak | Item::Missing(' ') | Item::Glyph { typed: Some(' '), .. }))
}

/// Whether the letters `put` stand side by side in a text of the canvas.
fn stands(canvas: &Canvas, put: &[Item]) -> bool {
    put.is_empty()
        || canvas.stack.texts().any(|text| {
            let there: Vec<&Item> = set_of(text.items.items()).collect();
            there.windows(put.len()).any(|run| run.iter().copied().eq(put))
        })
}

/// The panel, as the list of panels has it.
pub fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let Edit { text_panel, canvas, .. } = edit;
    text_panel.show(ui, canvas, cx);
}

/// A typed character as an item of a text.
fn typed(doc: &Doc, c: char) -> Item {
    match doc.letter(c) {
        Some(name) => Item::Glyph { name: Arc::clone(name), typed: Some(c) },
        None => Item::Missing(c),
    }
}

fn held(canvas: &Canvas, doc: &Doc) -> Option<Held> {
    let (_, letter) = canvas.held()?;
    if letter.name.is_empty() {
        return None;
    }
    let spot = canvas.held_spot()?;
    // A joined form is held by what was typed, a mark on a letter by its own name.
    let typed = canvas.stack.get(spot.text).and_then(|text| text.items.items().get(spot.item)).filter(|_| spot.nth == 0);
    let item = match typed {
        Some(typed @ Item::Glyph { .. }) => typed.clone(),
        _ => item(doc, &letter.name),
    };
    let Item::Glyph { name, typed } = &item else { return None };
    let code = |name: &str| doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
    // `a.sc` stands in the words of `a`, and a letter made of parts in those of its base.
    let plain = name.split_once('.').map(|(plain, _)| plain);
    let base = || doc.order.entry(name).and_then(|e| code(&e.base));
    let letter = typed.or_else(|| code(name)).or_else(|| plain.and_then(code)).or_else(base);
    Some(Held { letter, item })
}

/// The name at the end of `text` that is still being typed.
fn unfinished(text: &str) -> Option<&str> {
    let (_, name) = text.rsplit_once('/')?;
    (!name.contains(' ')).then_some(name)
}

/// A row of words as a text spells it, with the held letter itself where `held` has its character.
fn spelled(doc: &Doc, row: &str, held: Option<&Held>) -> String {
    let item = |c: char| match held.filter(|held| held.letter == Some(c)) {
        Some(held) => held.item.clone(),
        None => typed(doc, c),
    };
    spell(&row.chars().map(item).collect::<Vec<Item>>())
}

impl Panel {
    /// Another font is in front, which may keep the same text.
    pub fn another_font(&mut self) {
        self.on = None;
    }

    fn show(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<TextPanelWords>();
        self.says = Some(Arc::clone(&words));
        let doc = Rc::clone(&cx.view.doc);
        let held = held(canvas, &doc);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.add_space(part::M);
        let entered = Section::bare(ui, "text.find", |ui| {
            let entered = self.field(ui, cx, &words);
            let letter = held.as_ref().and_then(|held| held.letter);
            let with = letter.map(|letter| words.words_with.fill(&[("letter", &letter.to_string())]));
            let choices = [
                Choice::new(Source::Words, with.unwrap_or_else(|| words.words.as_str().to_string())),
                Choice::new(Source::Samples, words.samples.as_str()),
                Choice::new(Source::Mine, words.mine.as_str()),
            ];
            let rect = one(ui);
            if let Some(source) = List::new(words.source.as_str(), Some(&self.source), &choices).show(ui, rect) {
                self.source = source;
            }
            entered
        });
        if let Some(text) = entered
            && self.add(&text, canvas, cx, &words)
        {
            self.find.clear();
        }

        let mine = self.mine(&doc.font);
        let rows = match self.source {
            Source::Words => self.words_with(cx, held.as_ref()),
            Source::Samples => self.samples(cx),
            Source::Mine => Rc::new(mine.clone()),
        };
        let typed = self.find.trim().to_string();
        let room = !typed.is_empty() && typed.chars().count() <= LONGEST && mine.len() < MOST && !mine.contains(&typed);
        let on = self.on.clone().filter(|on| self.source == Source::Mine && mine.contains(on));
        // The row is marked while its letters stand on the canvas: an undo or typing can take them.
        let marked = self.put.as_ref().filter(|(_, put)| stands(canvas, put)).map(|(row, _)| row.clone());
        let (pressed, act) = body_and_foot(
            ui,
            "text",
            |ui| {
                if rows.is_empty() {
                    Section::bare(ui, "text.empty", |ui| empty(ui, words.keep.as_str()));
                }
                let dress = Dress { held: held.as_ref().map(|held| &held.item), marked: true, on: marked.as_deref(), add: words.add_line.as_str() };
                self.lines.show(ui, cx, self.source as usize, &rows, dress)
            },
            |ui| {
                let keep = HeadIcon::new("keep", Icon::Plus, words.keep.as_str()).off(!room);
                let delete = HeadIcon::new("delete", Icon::Trash, words.delete.as_str()).off(on.is_none());
                foot(ui, vec![keep], vec![delete])
            },
        );
        match (act, on) {
            (Some("keep"), _) => {
                self.own.insert(0, typed);
                self.find.clear();
                self.source = Source::Mine;
            }
            (Some("delete"), Some(text)) => self.delete(&text, cx),
            _ => {}
        }
        if let Some(text) = pressed.and_then(|at| rows.get(at)) {
            self.on = Some(text.clone());
            self.add(text, canvas, cx, &words);
        }
    }

    /// Puts `text` on the canvas: into the line in use while nothing stands in it, else as a new line under the others. The
    /// held letter is held in it where it has one, else its last letter. `false` when nothing was added, which is said.
    fn add(&mut self, text: &str, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &TextPanelWords) -> bool {
        let doc = Rc::clone(&cx.view.doc);
        let held = held(canvas, &doc).map(|held| held.item);
        let mut items = filled(doc.items(text, MAX_TEXT), held.as_ref());
        items.retain(|item| !matches!(item, Item::Glyph { name, .. } if doc.font.glyph(name).is_none()));
        self.put = None;
        if items.is_empty() {
            cx.say(words.lacking.as_str());
            return false;
        }
        let put = (text.to_string(), set_of(&items).cloned().collect());
        let blank = canvas.in_use().filter(|id| canvas.stack.get(*id).is_some_and(|text| text.items.is_empty()));
        let id = if let Some(id) = blank {
            let mut taken = false;
            let written = canvas.write(id, cx, |text| {
                taken = text.replace(0..0, items);
                if taken {
                    wrap(text);
                }
            });
            canvas.stack.rest();
            if !(written && taken) {
                cx.say(words.full.as_str());
                return false;
            }
            Some(id)
        } else {
            canvas.keep(cx);
            let mut new = canvas.like(items, cx);
            if let Some(now) = canvas.text() {
                (new.lead, new.heights) = (now.lead, now.heights);
            }
            wrap(&mut new);
            let font_step = font_step(cx);
            let id = canvas.stack.add(font_step, new, None);
            canvas.lay(cx);
            if id.is_some()
                && let Some(area) = canvas.laid.blocks.last().map(|block| Area::new(0.0, canvas.top_of(block), 0.0, block.bottom))
            {
                canvas.reveal(area);
            }
            id
        };
        let Some(id) = id else {
            cx.say(words.full.as_str());
            return false;
        };
        self.put = Some(put);
        let is_held = |item: &Item| match (item, &held) {
            (Item::Glyph { name, .. }, Some(Item::Glyph { name: held, .. })) => name == held,
            _ => false,
        };
        let found = canvas.stack.get(id).map(|text| (text.items.len(), text.items.items().iter().position(is_held)));
        let (len, hold) = found.unwrap_or_default();
        match hold {
            Some(item) => {
                canvas.stack.caret(id, len, len);
                canvas.hold(Spot { text: id, item, nth: 0 }, cx);
            }
            None => typing::put(canvas, cx, id, len, len),
        }
        true
    }

    // ── The field ──

    /// The field, and under it the glyphs whose names begin as the one that is typed. Gives the text that Enter entered.
    fn field(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &TextPanelWords) -> Option<String> {
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let rect = one(ui);
        let field = kit::find(ui, rect, cx.slot.with("edit text"), words.field.as_str(), &mut self.find, false);
        let doc = Rc::clone(&cx.view.doc);
        let names = self.names(&doc);
        let entered = enter && field.has_focus && !self.find.trim().is_empty();
        // A name that is none yet is the first one that begins so.
        let open = unfinished(&self.find).is_some_and(|name| !name.is_empty() && name != PLACEHOLDER && doc.font.glyph(name).is_none());
        let mut picked = names.first().filter(|_| entered && open).cloned();
        if let Some(StripPick::Glyph(name)) = Strip::new("text names", &names).wrap().show(ui, &cx.view, cx.ink) {
            picked = Some(name);
        }
        if let Some(name) = picked
            && let Some(at) = self.find.rfind('/')
        {
            self.find.truncate(at + 1);
            self.find.push_str(&name);
            self.find.push(' ');
        }
        entered.then(|| self.find.clone())
    }

    /// The letters whose names begin as the one being typed, in the order of the lists; looked for once per change.
    fn names(&mut self, doc: &Doc) -> Vec<Arc<str>> {
        let Some(begin) = unfinished(&self.find) else {
            self.names = None;
            return Vec::new();
        };
        if let Some(names) = self.names.as_ref().filter(|names| Rc::ptr_eq(&names.order, &doc.order) && names.begin == begin) {
            return names.found.clone();
        }
        let all = || doc.order.entries.iter().map(|entry| &entry.name);
        let itself = all().filter(|name| ***name == *begin);
        let others = all().filter(|name| name.starts_with(begin) && ***name != *begin);
        let mut found: Vec<Arc<str>> = itself.chain(others).take(FOUND).cloned().collect();
        if found.is_empty() {
            let small = begin.to_lowercase();
            found = all().filter(|name| name.to_lowercase().starts_with(&small)).take(FOUND).cloned().collect();
        }
        self.names = Some(Names { order: Rc::clone(&doc.order), begin: begin.to_string(), found: found.clone() });
        found
    }

    // ── The rows ──

    /// The words with the held letter, else those of the font; made again when the words or the letter changed. A font no
    /// list has a word for has a row of its own letters.
    fn words_with(&mut self, cx: &PlaceCx<'_>, held: Option<&Held>) -> Rc<Vec<String>> {
        let letter = held.and_then(|held| held.letter).map(String::from);
        let with = letter.map(|letter| self.words.holding(cx, &letter)).filter(|words| !words.is_empty());
        let from = with.unwrap_or_else(|| self.words.text(cx));
        let doc = &cx.view.doc;
        let item = held.map(|held| &held.item);
        let same = |made: &&WordRows| Rc::ptr_eq(&made.from, &from) && Rc::ptr_eq(&made.order, &doc.order) && made.held.as_ref() == item;
        if let Some(made) = self.word_rows.as_ref().filter(same) {
            return Rc::clone(&made.rows);
        }
        let all = if from.is_empty() { vec![self.words.first(cx)] } else { from.to_vec() };
        let rows = Rc::new(all.iter().filter(|word| !word.is_empty()).map(|word| spelled(doc, word, held)).collect::<Vec<String>>());
        self.word_rows = Some(WordRows { held: item.cloned(), from, order: Rc::clone(&doc.order), rows: Rc::clone(&rows) });
        rows
    }

    /// The sample strings, read again when they or the letters of the font changed. One the font lacks most letters of is
    /// left out.
    pub fn samples(&mut self, cx: &PlaceCx<'_>) -> Rc<Vec<String>> {
        let (settings, doc) = (cx.app.session.settings(), &cx.view.doc);
        let same = |s: &&Samples| s.settings == settings.revision() && Rc::ptr_eq(&s.order, &doc.order);
        if let Some(samples) = self.samples.as_ref().filter(same) {
            return Rc::clone(&samples.rows);
        }
        let sets = |text: &String| {
            let items = doc.items(text, MAX_TEXT);
            let lacking = items.iter().filter(|item| matches!(item, Item::Missing(_))).count();
            !items.is_empty() && lacking * 2 <= items.len()
        };
        // The sample strings are Latin, Greek and Cyrillic: a font for another script has texts in its own first.
        let story = main_of(&doc.font).filter(|script| *script != "Latin").and_then(story_in);
        let mut rows: Vec<String> = story.into_iter().flat_map(|story| story.split("\n\n")).map(|text| text.replace('\n', " ")).collect();
        rows.extend(groups(settings).iter().flat_map(|group| &group.strings).map(|text| as_text(text)));
        rows.retain(sets);
        let rows = Rc::new(rows);
        self.samples = Some(Samples { settings: settings.revision(), order: Rc::clone(&doc.order), rows: Rc::clone(&rows) });
        rows
    }

    /// The person's texts: those of the font, then those on this computer, each once.
    pub fn mine(&mut self, font: &Font) -> Vec<String> {
        let mut kept = self.kept.list(font);
        kept.sort_by_key(|(key, _)| key.parse::<u64>().unwrap_or(u64::MAX));
        let mut all: Vec<String> = Vec::new();
        let of_font = kept.into_iter().chain(self.spaced.list(font)).map(|(_, text)| text);
        for text in of_font.chain(self.own.iter().cloned()) {
            if !all.contains(&text) {
                all.push(text);
            }
        }
        all
    }

    /// Takes a text away, on this computer and in the font, where it is an undo step.
    fn delete(&mut self, text: &str, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        for shelf in [&mut self.kept, &mut self.spaced] {
            let there = shelf.list(&doc.font).into_iter().find(|(_, one)| one == text);
            if let Some((key, _)) = there {
                shelf.keep(cx, &key, None, TextPanelWords::english().delete.as_str());
            }
        }
        self.own.retain(|own| own != text);
        self.on = None;
    }

    /// Adds the lines of a text file to the texts on this computer.
    pub fn import(&mut self, path: &Path, cx: &mut PlaceCx<'_>) {
        let read = || -> std::io::Result<String> {
            use std::io::Read as _;
            let mut text = Vec::new();
            glyphcraft_engine::file_access::open(path)?.take(MOST_READ).read_to_end(&mut text)?;
            Ok(String::from_utf8_lossy(&text).into_owned())
        };
        match read() {
            Ok(text) => {
                for line in text.lines().map(|line| line.trim_start_matches('\u{feff}').trim()) {
                    let fits = !line.is_empty() && line.chars().count() <= LONGEST && self.own.len() < MOST;
                    if fits && !self.own.iter().any(|own| own == line) {
                        self.own.push(line.to_string());
                    }
                }
                self.source = Source::Mine;
            }
            Err(why) => {
                let (t, why) = (&cx.app.tongue, why.to_string());
                let words = self.says.as_ref().map(|words| words.not_read.fill(&[("why", &plain_text::reason(t, &why, None))]));
                let words = words.unwrap_or_else(|| plain_text::refusal(t, &why, None));
                cx.say(words);
            }
        }
    }

    // ── What is kept of the panel ──

    pub fn save(&self) -> Value {
        let source = SOURCES.iter().find(|(source, _)| *source == self.source).map_or("", |(_, name)| *name);
        json!({ "source": source })
    }

    pub fn restore(&mut self, state: &Value) {
        let source = state.get("source").and_then(Value::as_str);
        self.source = SOURCES.iter().find(|(_, name)| Some(*name) == source).map(|(source, _)| *source).unwrap_or_default();
    }

    /// The texts kept on this computer.
    pub fn own(&self) -> Value {
        json!(self.own)
    }

    pub fn take_own(&mut self, own: &Value) {
        let own = own.as_array().into_iter().flatten().filter_map(Value::as_str);
        self.own = own.filter(|text| text.chars().count() <= LONGEST).take(MOST).map(str::to_string).collect();
    }
}

#[cfg(test)]
mod tests;
