//! What a person made in the window, on two shelves: in this font, where it travels with the file, and on this
//! computer, where every font sees it.
//!
//! | Rule | |
//! |---|---|
//! | reading | what the font has stands before what the computer has for the same thing |
//! | changing | in the font it is an undo step and is saved with the font (`font.record.set`); on the computer it is neither |
//! | into the font | the computer keeps its own, so an undo loses nothing |
//! | out of the font | the computer's shows again; it takes over the font's when it has none |
//! | removing | what shows goes, from both shelves when both have it; another one the computer has in its place stays |
//!
//! [`Texts`] holds the texts of a place that way. Sets of letters are filters, which the engine keeps on both shelves
//! (`fontView.addListFilter`). [`choice`] and [`Texts::choice`] are the controls. What a place notes by itself is no such thing: see
//! [`crate::places::Place::notes`]. Lists for all fonts, such as the word lists, stay on the computer alone.

use std::sync::Arc;

use craft::ui::contract::Entry;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::font_record;
use glyphcraft_model::{Font, FontInfo};
use serde_json::{Map, Value, json};

use crate::places::kit::panel::{self, Choice, List};
use crate::places::{PlaceCx, kit};

/// The width of [`choice`], in points.
pub const CHOICE: f32 = 178.0;

craft::ui::words! {
    /// The words of the two shelves.
    pub struct MineWords {
        name: "glyphcraftMine.name" = "Kept";
        font: "glyphcraftMine.font" = "Kept in this font";
        computer: "glyphcraftMine.computer" = "Kept on this computer";
        /// The undo step that puts something into the font.
        keep: "glyphcraftMine.keep" = "Keep in this font";
        take_out: "glyphcraftMine.takeOut" = "Take out of this font";
    }
}

/// Where something is kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shelf {
    Font,
    #[default]
    Computer,
}

/// The choice of the shelf, [`CHOICE`] points wide. Returns the other one when it was picked.
pub fn choice(ui: &mut Ui, now: Shelf) -> Option<Shelf> {
    let words = Env::of(ui).words::<MineWords>();
    let choices = [Entry::new(Shelf::Font, words.font.as_str().to_string()), Entry::new(Shelf::Computer, words.computer.as_str().to_string())];
    kit::pick(ui, words.name.as_str(), &now, &choices, CHOICE).filter(|picked| *picked != now)
}

/// What moves something to the shelf `to`, for a menu.
pub fn label(ui: &Ui, to: Shelf) -> String {
    Env::of(ui).words::<MineWords>().moves(to)
}

/// The undo step that moves something to the shelf `to`. Its name is English, as those of all steps are.
pub fn step(to: Shelf) -> String {
    MineWords::english().moves(to)
}

impl MineWords {
    fn moves(&self, to: Shelf) -> String {
        if to == Shelf::Font { self.keep.as_str().to_string() } else { self.take_out.as_str().to_string() }
    }
}

/// `steps` as one undo step called `label`.
pub fn together(label: &str, steps: Value) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))
}

/// The texts of one place that this font keeps, by a key of the place.
pub struct Texts {
    /// Their name in the font's record.
    name: &'static str,
    /// Most characters of one.
    most: usize,
    /// All of them as the font has them, with entries this version does not know.
    read: Option<(Arc<FontInfo>, Map<String, Value>)>,
    /// The text being typed: the change is open.
    typing: Option<(&'static str, String)>,
}

impl Texts {
    pub fn new(name: &'static str, most: usize) -> Texts {
        Texts { name, most, read: None, typing: None }
    }

    fn all(&mut self, font: &Font) -> &Map<String, Value> {
        if self.read.as_ref().is_some_and(|(info, _)| !Arc::ptr_eq(info, &font.info)) {
            self.read = None;
        }
        let name = self.name;
        let (_, all) = self.read.get_or_insert_with(|| {
            let all = match font_record::get(font, name) {
                Some((_, Value::Object(all))) => all,
                _ => Map::new(),
            };
            (Arc::clone(&font.info), all)
        });
        all
    }

    /// The text `key` this font keeps.
    pub fn get(&mut self, font: &Font, key: &str) -> Option<String> {
        if let Some((_, text)) = self.typing.as_ref().filter(|(k, _)| *k == key) {
            return Some(text.clone());
        }
        let most = self.most;
        self.all(font).get(key).and_then(Value::as_str).map(|t| t.chars().take(most).collect())
    }

    /// Every text this font keeps, with its key.
    pub fn list(&mut self, font: &Font) -> Vec<(String, String)> {
        let most = self.most;
        let text = |value: &Value| value.as_str().map(|text| text.chars().take(most).collect::<String>());
        self.all(font).iter().filter_map(|(key, value)| Some((key.clone(), text(value)?))).collect()
    }

    pub fn shelf(&mut self, font: &Font, key: &str) -> Shelf {
        if self.get(font, key).is_some() { Shelf::Font } else { Shelf::Computer }
    }

    /// The command that gives the font its texts with `text` as `key`, or without it.
    fn command(&mut self, font: &Font, key: &str, text: Option<&str>) -> (&'static str, Value) {
        let mut all = self.all(font).clone();
        match text {
            Some(text) => {
                all.insert(key.to_string(), json!(text));
            }
            None => {
                all.remove(key);
            }
        }
        if all.is_empty() {
            ("font.record.remove", json!({ "name": self.name }))
        } else {
            ("font.record.set", json!({ "name": self.name, "value": all }))
        }
    }

    /// The text the font keeps as `key` was typed over: it shows at once, and is one undo step when typing ends
    /// ([`Texts::rest`]).
    pub fn typed(&mut self, cx: &mut PlaceCx<'_>, key: &'static str, text: &str, label: &str) {
        if self.typing.take().is_none() || !cx.changing() {
            cx.begin(label);
        }
        let font = Arc::clone(&cx.view.doc.font);
        let (id, params) = self.command(&font, key, Some(text));
        cx.preview(CommandRef::with_params(id, params));
        self.typing = Some((key, text.to_string()));
    }

    /// The field no longer has the keyboard: what was typed becomes an undo step.
    pub fn rest(&mut self, cx: &mut PlaceCx<'_>) {
        if self.typing.take().is_some() {
            cx.commit();
        }
    }

    /// The window ended the change ([`crate::places::Place::settle`]).
    pub fn settle(&mut self) {
        self.typing = None;
    }

    /// Puts `text` into the font as `key`, or takes it out, as one undo step.
    pub fn keep(&mut self, cx: &mut PlaceCx<'_>, key: &str, text: Option<&str>, label: &str) {
        self.rest(cx);
        let font = Arc::clone(&cx.view.doc.font);
        let (id, params) = self.command(&font, key, text);
        cx.edit(together(label, json!([{ "command": id, "params": params }])));
    }

    /// A list over the width of a panel with the shelf for the text `key`, which reads `shown` now. Returns the text the
    /// computer takes over: it had none, as `mine` says.
    pub fn choice(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, key: &str, shown: &str, mine: bool) -> Option<String> {
        let font = Arc::clone(&cx.view.doc.font);
        let now = self.shelf(&font, key);
        let words = Env::of(ui).words::<MineWords>();
        let choices = [Choice::new(Shelf::Font, words.font.as_str()), Choice::new(Shelf::Computer, words.computer.as_str())];
        let rect = panel::one(ui);
        let to = List::new(words.name.as_str(), Some(&now), &choices).show(ui, rect)?;
        self.keep(cx, key, (to == Shelf::Font).then_some(shown), &step(to));
        (to == Shelf::Computer && !mine).then(|| shown.to_string())
    }
}
