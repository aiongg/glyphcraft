//! Features: what the font does with letters by itself. The list at the left switches each feature and shows it in a few
//! letters; a line of text stands without the chosen feature and with it; its rules are below, as pictures and as code.
//!
//! | Module | Holds |
//! |---|---|
//! | [`list`] | the left pane: the features, shared code, lists of letters, and what the font is ready for |
//! | [`arrange`] | what one does with them: choosing, order, names, the menus of the pane |
//! | [`line`] | the line of text without the chosen feature and with it |
//! | [`code`] | the chosen entry: its name, its rules and its code beside each other, what is wrong with it |
//! | [`files`] | features that are no entries: in files the code includes, or in shared code |
//! | [`book`] | the rules as the engine reads them, a page at a time |
//! | [`rules`], [`picture`] | the list of rules, the chosen one with what one can do with it; how a rule is drawn |
//! | [`draft`], [`maker`] | a rule one makes or changes: its letters, and the controls for them |
//! | [`trial`] | trying it on a copy of the font before it is kept |
//! | [`due`] | which entries the app writes are out of date |
//! | [`language`], [`words`] | the languages the code names; the words of the rules |
//!
//! The code is the only store of the rules (`docs/spec/12-feature-code.md` § 14): what is made here is written into it.
//!
//! The entries, their errors and the editor are those of Font Info (`app/models/font_features.rs`,
//! `panels/font_info/code_editor.rs`): which entry is chosen is one state for both.

pub mod arrange;
pub mod book;
pub mod code;
pub mod draft;
pub mod due;
pub mod files;
pub mod language;
pub mod line;
pub mod list;
pub mod maker;
pub mod picture;
pub mod rules;
pub mod trial;
pub mod words;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Key, Response, Ui, pos2, vec2};
use serde_json::{Value, json};

use self::arrange::{Pane, PaneWords};
use self::files::Files;
use self::line::Shown;
use self::rules::Rules;
use self::words::RuleWords;
use super::kit::{self, Hint};
use super::proof::effects::Effects;
use super::proof::set::Shapers;
use super::shared::order::{Flow, Order};
use super::shared::scripts;
use super::shared::words::Words;
use super::tokens::{Look, gap, size};
use super::{Parts, Place, PlaceCx, PlaceDef, Press};
use crate::app::models::font_features::{self, EntryRow, FeaturesModel};
use crate::app::models::{ProjectCx, Stamp};
use crate::shell::font_info_tabs::{EntryKey, EntryKind, FeaturesView};

