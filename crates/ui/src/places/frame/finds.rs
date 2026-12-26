//! What Search finds besides letters, sets and languages: every place and page, panel, tool, command, field of Font Info
//! and setting, by its name, by what other apps call it ([`other_words`]) and by what it does. What can't run now
//! says why. Each is found by its name in the language of the window and by the English one.
//!
//! The list is made once as Search opens, and again when the menus change under it.

#[cfg(not(target_arch = "wasm32"))]
use craft::automation::ui::agents::AgentsWords;
use craft::menu::{Item, Node};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::cmd::fit_curve::APPLY_STEP;
use glyphcraft_engine::language_list::folded;
use glyphcraft_engine::settings::{COLOR_PREFIX, GUIDE_OPACITY, SCREEN, SECTIONS, ScreenDef};
use glyphcraft_engine::shortcuts::{Platform, display};
use glyphcraft_engine::window_commands::fit_curve_keys;
use serde_json::{Value, json};

use super::Places;
use super::other_words;
use super::search::{Goal, SearchWords};
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, menu_alternates, menu_labels, names, plain_text, shortcuts};
use crate::canvas::text::input::TEXT_MODE;
#[cfg(not(target_arch = "wasm32"))]
use crate::dialogs::prefs::agents;
use crate::dialogs::prefs::table::{COLOR_ITEMS, Item as Row, Page, State, color_name};
use crate::dialogs::prefs::words::PrefsWords;
use crate::places::edit::color::ColorWords;
use crate::places::edit::frame::panels::{Body, PANELS, Stands};
use crate::places::edit::layers::Peek;
use crate::places::edit::tool::TOOLS;
use crate::places::kit::controls::key_names;
use crate::places::properties::p01_master::MasterWords;
use crate::places::weights::WeightsWords;
use crate::places::weights::lists::MastersWords;
use crate::places::{edit, info, start, weights};
use crate::shell::commands::MODULES;
use crate::shell::dock::PanelWords;
use crate::shell::every_master;

/// One thing Search leads to.
pub struct Thing {
    pub name: String,
    /// Where it stands: its menu, or what kind of thing it is.
    pub under: String,
    /// Its key, as this system writes it.
    pub key: String,
    /// Why it can't run now.
    pub why: Option<String>,
    pub goal: Goal,
    /// The name, in English too, and the words of it, without capitals and accents.
    phrases: Vec<String>,
    words: Vec<String>,
    /// What else it is called.
    others: Vec<String>,
    /// What means this thing first ([`other_words::leading`]).
    first: Vec<String>,
    also: Vec<String>,
    /// The words of what it does.
    about: Vec<String>,
}

/// The words of `text`: `hheaAscender` has two.
fn words_of(text: &str, out: &mut Vec<String>) {
    let mut word = String::new();
    let mut small = false;
    for c in text.chars() {
        if !word.is_empty() && (!c.is_alphanumeric() || (small && c.is_uppercase())) {
            out.push(folded(&std::mem::take(&mut word)));
        }
        small = c.is_lowercase();
        if c.is_alphanumeric() {
            word.push(c);
        }
    }
    if !word.is_empty() {
        out.push(folded(&word));
    }
}

impl Thing {
    fn new(name: impl Into<String>, under: impl Into<String>, goal: Goal) -> Thing {
        let name = name.into();
        let mut words = Vec::new();
        words_of(&name, &mut words);
        let plain = names::plain(&name);
        let thing = Thing {
            phrases: vec![folded(name.trim_end_matches('…'))],
            name,
            under: under.into(),
            key: String::new(),
            why: None,
            goal,
            words,
            others: Vec::new(),
            first: Vec::new(),
            also: Vec::new(),
            about: Vec::new(),
        };
        thing.called_all(plain.as_deref())
    }

    /// Its name is `english` in the code, and it is found by that as by the one that shows.
    fn in_english(mut self, english: &str) -> Thing {
        let phrase = folded(english.trim_end_matches('…'));
        if self.phrases.contains(&phrase) {
            return self;
        }
        self.phrases.push(phrase);
        words_of(english, &mut self.words);
        let plain = names::plain(english);
        self.called_all(plain.as_deref())
    }

