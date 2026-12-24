//! The panel Text: looks for a text and puts it on the canvas.
//!
//! | Part | Holds |
//! |---|---|
//! | the field | a text, or `/name` for a letter without a character: the names that begin so stand under it |
//! | words | of the list one chose, or of the languages of the font: first those with the held letter, then others to read |
//! | Samples | the sample strings of the settings, with the held letter for their placeholders |
//! | Own texts | what the person kept, in the font or on this computer |
//!
//! A press on any of them offers the text in the strip ([`Canvas::offer`]), so the person's own texts stay. It keeps the
//! letter one holds, in the new text where it has that letter, so the rows stay where they are while one tries several.

mod rows;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::{Entry as Choice, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Key, Layout, Rect, ScrollArea, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::sample_strings::{as_text, groups};
use glyphcraft_textlayout::{Item, PLACEHOLDER};
use serde_json::{Value, json};

use self::rows::{Dress, Lines, filled};
use super::texts::{Offer, spell};
use super::typing::wrap;
use super::{Canvas, Edit, item};
use crate::places::kit::{self, Chip, Icon};
use crate::places::proof::texts::story_in;
use crate::places::shared::doc::{Doc, MAX_TEXT};
use crate::places::shared::mine::{self, Shelf, Texts};
use crate::places::shared::order::Order;
use crate::places::shared::scripts::main_of;
use crate::places::shared::words::{PICKER, Words};
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, inset};

craft::ui::words! {
    /// The words of the panel Text.
    pub struct TextPanelWords {
        field: "glyphcraftTextPanel.field" = "Text or /name";
        /// The letters whose names begin as the one in the field.
        names: "glyphcraftTextPanel.names" = "Letters by name";
        /// What the strip on the canvas is called while it shows a text from the field, and words.
        typed: "glyphcraftTextPanel.typed" = "Text";
        words: "glyphcraftTextPanel.words" = "Words";
        more_words: "glyphcraftTextPanel.moreWords" = "More words";
        samples: "glyphcraftTextPanel.samples" = "Samples";
        edit_samples: "glyphcraftTextPanel.editSamples" = "Edit Samples…";
        own: "glyphcraftTextPanel.own" = "Own texts";
        keep: "glyphcraftTextPanel.keep" = "Keep this text";
        /// The menu of a text one kept.
        act: "glyphcraftTextPanel.act" = "Move or remove";
        remove: "glyphcraftTextPanel.remove" = "Remove";
        lacking: "glyphcraftTextPanel.lacking" = "Not in this font";
    }
}

/// Who offers the texts of this panel.
const BY: &str = "words";
/// The name of the person's texts in the font's record.
const RECORD: &str = "edit.mine";
/// The name of the text the place Space kept there, before Edit did its work.
const SPACED: &str = "space.texts";
/// Most texts a person keeps in a font or on the computer, and most characters of one.
pub const MOST: usize = 100;
const LONGEST: usize = 16_000;
/// Most letters found by the beginning of a name, their size, and how much of a name stands under one.
const FOUND: usize = 12;
const CHIP: f32 = 28.0;
const NAME: usize = 12;
/// How many characters of words stand in a row, and how many rows of words to read show at first.
const WIDE: usize = 24;
const FEW: usize = 6;
/// The height of the name of a group of samples.
const HEAD: f32 = 22.0;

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
    from: (Option<Rc<Vec<String>>>, Rc<Vec<String>>),
    /// With the held letter.
    with: Vec<String>,
    read: Vec<String>,
}

struct Group {
    name: String,
    texts: Vec<String>,
}

/// The sample strings the font can show, and what they were read from.
struct Samples {
    settings: u64,
    order: Rc<Order>,
    groups: Vec<Group>,
}

/// A text that was pressed, and what the strip calls it.
struct Pressed {
    text: String,
    name: String,
}

/// What the menu of a kept text does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Move(Shelf),
    Remove,
}

/// The state of the panel.
pub struct Panel {
    find: String,
    names: Option<Names>,
    words: Words,
    word_rows: Option<Rc<WordRows>>,
    /// All words to read show.
    more: bool,
    samples: Option<Samples>,
    /// The texts on this computer, and those of the font.
    own: Vec<String>,
    kept: Texts,
    /// What the font has under the name Space had for it.
    spaced: Texts,
    /// Where the next text is kept.
    shelf: Shelf,
    /// The text of this panel that is in the strip, as its row has it.
    offered: Option<String>,
    lines: Lines,
}