craft::ui::words! {
    /// The words of Features.
    pub struct FeaturesWords {
        /// The place's name in the bar.
        title: "glyphcraftFeatures.title" = "Features";
        text: "glyphcraftFeaturesPlace.text" = "Type a text to try a feature on";
        size: "glyphcraftFeaturesPlace.size" = "Size of the letters";
        add: "glyphcraftFeaturesPlace.add" = "Add a feature";
        in_font: "glyphcraftFeaturesPlace.inFont" = "In this font";
        ready: "glyphcraftFeaturesPlace.ready" = "Ready for this font";
        shared: "glyphcraftFeaturesPlace.shared" = "Shared code";
        lists: "glyphcraftFeaturesPlace.lists" = "Lists of letters";
        /// Shared code without a name, by what it holds.
        unnamed: "glyphcraftFeaturesPlace.unnamed" = "Code without a name";
        unnamed_files: "glyphcraftFeaturesPlace.unnamedFiles" = "Included files";
        unnamed_languages: "glyphcraftFeaturesPlace.unnamedLanguages" = "Languages";
        /// Beside a feature that is no entry of the font.
        in_file: "glyphcraftFeaturesPlace.inFile" = "from a file";
        in_shared: "glyphcraftFeaturesPlace.inShared" = "in shared code";
        file_says: "glyphcraftFeaturesPlace.fileSays" = "This feature works in the font and comes from a file its code includes. Its rules can't be shown or changed here: change them in that file.";
        shared_says: "glyphcraftFeaturesPlace.sharedSays" = "This feature is written in the shared code of the font. Change it there.";
        go_shared: "glyphcraftFeaturesPlace.goShared" = "Show that code";
        /// The name of a feature's switch; `{feature}` is its name.
        switch: "glyphcraftFeaturesPlace.switch" = "On or off: {feature}";
        choose: "glyphcraftFeaturesPlace.choose" = "Choose a feature on the left, or add one";
        /// Over the line of text while no feature is chosen.
        plain: "glyphcraftFeaturesPlace.plain" = "As applications show it";
        without: "glyphcraftFeaturesPlace.without" = "Without {feature}";
        with: "glyphcraftFeaturesPlace.with" = "With {feature}";
        /// `{count}` is more than one.
        changes: "glyphcraftFeaturesPlace.changes" = "With {feature}: {count} letters change";
        change: "glyphcraftFeaturesPlace.change" = "With {feature}: one letter changes";
        nothing: "glyphcraftFeaturesPlace.nothing" = "With {feature}: nothing changes in this text";
        off: "glyphcraftFeaturesPlace.off" = "{feature} is switched off in this font";
        /// Over the rules of Standard Ligatures: the letter `{joined}` is in it only under the name `{single}`.
        by_name: "glyphcraftFeaturesPlace.byName" = "{joined} would be on by default as {single}";
        rename: "glyphcraftFeaturesPlace.rename" = "Rename to {single}";
        reading: "glyphcraftFeaturesPlace.reading" = "Reading the features…";
        broken: "glyphcraftFeaturesPlace.broken" = "The code has an error: the letters follow the rules as they last worked";
        /// Beside the name of code the app writes.
        automatic: "glyphcraftFeaturesPlace.automatic" = "Written for you, and kept up to date";
        by_hand: "glyphcraftFeaturesPlace.byHand" = "Write it yourself";
        update: "glyphcraftFeaturesPlace.update" = "Bring up to date";
        remove: "glyphcraftFeaturesPlace.remove" = "Remove";
        /// An error in the code; `{line}` is its line.
        problem: "glyphcraftFeaturesPlace.problem" = "Line {line}: {message}";
        key_next: "glyphcraftFeaturesPlace.keyNext" = "next feature";
        key_type: "glyphcraftFeaturesPlace.keyType" = "type a text";
        key_add: "glyphcraftFeaturesPlace.keyAdd" = "add a feature";
    }
}

pub const DEF: PlaceDef = PlaceDef { id: "features", title, key: None, group: None, shows: true, make: || Box::new(FeaturesPlace::default()) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<FeaturesWords>().title.as_str().to_string()
}

/// The sizes of the line, in points per em.
const SIZES: std::ops::RangeInclusive<f32> = 24.0..=140.0;
/// How many passes a wish for the keyboard lasts when its field does not show.
const WISH: u8 = 6;

/// `text` with `{name}` filled in.
fn fill(text: &str, name: &str, value: &str) -> String {
    text.replace(&format!("{{{name}}}"), value)
}

/// The entries as Font Info reads them, and what they were read at.
struct Read {
    stamp: Stamp,
    view: FeaturesView,
    model: Rc<FeaturesModel>,
}

/// What the font can have with one press: the tag and the name.
struct Ready {
    order: Rc<Order>,
    features: Arc<glyphcraft_model::Features>,
    list: Vec<(String, String)>,
}

/// The state of one instance of Features.
pub struct FeaturesPlace {
    /// The text one typed; without one the line shows words the chosen feature changes.
    text: String,
    size: f32,
    /// The field of the text wants the keyboard: for so many passes.
    wish: u8,
    words: Words,
    shapers: Shapers,
    effects: Effects,
    read: Option<Read>,
    ready: Option<Ready>,
    shown: Option<Shown>,
    /// The document whose code was compiled for its errors.
    compiled: Option<u64>,
    /// The document and how many features it had: one more is the one just added.
    count: Option<(u64, usize)>,
    rules: Rules,
    files: Files,
    /// The left pane.
    pane: Pane,
}