    /// [`Thing::in_english`] for a name that came out of a table of words.
    fn also_in_english(self, t: &Tongue) -> Thing {
        // One with its English has it from the code.
        if t.is_english() || self.phrases.len() > 1 {
            return self;
        }
        let english = t.english_of(&self.name);
        english.iter().fold(self, |thing, name| thing.in_english(name))
    }

    /// It is also called `name`.
    fn called(mut self, name: &str) -> Thing {
        words_of(name, &mut self.also);
        self.others.push(folded(name.trim_end_matches('…')));
        self
    }

    fn called_all<'a>(self, names: impl IntoIterator<Item = &'a str>) -> Thing {
        names.into_iter().fold(self, Thing::called)
    }

    /// The thing `id`, which others call by other names and some words mean first.
    fn known_as(self, id: &str) -> Thing {
        let first = other_words::leading(id);
        let mut thing = self.called_all(other_words::of(id)).called_all(first.iter().copied());
        thing.first.extend(first.into_iter().map(folded));
        thing
    }

    /// The words `text` stand near it, such as the heading over it: they find it with a word of its name.
    fn near(mut self, text: &str) -> Thing {
        words_of(text, &mut self.also);
        self
    }

    fn does(mut self, about: &str) -> Thing {
        words_of(about, &mut self.about);
        self
    }

    /// [`Thing::does`] for the English text `about`, which is looked through in the language of `t` too.
    fn does_in(self, t: &Tongue, about: &str) -> Thing {
        if t.is_english() { self.does(about) } else { self.does(about).does(&t.name(about)) }
    }

    fn with_key(mut self, t: &Tongue, key: Option<String>) -> Thing {
        self.key = key.map(|key| key_names(t, &display(&key, Platform::here()))).unwrap_or_default();
        self
    }

    fn unless(mut self, why: Option<String>) -> Thing {
        self.why = why;
        self
    }

    /// How well it answers what was typed, from 0 (it is called that) to 6; `None` when it does not.
    pub fn rank(&self, typed: &Typed) -> Option<u8> {
        let text = typed.text.as_str();
        if self.phrases.iter().any(|p| p == text) || self.first.iter().any(|f| f == text) {
            return Some(0);
        }
        if self.phrases.iter().any(|p| p.starts_with(text)) || self.others.iter().any(|o| o == text) {
            return Some(1);
        }
        let starts = |words: &[String], word: &String| words.iter().any(|w| w.starts_with(word.as_str()));
        let all = |test: &dyn Fn(&String) -> bool| !typed.words.is_empty() && typed.words.iter().all(test);
        if all(&|w| starts(&self.words, w)) {
            return Some(2);
        }
        if self.others.iter().any(|o| o.starts_with(text)) {
            return Some(2);
        }
        if all(&|w| starts(&self.words, w) || starts(&self.also, w)) {
            return Some(3);
        }
        // Scripts that part no words, and the middle of a word.
        if self.phrases.iter().any(|p| p.contains(text)) || self.others.iter().any(|o| o.contains(text)) {
            return Some(4);
        }
        // What it does is looked through for whole questions, not for the two letters one began with.
        let long = |w: &String| w.chars().count() > 2 || !w.is_ascii();
        if typed.words.iter().any(long) && all(&|w| starts(&self.words, w) || starts(&self.also, w) || starts(&self.about, w)) {
            return Some(6);
        }
        None
    }

    /// How many of the typed words stand in no word of its name, where they were found around it (`rank` 3 and more):
    /// for "panel preview" Preview comes before a panel that others call a preview.
    pub fn lacks(&self, typed: &Typed, rank: u8) -> usize {
        if rank < 3 {
            return 0;
        }
        typed.words.iter().filter(|word| !self.words.iter().any(|w| w.starts_with(word.as_str()))).count()
    }
}

/// What was typed, made ready to compare.
pub struct Typed {
    pub text: String,
    words: Vec<String>,
}

/// Most words of a search that count.
const WORDS: usize = 16;

impl Typed {
    pub fn new(raw: &str) -> Typed {
        let mut words = Vec::new();
        words_of(raw, &mut words);
        words.truncate(WORDS);
        // `x-height` is one thing to look for, `hheaAscender` too: the whole of it is compared with the names as well.
        Typed { text: folded(raw.trim()), words }
    }
}

