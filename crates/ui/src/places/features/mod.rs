//! Features: what the font does with letters by itself. The list at the left switches each feature and shows it in a few
//! letters; a line of text stands without the chosen feature and with it; its rules are below, as pictures and as code.
//!
//! | Module | Holds |
//! |---|---|
//! | [`list`] | the left pane: the features, what the font is ready for, lists of glyphs, shared code |
//! | [`arrange`] | what one does with them: choosing, order, names, the menus of the pane |
//! | [`suggest`] | the glyphs of the features the font is ready for |
//! | [`line`] | the text without the chosen feature and with it |
//! | [`code`] | the chosen entry: its rules or its code, what is wrong with it |
//! | [`files`] | features that are no entries: in files the code includes, or in shared code |
//! | [`included`] | the files the code includes: their rows, and the text of one in the code editor |
//! | [`book`] | the rules as the engine reads them, a page at a time |
//! | [`rules`], [`picture`] | the list of rules with what one can do with them; how a rule is drawn |
//! | [`draft`], [`maker`] | a rule one makes or changes: its glyphs, and the controls for them |
//! | [`trial`] | trying it on a copy of the font before it is kept |
//! | [`due`] | which entries the app writes are out of date |
//! | [`figures`] | what the fractions the app writes lack, and the step that makes it |
//! | [`language`], [`words`] | the languages the code names; the words of the rules |
//!
//! The values of the chosen entry stand in Properties (`properties::p31_feature`).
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
pub mod figures;
pub mod files;
pub mod included;
pub mod language;
pub mod line;
pub mod list;
pub mod maker;
pub mod picture;
pub mod rules;
pub mod suggest;
pub mod trial;
pub mod words;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Key, Rect, Response, Ui, pos2};
use glyphcraft_engine::font_changes::FontChange;
use serde_json::{Value, json};

use self::arrange::Pane;
use self::files::{Files, Known, Made};
use self::included::Included;
use self::line::Shown;
use self::list::Counts;
use self::rules::Rules;
use self::suggest::Suggested;
use self::trial::Trials;
use super::follow::{self, Then};
use super::kit::panel::{self, Choice, List, Number, Text, Turn};
use super::kit::{self, Icon, Way, way};
use super::proof::effects::Effects;
use super::proof::set::Shapers;
use super::properties::{Of, Properties, Thing, p31_feature};
use super::shared::order::{Flow, Order};
use super::shared::scripts;
use super::shared::words::Words;
use super::tokens::{Look, part};
use super::{Parts, Place, PlaceCx, PlaceDef, Press, used};
use crate::app::models::font_features::{self, EntryRow, FeaturesModel};
use crate::app::models::{ProjectCx, Stamp};
use crate::shell::font_info_tabs::{EntryKey, EntryKind, FeaturesView};