impl Default for FeaturesPlace {
    fn default() -> Self {
        FeaturesPlace {
            text: String::new(),
            size: 64.0,
            wish: 0,
            words: Words::default(),
            shapers: Shapers::default(),
            effects: Effects::default(),
            read: None,
            ready: None,
            shown: None,
            compiled: None,
            count: None,
            rules: Rules::default(),
            files: Files::default(),
            pane: Pane::default(),
        }
    }
}

/// The features of `model`, without shared code and lists.
fn features(model: &FeaturesModel) -> &[EntryRow] {
    model.groups.iter().find(|g| g.kind == EntryKind::Feature).map(|g| g.entries.as_slice()).unwrap_or_default()
}

/// The key of the feature at `index`.
fn key_of(row: &EntryRow, index: usize) -> EntryKey {
    EntryKey { kind: EntryKind::Feature, name: row.name.clone(), index }
}

impl FeaturesPlace {
    /// The entries, read again when the font, a compile or the editor's state changed.
    fn model(&mut self, cx: &mut PlaceCx<'_>) -> Rc<FeaturesModel> {
        let app = cx.old_window();
        let stamp = Stamp::of(&app.session, 0);
        if let Some(read) = &self.read
            && read.stamp == stamp
            && read.view == app.view.font_info.features
        {
            return Rc::clone(&read.model);
        }
        let view = app.view.font_info.features.clone();
        let before = self.read.as_ref().and_then(|r| r.model.entry.as_ref()).and_then(|e| e.preview.clone());
        let model = Rc::new(font_features::project(&mut ProjectCx { session: &mut app.session, view: &app.view }, before.as_ref()));
        self.read = Some(Read { stamp, view, model: Rc::clone(&model) });
        model
    }

    /// Chooses the first feature while nothing is chosen, and the one just added; compiles once, so that errors show.
    /// Later changes are compiled by themselves (`shell/feature_work.rs`).
    fn attend(&mut self, model: &FeaturesModel, cx: &mut PlaceCx<'_>) {
        let doc = cx.view.doc.id;
        // A fault somebody went to is selected in the code.
        if let Some((key, _, _)) = &cx.old_window().view.font_info.features.jump {
            self.pane.reveal = Some(key.clone());
            self.files.chosen = None;
            self.rules.code = true;
        }
        let list = features(model);
        let added = self.count.is_some_and(|(of, count)| of == doc && list.len() == count + 1);
        self.count = Some((doc, list.len()));
        // With nothing chosen the model shows the first entry there is, and shared code stands before the features.
        let app = cx.old_window();
        let chosen = &app.view.font_info.features.selected;
        let none = app.session.font().is_ok_and(|f| !chosen.iter().any(|key| key.resolve(&f.features).is_some()));
        let first = none && self.files.chosen.is_none();
        let choose = if added { list.len().checked_sub(1) } else { first.then_some(0) };
        if let Some(index) = choose
            && let Some(row) = list.get(index)
        {
            self.choose(&[key_of(row, index)], cx);
            // A feature without rules is there to get its first one.
            let bare = cx.view.doc.font.features.features.get(index).is_some_and(|e| !e.automatic && e.code.trim().is_empty());
            if added && bare && self.rules.draft.is_none() {
                self.rules.make(to_left(cx), false);
            }
        }
        if model.stale && !model.compiling && self.compiled != Some(doc) {
            self.compiled = Some(doc);
            crate::shell::feature_work::want(cx.app);
        }
    }

    /// Shows the feature `tag`, which is no entry.
    fn choose_filed(&mut self, tag: String) {
        self.files.chosen = Some(tag);
        self.rules.cancel();
        self.rules.chosen = None;
    }

    /// Reads which features stand outside the entries.
    fn read_files(&mut self, cx: &mut PlaceCx<'_>) {
        let weight = cx.focus.weight;
        let setting = self.shapers.of(cx, weight);
        self.files.sync(cx.view.doc.id, &cx.view.doc.font.features, &setting);
    }