/// Everything there is to go to, the places first. The order is the one of equally good answers.
pub fn all(ui: &Ui, places: &Places, app: &GlyphCraftApp) -> Vec<Thing> {
    let t = &app.tongue;
    let words = Env::of(ui).words::<SearchWords>();
    let no_font = places.doc.is_none().then(|| words.no_font.as_str().to_string());
    let mut out = Vec::new();
    for def in crate::places::PLACES.iter().filter(|def| def.shows) {
        let id = format!("place.{}", def.id);
        out.push(
            Thing::new((def.title)(ui), words.place.as_str(), Goal::Place(def.id, serde_json::Value::Null))
                .known_as(&id)
                .with_key(t, def.key.map(|key| key.symbol_or_name().to_string()))
                .unless(no_font.clone().filter(|_| def.id != start::DEF.id)),
        );
    }
    // Color layers are listed and added in a panel of Edit.
    let colors = Env::of(ui).words::<ColorWords>();
    let layers = Env::of(ui).words::<PanelWords>();
    let goal = Goal::Place(edit::DEF.id, json!({ "color": "layers" }));
    out.push(
        Thing::new(colors.colors.as_str(), layers.edit_layers.as_str(), goal)
            .called_all(other_words::of("edit.layers.color"))
            .unless(no_font.clone()),
    );
    let lines = Env::of(ui).words::<edit::EditWords>();
    let goal = Goal::Place(edit::DEF.id, json!({ "line": edit::NEW_LINE }));
    out.push(Thing::new(lines.add_line.as_str(), (edit::DEF.title)(ui), goal).unless(no_font.clone()));
    let title = (weights::DEF.title)(ui);
    let lists = Env::of(ui).words::<MastersWords>();
    let form = Env::of(ui).words::<MasterWords>();
    // The heights stand in Properties while a master is selected.
    for (id, name, view) in
        [("weights.heights", &form.heights, "masters"), ("weights.styles", &lists.styles, "styles"), ("weights.axes", &lists.axes, "axes")]
    {
        let goal = Goal::Place(weights::DEF.id, json!({ "view": view }));
        out.push(Thing::new(name.as_str(), title.clone(), goal).known_as(id).unless(no_font.clone()));
    }
    let letter = Env::of(ui).words::<WeightsWords>();
    let goal = Goal::Place(weights::DEF.id, json!({ "view": "letter" }));
    out.push(Thing::new(letter.letter.as_str(), title, goal).known_as("weights.letter").unless(no_font.clone()));
    commands(ui, app, &mut out);
    panels(ui, app, &words, no_font.as_ref(), &mut out);
    for button in TOOLS.iter().flat_map(|tool| tool.buttons) {
        let goal = Goal::Place(edit::DEF.id, json!({ "tool": button.id }));
        let key = Some(crate::places::kit::controls::shortcut(ui.ctx(), &button.keys()));
        let id = format!("tool.{}", button.id);
        let thing = Thing::new((button.name)(ui), words.tool.as_str(), goal).known_as(&id);
        out.push(thing.near("tool").near(words.tool.as_str()).with_key(t, key).unless(no_font.clone()));
    }
    for entry in info::entries(ui) {
        let under = format!("{} › {}", words.info.as_str(), entry.page.name(ui));
        out.push(field_of(t, &entry, under).unless(no_font.clone()));
    }
    settings(ui, app, &words, &mut out);
    let mut out: Vec<Thing> = out.into_iter().map(|thing| thing.also_in_english(t)).collect();
    // Of equally good answers the first one is chosen.
    out.sort_by_key(|thing| thing.first.is_empty());
    out
}

/// A field of Font Info, which stands `under` something.
pub fn field_of(t: &Tongue, entry: &info::Entry, under: String) -> Thing {
    Thing::new(entry.name.clone(), under, Goal::Info(entry.at.clone()))
        .in_english(&entry.english)
        .called_all(entry.others.iter().map(String::as_str))
        .near("font info")
        .near(&t.name("Font Info"))
        .does_in(t, &entry.about)
}

/// What people look for in Font Info and find elsewhere: the heights, the axes and the weights, which stand with the drawings.
pub fn beside_info(ui: &Ui) -> [Thing; 3] {
    let words = Env::of(ui).words::<MastersWords>();
    let title = (weights::DEF.title)(ui);
    let list = |name: &str, view: &str, id: &str| Thing::new(name, title.clone(), Goal::Place(weights::DEF.id, json!({ "view": view }))).known_as(id);
    let place = Env::of(ui).words::<SearchWords>();
    let weights = Thing::new((weights::DEF.title)(ui), place.place.as_str(), Goal::Place(weights::DEF.id, serde_json::Value::Null));
    let heights = list(Env::of(ui).words::<MasterWords>().heights.as_str(), "masters", "weights.heights");
    let t = Tongue::of(ui);
    [heights, list(words.axes.as_str(), "axes", "weights.axes"), weights.known_as("place.weights")].map(|thing| thing.also_in_english(&t))
}