craft::ui::words! {
    /// The words of Features.
    pub struct FeaturesWords {
        /// The place's name in the bar.
        title: "glyphcraftFeatures.title" = "Features";
        properties: "glyphcraftFeaturesPlace.properties" = "Properties";
        text: "glyphcraftFeaturesPlace.text" = "Sample text";
        size: "glyphcraftFeaturesPlace.size" = "Size";
        weight: "glyphcraftFeaturesPlace.weight" = "Master or instance";
        /// Shared code without a name, by what it holds.
        unnamed: "glyphcraftFeaturesPlace.unnamed" = "Code without a name";
        unnamed_files: "glyphcraftFeaturesPlace.unnamedFiles" = "Included files";
        unnamed_languages: "glyphcraftFeaturesPlace.unnamedLanguages" = "Languages";
        /// Beside a feature that is no entry of the font.
        in_file: "glyphcraftFeaturesPlace.inFile" = "In a file";
        in_shared: "glyphcraftFeaturesPlace.inShared" = "In shared code";
        go_shared: "glyphcraftFeaturesPlace.goShared" = "Show Shared Code";
        go_file: "glyphcraftFeaturesPlace.goFile" = "Show File";
        choose: "glyphcraftFeaturesPlace.choose" = "No feature selected";
        /// Before the text without the feature, and before the one with it.
        off: "glyphcraftFeaturesPlace.off" = "Off";
        on: "glyphcraftFeaturesPlace.on" = "On";
        /// Over the rules of Fractions; `{figures}` lists the figures without a numerator, or without a denominator.
        no_numerators: "glyphcraftFeaturesPlace.noNumerators" = "No numerators for {figures}";
        no_denominators: "glyphcraftFeaturesPlace.noDenominators" = "No denominators for {figures}";
        no_fraction_slash: "glyphcraftFeaturesPlace.noFractionSlash" = "No fraction slash (the glyph fraction)";
        in_masters: "glyphcraftFeaturesPlace.inMasters" = "{line} in {masters}";
        locked_small_figures: "glyphcraftFeaturesPlace.lockedSmallFigures" = "Locked, so not made: {glyphs}";
        make_small_figures: "glyphcraftFeaturesPlace.makeSmallFigures" = "Make Them from the Figures";
        /// Over the rules of Standard Ligatures: the glyph `{joined}` is in it only under the name `{single}`.
        rename: "glyphcraftFeaturesPlace.rename" = "Rename {joined} to {single}";
        reading: "glyphcraftFeaturesPlace.reading" = "Reading features…";
        broken: "glyphcraftFeaturesPlace.broken" = "Error in the code";
        rules: "glyphcraftFeaturesPlace.rules" = "Rules";
        code: "glyphcraftFeaturesPlace.code" = "Code";
        /// The lock over rules the app writes.
        by_hand: "glyphcraftFeaturesPlace.byHand" = "Turn Off Automatic Update";
        /// An error in the code; `{line}` is its line.
        problem: "glyphcraftFeaturesPlace.problem" = "Line {line}: {message}";
    }
}

pub const DEF: PlaceDef = PlaceDef { id: "features", title, key: None, shows: true, make: || Box::new(FeaturesPlace::default()) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<FeaturesWords>().title.as_str().to_string()
}

/// The sizes of the text, in points per em, and those one picks.
const SIZES: std::ops::RangeInclusive<f32> = 8.0..=140.0;
const COMMON: [f64; 5] = [16.0, 24.0, 44.0, 72.0, 96.0];
/// The fields over the text: the widest its own field gets, the size and the weight.
const TEXT_FIELD: f32 = 320.0;
const SIZE_FIELD: f32 = 92.0;
const WEIGHT_FIELD: f32 = 120.0;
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
    /// The size as a drag of it began.
    size_was: f32,
    /// The field of the text wants the keyboard: for so many passes.
    wish: u8,
    words: Words,
    shapers: Shapers,
    effects: Effects,
    read: Option<Read>,
    ready: Option<Ready>,
    /// The glyphs of those features.
    suggested: Suggested,
    shown: Option<Shown>,
    /// The font with the chosen feature, which is not exported.
    woken: Trials,
    /// The document whose code was compiled for its errors.
    compiled: Option<u64>,
    rules: Rules,
    files: Files,
    included: Included,
    /// What the chosen feature makes that is no entry.
    made: Option<Made>,
    /// How many glyphs the lists have.
    counts: Counts,
    /// The left pane.
    pane: Pane,
    /// The right pane: for a feature, and for the other entries.
    properties: Properties,
    entry_form: p31_feature::Form,
}