impl Default for Panel {
    fn default() -> Self {
        Panel {
            find: String::new(),
            names: None,
            words: Words::default(),
            word_rows: None,
            more: false,
            samples: None,
            own: Vec::new(),
            kept: Texts::new(RECORD, LONGEST),
            spaced: Texts::new(SPACED, LONGEST),
            shelf: Shelf::default(),
            offered: None,
            lines: Lines::default(),
        }
    }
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

/// `words` side by side, as many as a row has room for.
fn joined(words: &[String]) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    for word in words {
        match rows.last_mut() {
            Some(row) if row.chars().count() + word.chars().count() < WIDE => {
                row.push(' ');
                row.push_str(word);
            }
            _ => rows.push(word.clone()),
        }
    }
    rows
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
    fn show(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<TextPanelWords>();
        self.field(ui, canvas, cx, &words);
        if canvas.stack.strip().is_none_or(|offer| offer.by != BY) {
            self.offered = None;
        }
        let held = held(canvas, &cx.view.doc);
        let mut pressed = None;
        ScrollArea::vertical().id_salt("edit text").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let word = self.word_rows(ui, cx, held.as_ref(), &words);
            let sample = self.sample_rows(ui, cx, held.as_ref(), &words);
            let own = self.own_rows(ui, canvas, cx, held.as_ref(), &words);
            ui.add_space(gap::L);
            pressed = word.or(sample).or(own);
        });
        if let Some(Pressed { text, name }) = pressed {
            self.offer(&text, name, false, canvas, cx, &words);
        }
    }

    /// Puts `text` into the strip. The held letter is held in it where it has one. Without it a text that was `typed` has
    /// its first letter held, and any other leaves the held letter where it is. `false` when the font has none of it.
    fn offer(&mut self, text: &str, name: String, typed: bool, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &TextPanelWords) -> bool {
        let doc = Rc::clone(&cx.view.doc);
        let held = held(canvas, &doc);
        let mut items = filled(doc.items(text, MAX_TEXT), held.as_ref().map(|held| &held.item));
        items.retain(|item| !matches!(item, Item::Glyph { name, .. } if doc.font.glyph(name).is_none()));
        if items.is_empty() {
            cx.say(words.lacking.as_str());
            return false;
        }
        let mut new = canvas.like(items, cx);
        wrap(&mut new);
        let is_held = |item: &Item| match (item, held.as_ref().map(|held| &held.item)) {
            (Item::Glyph { name, .. }, Some(Item::Glyph { name: held, .. })) => name == held,
            _ => false,
        };
        let all = new.items.items();
        let first = all.iter().position(|item| matches!(item, Item::Glyph { .. })).filter(|_| typed || held.is_none());
        let hold = all.iter().position(is_held).or(first);
        let before = Arc::clone(&cx.focus.glyph);
        canvas.offer(Offer { by: BY, name, text: new, hold }, cx);
        self.offered = Some(text.to_string());
        // The held letter stood in the text that was in the strip until now: another of its kind is held.
        if hold.is_none() && canvas.held().is_none() {
            let laid = Rc::clone(&canvas.laid);
            let same = |line: &super::lay::Line| line.spot(line.named(&before)?);
            if let Some(spot) = laid.lines.iter().find_map(same) {
                canvas.hold(spot, cx);
            }
        }
        true
    }

    // ── The field ──

    fn field(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &TextPanelWords) {
        let width = ui.available_width();
        let rect = Rect::from_min_size(ui.cursor().min + vec2(gap::M, gap::M), vec2(width - 2.0 * gap::M, 30.0));
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let field = kit::find(ui, rect, cx.slot.with("edit text"), words.field.as_str(), &mut self.find, false);
        ui.allocate_space(vec2(width, gap::M + 30.0 + gap::S));
        let doc = Rc::clone(&cx.view.doc);
        let found = self.names(&doc);
        let mut picked = None;
        if !found.is_empty() {
            let chips: Vec<Chip> = found.iter().map(|name| Chip { name: Arc::clone(name), under: cut(name), ..Chip::default() }).collect();
            inset(ui, gap::L, |ui| picked = kit::chips(ui, words.names.as_str(), &cx.view, cx.ink, &chips, CHIP, |_| ()));
            ui.add_space(gap::S);
        }
        if enter && field.has_focus && !self.find.trim().is_empty() {
            // A name that is none yet is the first one that begins so.
            let open = unfinished(&self.find).is_some_and(|name| !name.is_empty() && name != PLACEHOLDER && doc.font.glyph(name).is_none());
            picked = picked.or_else(|| found.first().filter(|_| open).cloned());
        } else if picked.is_none() {
            return;
        }
        if let Some(name) = picked
            && let Some(at) = self.find.rfind('/')
        {
            self.find.truncate(at + 1);
            self.find.push_str(&name);
            self.find.push(' ');
        }
        let text = self.find.clone();
        // After Enter the field is free for the next text; a pressed letter leaves it, so that one goes on typing.
        if self.offer(&text, words.typed.as_str().to_string(), true, canvas, cx, words) && enter {
            self.find.clear();
        }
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

    // ── Words ──

    fn word_rows(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, held: Option<&Held>, words: &TextPanelWords) -> Option<Pressed> {
        inset(ui, gap::S, |ui| {
            let width = ui.available_width().min(PICKER);
            self.words.picker_in(ui, cx, width);
        });
        let made = self.words_with(cx, held);
        let dress = Dress { held: held.map(|held| &held.item), on: self.offered.as_deref(), ..Dress::default() };
        let mut pressed = None;
        let few = made.read.len().min(FEW);
        let (first, rest) = made.read.split_at_checked(few).unwrap_or_default();
        inset(ui, gap::L, |ui| {
            if let Some(at) = self.lines.show(ui, cx, 0, &made.with, Dress { marked: true, ..dress }) {
                let name = held.map(|held| spell(std::slice::from_ref(&held.item)));
                let name = name.map_or_else(|| words.words.as_str().to_string(), |name| name.trim_end().to_string());
                pressed = made.with.get(at).map(|text| Pressed { text: text.clone(), name });
            }
            if !made.with.is_empty() {
                ui.add_space(gap::S);
            }
            if let Some(at) = self.lines.show(ui, cx, 1, first, dress) {
                pressed = first.get(at).map(|text| Pressed { text: text.clone(), name: words.words.as_str().to_string() });
            }
        });
        if rest.is_empty() {
            return pressed;
        }
        inset(ui, gap::S, |ui| {
            let icon = if self.more { Icon::Down } else { Icon::Fold };
            if kit::row(ui, Some(icon), words.more_words.as_str(), &rest.len().to_string(), false).clicked() {
                self.more = !self.more;
            }
        });
        if self.more {
            inset(ui, gap::L, |ui| {
                if let Some(at) = self.lines.show(ui, cx, 2, rest, dress) {
                    pressed = rest.get(at).map(|text| Pressed { text: text.clone(), name: words.words.as_str().to_string() });
                }
            });
        }
        pressed
    }

    /// The rows of words for the held letter, made again when the words or the letter changed. A font no list has a word
    /// for has rows of its own letters.
    fn words_with(&mut self, cx: &PlaceCx<'_>, held: Option<&Held>) -> Rc<WordRows> {
        let letter = held.and_then(|held| held.letter).map(String::from);
        let with = letter.as_deref().map(|letter| self.words.holding(cx, letter));
        let read = match letter.as_deref() {
            Some(letter) => self.words.text_with(cx, letter),
            None => self.words.text(cx),
        };
        let item = held.map(|held| &held.item);
        if let Some(made) = &self.word_rows {
            let same_with = match (&made.from.0, &with) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (a, b) => a.is_none() && b.is_none(),
            };
            if same_with && Rc::ptr_eq(&made.from.1, &read) && made.held.as_ref() == item && !read.is_empty() {
                return Rc::clone(made);
            }
        }
        let doc = &cx.view.doc;
        let to_read = if read.is_empty() { joined(&[self.words.first(cx)]) } else { joined(&read) };
        let made = Rc::new(WordRows {
            held: item.cloned(),
            with: with.iter().flat_map(|words| joined(words)).map(|row| spelled(doc, &row, held)).collect(),
            read: to_read.iter().filter(|row| !row.is_empty()).map(|row| spelled(doc, row, None)).collect(),
            from: (with, read),
        });
        self.word_rows = Some(Rc::clone(&made));
        made
    }

    // ── Samples ──

    /// Reads the sample strings again when they or the letters of the font changed. One the font lacks most letters of is
    /// left out.
    fn read_samples(&mut self, cx: &PlaceCx<'_>) {
        let (settings, doc) = (cx.app.session.settings(), &cx.view.doc);
        if self.samples.as_ref().is_some_and(|s| s.settings == settings.revision() && Rc::ptr_eq(&s.order, &doc.order)) {
            return;
        }
        let sets = |text: &String| {
            let items = doc.items(text, MAX_TEXT);
            let lacking = items.iter().filter(|item| matches!(item, Item::Missing(_))).count();
            !items.is_empty() && lacking * 2 <= items.len()
        };
        let mut found = Vec::new();
        // The sample strings are Latin, Greek and Cyrillic: a font for another script has texts in its own first.
        if let Some((script, story)) = main_of(&doc.font).filter(|script| *script != "Latin").and_then(|s| Some((s, story_in(s)?))) {
            let texts: Vec<String> = story.split("\n\n").map(|text| text.replace('\n', " ")).filter(&sets).collect();
            if !texts.is_empty() {
                found.push(Group { name: script.to_string(), texts });
            }
        }
        for group in groups(settings) {
            let texts: Vec<String> = group.strings.iter().map(|text| as_text(text)).filter(&sets).collect();
            if !texts.is_empty() {
                found.push(Group { name: group.name, texts });
            }
        }
        self.samples = Some(Samples { settings: settings.revision(), order: Rc::clone(&doc.order), groups: found });
    }

    fn sample_rows(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, held: Option<&Held>, words: &TextPanelWords) -> Option<Pressed> {
        self.read_samples(cx);
        let look = Look::of(ui);
        let mut pressed = None;
        cx.section(ui, "editTextSamples", words.samples.as_str(), None, false, |ui, cx| {
            let dress = Dress { held: held.map(|held| &held.item), on: self.offered.as_deref(), ..Dress::default() };
            for (nth, group) in self.samples.iter().flat_map(|samples| &samples.groups).enumerate() {
                let head = ui.allocate_space(vec2(ui.available_width(), size::line(HEAD))).1;
                kit::lay_line(ui, head.left_center(), &group.name, font(size::SMALL), look.quiet, head.width());
                if let Some(at) = self.lines.show(ui, cx, nth, &group.texts, dress) {
                    pressed = group.texts.get(at).map(|text| Pressed { text: text.clone(), name: group.name.clone() });
                }
            }
            if kit::row(ui, None, words.edit_samples.as_str(), "", false).clicked() {
                cx.fire(CommandRef::with_params("app.settings", json!({ "section": "sampleStrings" })));
            }
        });
        pressed
    }

    // ── The person's own ──

    fn own_rows(&mut self, ui: &mut Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>, held: Option<&Held>, words: &TextPanelWords) -> Option<Pressed> {
        let mut pressed = None;
        cx.section(ui, "editTextOwn", words.own.as_str(), None, false, |ui, cx| {
            let doc = Rc::clone(&cx.view.doc);
            let mut in_font = self.kept.list(&doc.font);
            in_font.sort_by_key(|(key, _)| key.parse::<u64>().unwrap_or(u64::MAX));
            // What the font has too shows once.
            let mut all: Vec<String> = in_font.iter().map(|(_, text)| text.clone()).collect();
            let mut spaced = self.spaced.list(&doc.font);
            spaced.retain(|(_, text)| !all.contains(text));
            all.extend(spaced.iter().map(|(_, text)| text.clone()));
            let here: Vec<String> = self.own.iter().filter(|text| !all.contains(*text)).cloned().collect();
            all.extend(here);

            let button = size::icon_button();
            let top = ui.cursor().top();
            let dress = Dress { held: held.map(|held| &held.item), on: self.offered.as_deref(), free: button, ..Dress::default() };
            if let Some(at) = self.lines.show(ui, cx, 0, &all, dress) {
                pressed = all.get(at).map(|text| Pressed { text: text.clone(), name: words.own.as_str().to_string() });
            }
            let (right, clip) = (ui.max_rect().right(), ui.clip_rect());
            let mut act = None;
            for at in 0..all.len() {
                let middle = top + rows::height() * (at as f32 + 0.5);
                let rect = Rect::from_center_size(pos2(right - button / 2.0, middle), vec2(button, size::control()));
                if !clip.intersects(rect) {
                    continue;
                }
                let to = if at < in_font.len() + spaced.len() { Shelf::Computer } else { Shelf::Font };
                kit::part(ui, rect, ("own text", at), Layout::left_to_right(Align::Center), |ui| {
                    let response = kit::icon_button(ui, Icon::Dots, words.act.as_str(), "", None, true);
                    let choices = [Choice::new(Act::Move(to), mine::label(ui, to)), Choice::new(Act::Remove, words.remove.as_str().to_string())];
                    let picked =
                        kit::picked(Menu::new(words.act.as_str().to_string()).opened_by(&response, Trigger::Click).pick(ui, &choices).picked, ui);
                    act = picked.map(|picked| (at, picked)).or(act);
                });
            }
            if let Some((at, act)) = act
                && let Some(text) = all.get(at)
            {
                let there = match in_font.get(at) {
                    Some((key, _)) => Some((false, key.as_str())),
                    None => spaced.get(at.saturating_sub(in_font.len())).map(|(key, _)| (true, key.as_str())),
                };
                self.change(ui, cx, &in_font, there, text, act, words);
            }

            ui.add_space(gap::S);
            let (text, letters) = canvas.text().map_or_else(Default::default, |text| (spell(text.items.items()), text.items.len()));
            let short = letters <= MAX_TEXT && text.chars().count() <= LONGEST;
            let room = short && !text.trim().is_empty() && all.len() < MOST && !all.contains(&text);
            if kit::button(ui, words.keep.as_str(), true, room).clicked() && room {
                match self.shelf {
                    Shelf::Font => self.put(ui, cx, &in_font, &text),
                    Shelf::Computer => self.own.push(text),
                }
            }
            ui.add_space(gap::XS);
            if let Some(to) = mine::choice(ui, self.shelf) {
                self.shelf = to;
            }
        });
        pressed
    }

    /// Puts `text` into the font, after the ones it has.
    fn put(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, in_font: &[(String, String)], text: &str) {
        let last = in_font.iter().filter_map(|(key, _)| key.parse::<u64>().ok()).max();
        let key = last.map_or(1, |last| last.saturating_add(1)).to_string();
        self.kept.keep(cx, &key, Some(text), &mine::label(ui, Shelf::Font));
    }

    /// Does what was picked in the menu of a kept text. `there`: the font has it, under that name, and whether among those of
    /// Space.
    #[allow(clippy::too_many_arguments)]
    fn change(
        &mut self,
        ui: &Ui,
        cx: &mut PlaceCx<'_>,
        in_font: &[(String, String)],
        there: Option<(bool, &str)>,
        text: &str,
        act: Act,
        words: &TextPanelWords,
    ) {
        match (act, there) {
            // The computer keeps its own, so that an undo loses nothing.
            (Act::Move(Shelf::Font), _) => self.put(ui, cx, in_font, text),
            (Act::Move(Shelf::Computer), Some((spaced, key))) => {
                let shelf = if spaced { &mut self.spaced } else { &mut self.kept };
                shelf.keep(cx, key, None, &mine::label(ui, Shelf::Computer));
                if !self.own.iter().any(|own| own == text) {
                    self.own.push(text.to_string());
                }
            }
            (Act::Move(Shelf::Computer), None) => {}
            (Act::Remove, there) => {
                if let Some((spaced, key)) = there {
                    let shelf = if spaced { &mut self.spaced } else { &mut self.kept };
                    shelf.keep(cx, key, None, words.remove.as_str());
                }
                self.own.retain(|own| own != text);
            }
        }
    }

    // ── What is kept of the panel ──

    pub fn save(&self) -> Value {
        json!({ "inFont": self.shelf == Shelf::Font, "words": self.words.choice(), "more": self.more })
    }

    pub fn restore(&mut self, state: &Value) {
        let is = |key: &str| state.get(key).and_then(Value::as_bool).unwrap_or(false);
        self.shelf = if is("inFont") { Shelf::Font } else { Shelf::Computer };
        self.more = is("more");
        if let Some(list) = state.get("words").and_then(Value::as_str) {
            self.words.choose(list);
        }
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

/// The beginning of a long name.
fn cut(name: &str) -> String {
    if name.chars().count() <= NAME { name.to_string() } else { name.chars().take(NAME - 1).chain(['…']).collect() }
}

#[cfg(test)]
mod tests;