/// The rows of the menus, then the commands without a row that need nothing told: those with a key or a dialog.
fn commands(ui: &Ui, app: &GlyphCraftApp, out: &mut Vec<Thing>) {
    let t = &app.tongue;
    let mut seen: Vec<&str> = SKIPPED.to_vec();
    seen.extend(crate::places::edit::frame::REPLACED_ROWS);
    for id in PANELS.iter().filter_map(opener) {
        seen.push(id);
    }
    let hidden = seen.len();
    let mut rows = Vec::new();
    for menu in &app.catalog.drawn_menu().menus {
        items(&menu.children, &Named::new(&menu.title, menu.english.as_deref()), &mut rows);
    }
    for (item, under) in &rows {
        let name = Named::new(&item.label, item.english.as_deref());
        let id = item.command.id.as_str();
        if seen.iter().take(hidden).any(|s| *s == id) || (id == "places.arrange" && !no_parameters(&item.command)) {
            continue;
        }
        seen.push(id);
        // The rows for the master in use have the names of those for all masters.
        if let (every_master::ONLY, Some(master)) = (id, app.catalog.master()) {
            let runs = item.command.params.get("command").and_then(Value::as_str).unwrap_or_default();
            let why = (!item.enabled).then(|| reason(app, runs, &name, item.tooltip.as_deref()));
            let name = Named {
                shown: every_master::only_in_drawn(t, name.shown.trim_end_matches('…'), master),
                english: format!("{} {}", name.english.trim_end_matches('…'), every_master::only_in(master)),
            };
            out.push(command(ui, app, name, under, item.command.clone()).unless(why));
            continue;
        }
        let why = (!item.enabled).then(|| reason(app, id, &name, item.tooltip.as_deref()));
        out.push(command(ui, app, name, under, item.command.clone()).unless(why));
    }
    let allowed = app.catalog.allowed();
    let mut add = |id: &'static str, label: &'static str, menu: &[&str], keyed: bool| {
        let runs = keyed || app.catalog.has_dialog(id) || menu_alternates::alternate_of(id).is_some();
        if !runs || seen.contains(&id) || every_master::left_out(id) || menu_alternates::row_taken_by_dialog(id) {
            return;
        }
        let label = menu_labels::label(id, label, &[], true);
        let label = names::label(id, &label);
        let name = Named { shown: t.command(id, &label).into_owned(), english: label.to_string() };
        let menu: Vec<_> = menu.iter().map(|part| names::words(part)).collect();
        let shown: Vec<_> = menu.iter().map(|part| t.name(part)).collect();
        let under = Named { shown: shown.join(" › "), english: menu.join(" › ") };
        let why = (!allowed.contains(id)).then(|| reason(app, id, &name, None));
        out.push(command(ui, app, name, &under, CommandRef::new(id)).unless(why));
    };
    for spec in glyphcraft_engine::cmd::command_specs() {
        // The key of a panel acts on the row chosen in it, which Search has not.
        if spec.when.is_some_and(|when| when.starts_with("panel:")) || spec.id == APPLY_STEP {
            continue;
        }
        add(spec.id, spec.label, spec.menu, spec.shortcut.is_some());
    }
    for own in MODULES.iter().flat_map(|module| module.commands) {
        // Edit Base Glyph has no row in the menus and no key, and is one of the ways to open an accent.
        let found = own.shortcut.is_some() || Peek::of_command(own.id).is_some() || own.id == "component.editBaseGlyph";
        add(own.id, own.label, own.menu, found);
    }
    fit_curve(ui, app, out);
}