impl Default for FeaturesPlace {
    fn default() -> Self {
        FeaturesPlace {
            text: String::new(),
            size: 44.0,
            size_was: 44.0,
            wish: 0,
            words: Words::default(),
            shapers: Shapers::default(),
            effects: Effects::default(),
            read: None,
            ready: None,
            suggested: Suggested::default(),
            shown: None,
            woken: Trials::default(),
            compiled: None,
            rules: Rules::default(),
            files: Files::default(),
            included: Included::default(),
            made: None,
            counts: Counts::default(),
            pane: Pane::default(),
            properties: Properties::default(),
            entry_form: p31_feature::Form::default(),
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

    /// Chooses the first feature of the list while nothing is chosen; compiles once, so that errors show.
    /// Later changes are compiled by themselves (`shell/feature_work.rs`). `asked`: an entry was asked for in this pass.
    fn attend(&mut self, model: &FeaturesModel, asked: bool, cx: &mut PlaceCx<'_>) {
        let doc = cx.view.doc.id;
        // A fault somebody went to is selected in the code.
        let jump = cx.old_window().view.font_info.features.jump.as_ref().map(|(key, _, _)| key.clone());
        if jump.is_some() {
            self.leave_file(cx);
            self.pane.reveal = jump;
            self.files.chosen = None;
            self.rules.code = true;
        }
        let list = features(model);
        // With nothing chosen the model shows the first entry there is, and shared code stands before the features.
        let app = cx.old_window();
        let chosen = &app.view.font_info.features.selected;
        let none = app.session.font().is_ok_and(|f| !chosen.iter().any(|key| key.resolve(&f.features).is_some()));
        let first = none && !asked && !self.elsewhere();
        if first && let Some(row) = list.first() {
            self.show_entries(&[key_of(row, 0)], cx);
        }
        if first
            && list.is_empty()
            && self.rules.draft.as_ref().is_none_or(|draft| draft.change.is_none())
            && self.files.known == Known::All
            && let Some(tag) = self.files.list.first().map(|filed| filed.tag.clone())
        {
            self.choose_filed(tag, cx);
        }
        if model.stale && !model.compiling && self.compiled != Some(doc) {
            self.compiled = Some(doc);
            crate::shell::feature_work::want(cx.app);
        }
    }

    /// Chooses the feature at `index`, which a command just added. One without rules is there to get its first one.
    fn choose_added(&mut self, index: usize, cx: &mut PlaceCx<'_>) {
        let Some(entry) = cx.view.doc.font.features.features.get(index) else { return };
        let bare = !entry.automatic && entry.code.trim().is_empty();
        let key = EntryKey { kind: EntryKind::Feature, name: entry.name.clone(), index };
        self.pane.find.clear();
        self.show_entries(&[key], cx);
        if bare && self.rules.draft.is_none() {
            self.rules.make(to_left(cx), false);
        }
    }

    /// Shows the feature `tag`, which is no entry.
    fn choose_filed(&mut self, tag: String, cx: &mut PlaceCx<'_>) {
        self.leave_file(cx);
        self.files.chosen = Some(tag);
        self.rules.cancel();
        self.rules.chosen = None;
    }

    /// Reads which features stand outside the entries, and the included files.
    fn read_files(&mut self, cx: &mut PlaceCx<'_>) {
        let weight = cx.view.weight;
        let setting = self.shapers.of(cx, weight);
        self.files.sync(cx.view.doc.id, &cx.view.doc.font.features, &setting);
        // A request can read what shows here, whoever acted last.
        crate::control::own(cx.old_window(), |app| self.included.follow(app));
    }

    /// Reads the rules of what is chosen: a feature that stands in a file or in shared code, or the entry.
    fn sync_rules(&mut self, model: &FeaturesModel, cx: &mut PlaceCx<'_>) {
        if let Some(tag) = &self.files.chosen {
            let key = EntryKey { kind: EntryKind::Feature, name: tag.clone(), index: 0 };
            self.rules.sync(&key, false, Some(self.included.reads), cx);
        } else if let Some(entry) = &model.entry {
            self.rules.sync(&entry.key, entry.automatic, None, cx);
        }
    }

    /// Shows the feature again whose rule was being made or changed as this font went behind another one. Returns whether it
    /// asked for one.
    fn bring_back(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let app = cx.old_window();
        let documents = app.session.documents();
        self.rules.only_open(|id| documents.iter().any(|doc| doc.id == id));
        let view = &mut app.view.font_info.features;
        let went = view.went.take().filter(|(_, key)| view.selected.contains(key));
        let doc = Rc::clone(&cx.view.doc);
        // Somebody goes to another entry: the rule waits until its feature is picked.
        let elsewhere = went.is_some_and(|(id, _)| id == doc.id);
        let Some(entry) = self.rules.goes_to(doc.id, &doc.font.features).filter(|_| !elsewhere) else { return false };
        self.show_entries(&[entry], cx);
        true
    }

    /// Starts a rule for the chosen feature.
    fn make(&mut self, cx: &mut PlaceCx<'_>) {
        let model = self.model(cx);
        if let Some(entry) = model.entry.as_ref().filter(|e| e.key.kind == EntryKind::Feature && !self.elsewhere()) {
            self.rules.make(to_left(cx), entry.automatic);
        }
    }

    /// The form in Properties of the chosen entry.
    fn form_of_chosen(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let model = self.model(cx);
        if let Some(tag) = self.files.chosen.clone() {
            let mut glyphs = self.made(cx, &tag);
            if glyphs.is_empty() {
                glyphs = Rc::new(self.rules.book.gives());
            }
            let on = !self.files.off.contains(&tag);
            match panel::flow(ui, "p31_feature.filed", |ui| p31_feature::filed(ui, &tag, &glyphs, on, cx)) {
                Some(true) => {
                    self.files.off.remove(&tag);
                }
                Some(false) => {
                    self.files.off.insert(tag);
                }
                None => {}
            }
            return;
        }
        // A file has no values of its own.
        if self.included.open.is_some() {
            return;
        }
        let Some(entry) = &model.entry else { return };
        if entry.key.kind == EntryKind::Feature {
            self.properties.show_in_pane(ui, &mut Of::new(&Thing::Feature(entry.key.index)), cx);
        } else {
            panel::flow(ui, "p31_feature.entry", |ui| self.entry_form.entry(ui, &entry.key, cx));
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
    use crate::shell::font_info::{InfoDialog, OPEN_DIALOG, open_params};
    cx.run_then("", CommandRef::with_params(OPEN_DIALOG, open_params(&InfoDialog::FeaturePicker)), Then::Feature);
}

impl Place for FeaturesPlace {
    fn carry(&mut self, change: &FontChange) {
        self.properties.carry(change);
    }

    fn another_font(&mut self) {
        self.properties = Properties::default();
        self.rules.another_font();
        self.pane.another_font();
    }

    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts { weights: false, ..Parts::ALL }
    }

    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FeaturesWords>();
        let all = ui.available_rect_before_wrap();
        let (top, bottom) = (all.center().y - part::field() / 2.0, all.center().y + part::field() / 2.0);
        let field = |left: f32, right: f32| Rect::from_min_max(pos2(left, top), pos2(right.max(left), bottom));
        let weight = field(all.right() - WEIGHT_FIELD, all.right());
        let size = field(weight.left() - part::S - SIZE_FIELD, weight.left() - part::S);
        let text = field(all.left(), (all.left() + TEXT_FIELD).min(size.left() - part::M));
        let [weight, size, text] = [weight, size, text].map(|at| Way::of(all).rect(at));
        let name = words.text.as_str();
        let take = self.wish > 0;
        let line = |ui: &mut Ui| Text::new(name, None).placeholder(name).icon(Icon::Type).take(take).live(ui, text, &mut self.text);
        let typed = ui.push_id(cx.slot.with("features text"), line).inner;
        kit::tip(ui, "features.text", text, &format!("{}  T", words.text.as_str()));
        if typed.has_focus {
            self.wish = 0;
        }
        let range = f64::from(*SIZES.start())..=f64::from(*SIZES.end());
        let number =
            Number::new(words.size.as_str(), Some(f64::from(self.size))).icon(Icon::Size).unit("pt").common(&COMMON).range(range).decimals(0);
        match number.show(ui, size) {
            Some(Turn::Begin) => self.size_was = self.size,
            Some(Turn::To(to) | Turn::Done(to) | Turn::Put(to)) => self.size = to as f32,
            Some(Turn::Back) => self.size = self.size_was,
            None => {}
        }
        let choices: Vec<Choice<usize>> = cx.view.doc.names.iter().enumerate().map(|(at, name)| Choice::new(at, name.clone())).collect();
        let now = cx.view.weight;
        if let Some(to) = List::new(words.weight.as_str(), Some(&now), &choices).off(choices.len() < 2).show(ui, weight)
            && let Some(to) = cx.view.at(to).weight().map(|weight| weight.stand())
        {
            cx.move_to(to);
        }
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.list(ui, cx);
    }

    fn middle(&mut self, ui: &mut Ui, _: &Response, cx: &mut PlaceCx<'_>) {
        self.wish = self.wish.saturating_sub(1);
        self.rules.wish = self.rules.wish.saturating_sub(1);
        let asked = self.bring_back(cx);
        let model = self.model(cx);
        self.attend(&model, asked, cx);
        self.read_files(cx);
        if std::mem::take(&mut self.rules.leaves) {
            self.files.chosen = None;
        }
        self.sync_rules(&model, cx);
        let paper = ui.max_rect();
        // Large letters leave the code half of the room.
        let top = Rect::from_min_max(paper.min, pos2(paper.right(), paper.center().y));
        let end = kit::part(ui, top, "line", egui::Layout::top_down(egui::Align::Min), |ui| cx.finished(|cx| self.line(ui, &model, cx)));
        let below = end.min(top.bottom());
        ui.painter().hline(paper.x_range(), below.round() + 0.5, egui::Stroke::new(1.0, Look::of(ui).split));
        self.entry(ui, &model, Rect::from_min_max(pos2(paper.left(), below + 1.0), paper.max), cx);
        if self.rules.waits() {
            ui.ctx().request_repaint();
        }
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FeaturesWords>();
        panel::fold_tabs(ui, cx, cx.slot.with("features properties"), words.properties.as_str());
        self.form_of_chosen(ui, cx);
        cx.folding = None;
    }

    /// `{script, language}` begins a rule for a language: Properties sends it.
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        let tag = |key: &str| at.get(key).and_then(Value::as_str).map(str::to_string);
        if let Some(language) = tag("script").zip(tag("language")) {
            self.make(cx);
            if let Some(draft) = &mut self.rules.draft {
                draft.language = Some(language);
            }
        }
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
        // Beside the code the arrows go from feature to feature.
        let chosen = self.rules.chosen.is_some() && !self.rules.code;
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
        // With these one goes along the rules of the page; the arrows up and down else go along the list at the left.
        let along = matches!(press.key, Key::ArrowUp | Key::ArrowDown) && chosen;
        let key = way::key(press.key);
        if along || key == Key::ArrowRight {
            cx.uses_middle(ui.ctx());
        }
        match key {
            Key::ArrowUp if chosen => self.rules.step(-1),
            Key::ArrowDown if chosen => self.rules.step(1),
            Key::ArrowRight if !chosen && !self.rules.code && self.included.open.is_none() => self.rules.step(1),
            Key::ArrowLeft | Key::Escape if chosen => self.rules.chosen = None,
            Key::Enter if chosen && !press.repeat => self.rules.change(cx),
            Key::Delete | Key::Backspace if chosen && !press.repeat => self.rules.take_out(cx),
            Key::N if !press.repeat => self.make(cx),
            Key::C if !press.repeat && self.included.open.is_none() => self.rules.code = !self.rules.code,
            Key::ArrowUp | Key::ArrowDown => {
                let by = if press.key == Key::ArrowUp { -1 } else { 1 };
                let keys = self.next(by, cx, &Env::of(ui).words::<FeaturesWords>());
                cx.picks_in(ui.ctx(), used::LEFT, used::Thing::of(keys));
            }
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

    fn follow(&mut self, _: Then, made: &follow::Made, _: &Value, cx: &mut PlaceCx<'_>) {
        match made {
            follow::Made::Rule(id) => {
                let model = self.model(cx);
                self.sync_rules(&model, cx);
                self.rules.choose_made(id, cx);
            }
            follow::Made::Feature(index) => self.choose_added(*index, cx),
            follow::Made::Master(_) | follow::Made::Style(_) | follow::Made::Axis(_) | follow::Made::Glyph(_) | follow::Made::Glyphs(_) => {}
        }
    }

    fn save(&self) -> Value {
        json!({ "size": self.size, "code": self.rules.code })
    }

    fn restore(&mut self, state: &Value) {
        if let Some(size) = state.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.size = (size as f32).clamp(*SIZES.start(), *SIZES.end());
        }
        if let Some(code) = state.get("code").and_then(Value::as_bool) {
            self.rules.code = code;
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

#[cfg(test)]
mod tests;