    /// Starts a rule for the chosen feature.
    fn make(&mut self, cx: &mut PlaceCx<'_>) {
        let model = self.model(cx);
        if let Some(entry) = model.entry.as_ref().filter(|e| e.key.kind == EntryKind::Feature && self.files.chosen.is_none()) {
            self.rules.make(to_left(cx), entry.automatic);
        }
    }
}

/// Whether the font's letters are read from right to left: those of its main script.
fn to_left(cx: &PlaceCx<'_>) -> bool {
    let doc = &cx.view.doc;
    doc.order.to_left && scripts::first_letter(doc).is_some_and(|n| doc.order.flow(&n) == Flow::ToLeft)
}

/// Opens the list of all features there are.
fn add(cx: &mut PlaceCx<'_>) {
    use crate::shell::font_info::{InfoDialog, open_params};
    cx.fire(CommandRef::with_params("font.info.openDialog", open_params(&InfoDialog::FeaturePicker)));
}

impl Place for FeaturesPlace {
    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts { right: false, ..Parts::ALL }
    }

    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FeaturesWords>();
        let width = (ui.available_width() - 200.0).clamp(80.0, 420.0);
        let rect =
            egui::Rect::from_min_size(pos2(ui.cursor().left(), ui.max_rect().center().y - size::control() / 2.0), vec2(width, size::control()));
        let typed = kit::find(ui, rect, cx.slot.with("features text"), words.text.as_str(), &mut self.text, self.wish > 0);
        if typed.has_focus {
            self.wish = 0;
        }
        ui.allocate_space(vec2(width, size::control()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let track = if ui.available_width() < 170.0 { 72.0 } else { 120.0 };
            kit::size_slider(ui, words.size.as_str(), &mut self.size, SIZES, track);
        });
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.list(ui, cx);
    }

    fn middle(&mut self, ui: &mut Ui, _: &Response, cx: &mut PlaceCx<'_>) {
        self.wish = self.wish.saturating_sub(1);
        self.rules.wish = self.rules.wish.saturating_sub(1);
        let model = self.model(cx);
        self.attend(&model, cx);
        self.read_files(cx);
        if let Some(entry) = &model.entry {
            self.rules.sync(&entry.key, entry.automatic, cx);
        }
        let paper = ui.max_rect();
        // Large letters leave the code half of the room.
        let top = egui::Rect::from_min_max(paper.min, pos2(paper.right(), paper.center().y));
        let end = kit::part(ui, top, "line", egui::Layout::top_down(egui::Align::Min), |ui| self.line(ui, &model, cx));
        let below = end.min(top.bottom());
        ui.painter().hline(paper.x_range(), below.round() + 0.5, Look::of(ui).rule());
        self.entry(ui, &model, egui::Rect::from_min_max(pos2(paper.left(), below + 1.0), paper.max), cx);
        if self.rules.waits() {
            ui.ctx().request_repaint();
        }
    }

    fn keys(&self, ui: &Ui, _: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<FeaturesWords>();
        let rules = Env::of(ui).words::<RuleWords>();
        if self.rules.draft.is_some() {
            return vec![Hint::new("Enter", rules.key_keep.as_str()), Hint::new("Esc", rules.key_back.as_str())];
        }
        let mut hints = Vec::new();
        if self.rules.chosen.is_some() {
            hints.push(Hint::new("↑ ↓", rules.key_rule.as_str()));
            hints.push(Hint::new("Enter", rules.key_change.as_str()));
            hints.push(Hint::new("Del", rules.key_out.as_str()));
            hints.push(Hint::new("Alt ↑ ↓", rules.key_order.as_str()));
            hints.push(Hint::new("Esc", rules.key_back.as_str()));
        } else {
            hints.push(Hint::new("↑ ↓", words.key_next.as_str()));
        }
        if self.files.chosen.is_none() {
            if self.rules.chosen.is_none() {
                hints.push(Hint::new("→", rules.key_rule.as_str()));
            }
            hints.push(Hint::new("N", rules.key_make.as_str()));
            hints.push(Hint::new("C", rules.key_code.as_str()));
        }
        hints.push(Hint::new("T", words.key_type.as_str()));
        hints.push(Hint::new("A", words.key_add.as_str()));
        let pane = Env::of(ui).words::<PaneWords>();
        hints.push(Hint::new("/", pane.key_find.as_str()));
        if self.files.chosen.is_none() && self.rules.chosen.is_none() {
            hints.push(Hint::new("F2", pane.key_rename.as_str()));
            hints.push(Hint::new("Alt ↑ ↓", pane.key_order.as_str()));
        }
        hints
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        // Rows that are dragged go back.
        if press.key == Key::Escape && self.pane.drag.take().is_some() {
            return true;
        }
        if self.rules.draft.is_some() {
            return match press.key {
                _ if press.mods.any() => false,
                Key::Enter if !press.repeat => self.rules.keep(cx),
                Key::Escape => {
                    self.rules.cancel();
                    true
                }
                _ => false,
            };
        }
        let chosen = self.rules.chosen.is_some();
        if chosen && press.mods.alt && matches!(press.key, Key::ArrowUp | Key::ArrowDown) {
            self.rules.move_by(press.key == Key::ArrowUp, cx);
            return true;
        }
        if press.mods == egui::Modifiers::ALT && matches!(press.key, Key::ArrowUp | Key::ArrowDown) {
            self.shift_chosen(press.key == Key::ArrowUp, cx);
            return true;
        }
        if press.mods == egui::Modifiers::SHIFT && press.key == Key::F10 && !press.repeat {
            self.ask_menu(cx);
            return true;
        }
        if press.mods.any() {
            return false;
        }
        match press.key {
            Key::ArrowUp if chosen => self.rules.step(-1),
            Key::ArrowDown if chosen => self.rules.step(1),
            Key::ArrowRight if !chosen && self.files.chosen.is_none() => self.rules.step(1),
            Key::ArrowLeft | Key::Escape if chosen => self.rules.chosen = None,
            Key::Enter if chosen && !press.repeat => self.rules.change(cx),
            Key::Delete | Key::Backspace if chosen && !press.repeat => self.rules.take_out(cx),
            Key::N if !press.repeat => self.make(cx),
            Key::C if !press.repeat => self.rules.code = !self.rules.code,
            Key::ArrowUp => self.next(-1, cx, &Env::of(ui).words::<FeaturesWords>()),
            Key::ArrowDown => self.next(1, cx, &Env::of(ui).words::<FeaturesWords>()),
            Key::F2 if !press.repeat => self.rename_chosen(cx),
            Key::Slash => self.look_for(),
            Key::Escape if self.pane.searching() => self.pane.find.clear(),
            // With nothing open there is nothing to leave.
            Key::Escape => {}
            Key::T => self.wish = WISH,
            Key::A if !press.repeat => add(cx),
            _ => return false,
        }
        true
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        if !self.pane_answer(tag, out, cx) {
            self.rules.answer(tag, out);
        }
    }

    fn save(&self) -> Value {
        json!({ "size": self.size, "code": self.rules.code, "folded": self.pane.folded })
    }

    fn restore(&mut self, state: &Value) {
        if let Some(size) = state.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.size = (size as f32).clamp(*SIZES.start(), *SIZES.end());
        }
        if let Some(code) = state.get("code").and_then(Value::as_bool) {
            self.rules.code = code;
        }
        if let Some(folded) = state.get("folded") {
            self.pane.restore(folded);
        }
    }

    fn work(&self) -> Vec<(&'static str, Value)> {
        vec![("features.text", json!(self.text))]
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        if let Some(text) = value.as_str().filter(|_| part == "features.text") {
            self.text = text.chars().take(super::shared::doc::MAX_TEXT).collect();
        }
    }

    fn returns(&self) -> bool {
        true
    }
}

/// The margin of the paper.
const SIDE: f32 = gap::XL;

#[cfg(test)]
mod tests;