/// The eight steps of Fit Curve, each with its key.
fn fit_curve(ui: &Ui, app: &GlyphCraftApp, out: &mut Vec<Thing>) {
    let Some(spec) = glyphcraft_engine::find_command(APPLY_STEP) else { return };
    let t = &app.tongue;
    let why = (!app.catalog.allowed().contains(APPLY_STEP)).then(|| reason(app, APPLY_STEP, &Named::new(spec.label, None), None));
    let first = (1, app.catalog.shortcut(APPLY_STEP, spec.shortcut));
    let further = fit_curve_keys(Platform::here()).into_iter().zip(2..).map(|(key, step)| (step, Some(key.shortcut)));
    for (step, key) in std::iter::once(first).chain(further) {
        let name = Named { shown: format!("{} {step}", t.command(APPLY_STEP, spec.label)), english: format!("{} {step}", spec.label) };
        let run = CommandRef::with_params(APPLY_STEP, json!({ "step": step }));
        out.push(command(ui, app, name, &Named::new("", None), run).with_key(t, key).unless(why.clone()));
    }
}

/// Commands Search leaves out: itself, the row of the other window, and what the panels below stand for.
const SKIPPED: &[&str] =
    &["app.commandPalette", crate::places::commands::PANELS_ROW, crate::places::make::COMPONENT, "window.togglePanel", "window.palette"];

fn no_parameters(command: &CommandRef) -> bool {
    command.params.is_null() || command.params.as_object().is_some_and(serde_json::Map::is_empty)
}

/// A name, or the path to a row, as it shows and in English.
#[derive(Clone)]
struct Named {
    shown: String,
    english: String,
}

impl Named {
    /// `english` is `None` for what shows in English.
    fn new(shown: &str, english: Option<&str>) -> Named {
        Named { shown: shown.to_string(), english: english.unwrap_or(shown).to_string() }
    }
}

fn items<'a>(nodes: &'a [Node], under: &Named, out: &mut Vec<(&'a Item, Named)>) {
    for node in nodes {
        match node {
            Node::Item(item) => out.push((item, under.clone())),
            Node::Submenu { label, english, children, .. } => {
                let shown = format!("{} › {label}", under.shown);
                let english = format!("{} › {}", under.english, english.as_deref().unwrap_or(label));
                items(children, &Named { shown, english }, out);
            }
            _ => {}
        }
    }
}

fn command(ui: &Ui, app: &GlyphCraftApp, name: Named, stands: &Named, command: CommandRef) -> Thing {
    let t = &app.tongue;
    let mut under = stands.shown.clone();
    let id = command.id.as_str().to_string();
    let engine = glyphcraft_engine::find_command(&id).map(|spec| (spec.label, spec.shortcut));
    let own = || crate::shell::commands::find(&id).map(|(_, own)| (own.label, own.shortcut));
    let known = engine.or_else(own);
    let plain = no_parameters(&command);
    // A row that gives its command a word has no key: the key is the plain command's.
    let mut key = known.filter(|_| plain).and_then(|(_, built_in)| app.catalog.shortcut(&id, built_in));
    // The keys of the older text mode do nothing in this window, but for those Spacing and Text have: they stand with the
    // name of the tool, and those that kern with what they do.
    if glyphcraft_engine::find_command(&id).is_some_and(|spec| spec.when == Some(TEXT_MODE)) {
        let tools = Env::of(ui).words::<edit::EditWords>();
        if edit::space::has_key(app.catalog.custom(), &id) {
            under = tools.space.as_str().to_string();
        } else if edit::kern::caret::has_key(app.catalog.custom(), &id) {
            let words = Env::of(ui).words::<edit::kern::caret::KernKeyWords>();
            under = edit::kern::caret::named(&words, &id, tools.text.as_str()).unwrap_or(under);
        } else {
            key = None;
        }
    } else if shortcuts::taken(app, &id) {
        key = None;
    }
    // The keys of the drawing tools are in no keymap.
    let key = key.or_else(|| Peek::of_command(&id).map(|peek| peek.letter().to_string()));
    let mut thing = Thing::new(name.shown, under.clone(), Goal::Command(command)).in_english(&name.english).near(&under).with_key(t, key);
    if !t.is_english() {
        thing = thing.near(&stands.english);
    }
    if plain {
        thing = thing.known_as(&id);
        if let Some((label, _)) = known {
            thing = thing.called(label);
        }
    }
    thing.does_in(t, glyphcraft_engine::help::text(&id).unwrap_or_default())
}

/// Why the command `id` with the name `named` can't run now, in the few words of its menu row or of its own rule.
fn reason(app: &GlyphCraftApp, id: &str, named: &Named, tooltip: Option<&str>) -> String {
    let refused = || glyphcraft_engine::find_command(id).and_then(|spec| (spec.enabled)(&app.session).err()).map(|e| e.to_string());
    let greyed = || app.catalog.why_greyed(id).map(str::to_string);
    let why = tooltip.map(str::to_string).or_else(refused).or_else(greyed).unwrap_or_default();
    let why = plain_text::refusal(&app.tongue, &why, None);
    let without = |name: &str| why.strip_prefix(name.trim_end_matches('…')).and_then(|rest| rest.strip_prefix(": "));
    let why = without(&named.shown).or_else(|| without(&named.english)).unwrap_or(&why);
    let mut letters = why.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// The command that opens a panel, where one does more than show it.
fn opener(def: &crate::places::edit::frame::panels::PanelDef) -> Option<&'static str> {
    match def.stands {
        Stands::Window(command) | Stands::More(command) => command,
        _ => None,
    }
}

/// The panel that `command` opens in place of a row of a menu.
pub fn panel_of(command: &CommandRef) -> Option<&'static crate::places::edit::frame::panels::PanelDef> {
    PANELS.iter().find(|def| no_parameters(command) && opener(def).is_some_and(|id| command.id.as_str() == id))
}

/// The panels of Edit, which are also found by the names of the older panels they stand for. Those that open over the window
/// by themselves have rows in the menus.
fn panels(ui: &Ui, app: &GlyphCraftApp, words: &SearchWords, no_font: Option<&String>, out: &mut Vec<Thing>) {
    let t = &app.tongue;
    let names = Env::of(ui).words::<PanelWords>();
    let english = PanelWords::english();
    for def in PANELS {
        let goal = match (opener(def), def.body) {
            (Some(id), _) => Goal::Command(CommandRef::new(id)),
            (None, Body::Opens(place)) => Goal::Place(place, serde_json::Value::Null),
            _ => Goal::Panel(def.panel()),
        };
        let mut thing = Thing::new((def.name)(&names).as_str(), words.panel.as_str(), goal)
            .in_english((def.name)(&english).as_str())
            .known_as(def.id)
            .near("panel")
            .near(words.panel.as_str())
            .does((def.purpose)(&names).as_str())
            .does((def.purpose)(&english).as_str());
        for old in def.replaces.iter().chain(def.old()) {
            thing = thing.called(old.title(&names).as_str()).called(old.title(&english).as_str());
        }
        let key = opener(def).and_then(|id| {
            let built_in = crate::shell::commands::find(id).and_then(|(_, own)| own.shortcut);
            app.catalog.shortcut(id, built_in)
        });
        out.push(thing.with_key(t, key).unless(no_font.cloned()));
    }
}

/// What the preference `def` was called in the window with panels, which others and older texts still call it.
fn old_name(def: &ScreenDef) -> &'static str {
    // The slider over all of them was called "All", under this heading.
    if def.id == GUIDE_OPACITY { def.group } else { def.label }
}

/// The sections of Settings and their rows, as the window lists them now (`dialogs::prefs::table`).
fn settings(ui: &Ui, app: &GlyphCraftApp, words: &SearchWords, out: &mut Vec<Thing>) {
    let t = &app.tongue;
    let (w, english) = (Env::of(ui).words::<PrefsWords>(), PrefsWords::english());
    let state = State::of(app);
    let of_settings = words.settings.as_str();
    for page in Page::listed() {
        let open = || Goal::Command(CommandRef::with_params("app.settings", json!({ "section": page.id() })));
        let title = page.title(&w);
        let under = format!("{of_settings} › {title}");
        let near = |thing: Thing, group: &str, english_group: &str| {
            ["settings preferences", of_settings, title, page.title(&english), group, english_group].into_iter().fold(thing, Thing::near)
        };
        let section = Thing::new(title, of_settings, open()).in_english(page.title(&english)).near("settings preferences").near(of_settings);
        let before = SECTIONS.iter().filter(|s| s.id == page.id()).map(|s| s.label);
        out.push(section.called_all(before).called_all(other_words::of(&format!("settings.{}", page.id()))).near(page.keywords()));
        for row in Row::ALL.into_iter().filter(|row| row.page() == page && row.shows(&state)) {
            let thing = Thing::new(row.title(&w), under.clone(), open()).in_english(row.title(&english)).near(row.keywords());
            let mut thing = near(thing, row.group(&w), row.group(&english));
            // The window design is written with OK, not by its row.
            let ids = if row == Row::NewWindow { row.setting().into_iter().collect() } else { row.writes() };
            for def in ids.into_iter().filter_map(|id| SCREEN.iter().find(|def| def.id == id)) {
                thing = thing.called(old_name(def)).called(&t.name(old_name(def))).does_in(t, def.help);
            }
            out.push(match (row.help(&w), row.help(&english)) {
                (Some(help), Some(plain)) => thing.does(help).does(plain),
                _ => thing,
            });
        }
        if page == Page::Canvas {
            for item in COLOR_ITEMS {
                let thing = Thing::new(color_name(&w, item), under.clone(), open()).in_english(color_name(&english, item));
                let mut thing = near(thing, w.colors.as_str(), english.colors.as_str()).near("color colour");
                let old = SCREEN.iter().find(|def| def.id.strip_prefix(COLOR_PREFIX).and_then(|id| id.strip_suffix(".light")) == Some(item));
                if let Some(name) = old.and_then(|def| def.label.split(',').next()) {
                    thing = thing.called(name).called(&t.name(name));
                }
                out.push(thing);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if page == Page::Agents {
            let (words, plain) = (Env::of(ui).words::<AgentsWords>(), AgentsWords::english());
            for (name, plain) in agents::names(&w, &words).iter().zip(agents::names(&english, &plain)) {
                out.push(near(Thing::new(name.as_str(), under.clone(), open()).in_english(&plain), "", ""));
            }
        }
        // These sections show their preferences by the names of the engine's table.
        if matches!(page, Page::Devices | Page::Extensions) {
            for def in SCREEN.iter().filter(|def| def.section == page.id() && def.inert.is_none()) {
                let thing = Thing::new(&*t.name(def.label), under.clone(), open()).in_english(def.label);
                out.push(near(thing, t.name(def.group).as_ref(), def.group).does_in(t, def.help));
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Thing, Typed};
    use crate::places::frame::search::Goal;

    fn thing(name: &str) -> Thing {
        Thing::new(name, "Path", Goal::Setup(String::new()))
    }

    /// The name comes before what others call it, and that before what it does.
    #[test]
    fn the_better_answer_has_the_lower_rank() {
        let of = || thing("Remove Overlap").called("unite").does("Merges the shapes that lie over each other.");
        let rank = |typed: &str| of().rank(&Typed::new(typed));
        let ranks = ["remove overlap", "Remove", "unite", "over rem", "overlap unite", "verla", "merges shapes"].map(rank);
        assert_eq!(ranks, [Some(0), Some(1), Some(1), Some(2), Some(3), Some(4), Some(6)]);
        assert_eq!((rank("kern"), rank("me")), (None, None), "two letters do not look through what it does");
    }

    #[test]
    fn of_two_with_all_the_words_the_one_named_by_them_lacks_fewer() {
        let typed = Typed::new("panel preview");
        let lacks = |thing: Thing| thing.rank(&typed).map(|rank| (rank, thing.lacks(&typed, rank)));
        assert_eq!(lacks(thing("Preview").near("panel")), Some((3, 1)));
        assert_eq!(lacks(thing("Pairs").called("Kerning Pairs Preview").near("panel")), Some((3, 2)));
    }

    #[test]
    fn a_translated_name_is_found_as_it_shows_and_in_english() {
        let of = || thing("Überlappung entfernen").in_english("Remove Overlap").in_english("Remove Overlap");
        let rank = |typed: &str| of().rank(&Typed::new(typed));
        let ranks = ["überlappung entfernen", "remove overlap", "uberl", "remove", "overlap", "move"].map(rank);
        assert_eq!(ranks, [Some(0), Some(0), Some(1), Some(1), Some(2), Some(4)]);
        assert_eq!(of().phrases.len(), 2);
    }

    #[test]
    fn a_name_is_found_without_its_accents_by_its_parts_and_in_any_script() {
        let finds = |name: &str, typed: &str| thing(name).rank(&Typed::new(typed)).is_some();
        assert!(finds("Café Größe", "cafe") && finds("Café Größe", "GRÖ"));
        assert!(finds("hheaAscender", "ascender") && finds("hheaAscender", "hheaasc"));
        assert!(finds("間距", "距") && finds("Кернинг", "керн"));
    }
}
