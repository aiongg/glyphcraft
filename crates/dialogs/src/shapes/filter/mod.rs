//! 23.1.1 Filter window: a filter of the menu with its fields. The letters in the window follow while one types; Cancel puts
//! them back, and the button with the name of the master keeps the change as one step of Undo. Several filters and commands of the
//! menu Path can run in one go.

mod kinds;
mod steps;

pub use steps::from_settings;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::RichText;
use glyphcraft_kit::controls::{button, button_if, check, icon_button, icon_toggle, list_row, pick, words};
use glyphcraft_kit::engine::cmd::filter::corners_alike;
use glyphcraft_kit::engine::cmd::match_masters::compatible;
use glyphcraft_kit::engine::model::{Font, Glyph, Layer, Shape};
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Cx, Front, Look, Part, Room, RowDef, RowState, Ui, Value, gap, json, plain, size};
use glyphcraft_tools::Selection;
use glyphcraft_widgets::acting;
use glyphcraft_widgets::fields::{Cursor, Num, typing};
use glyphcraft_widgets::finder::{Choice, Finder};
use glyphcraft_widgets::form;
use glyphcraft_widgets::grip::Grips;

use super::at_export::{self, Handed};
use super::{has_letters, letters, listed};
use kinds::{COMPATIBLE, Field, Kind, Takes, Values, What};
use steps::Step;

const FIELD: f32 = 100.0;
const LIST: f32 = 160.0;
/// The room for what is said under the fields: three lines.
const SAID: f32 = 48.0;
/// How many letters follow while one types. The others change with the button.
const FOLLOWING: usize = 200;
const CHANGE: &str = "Change Bold";
const EXPORT: &str = "Use at Export…";
/// The longest name of a master that a button shows.
const LONGEST: usize = 20;
/// The longest name of saved steps.
const LONGEST_NAME: usize = 60;

thread_local! {
    /// The values of each filter that were used last.
    static USED: RefCell<BTreeMap<Kind, Values>> = const { RefCell::new(BTreeMap::new()) };
}

const NEEDS: &str = "Open a letter or select glyphs first";
/// Why a letter stays as it was when nothing of a change fits.
const TOO_MUCH: &str = "it has parts too thin or too close for this change";

macro_rules! rows {
    ($($row:literal),*) => {
        [RowDef::new("filter.rerun-last-filter", steps::rerun).when(steps::can_rerun).names(|_| steps::last()).needs("Use a filter on a letter first"),
        RowDef::new("filter.trace-image", |cx| open(cx, "filter.trace")).when(can_trace).needs("Open a letter with a picture first"),
        $(RowDef::new($row, |cx| open(cx, $row)).when(state).needs(NEEDS)),*]
    };
}

/// The rows of the menu: Rerun, and those that open the window.
pub const ROWS: [RowDef; 13] = rows![
    "filter.change-weight",
    "filter.adjust-stems",
    "filter.condense-extend",
    "filter.slanter",
    "filter.offset-curve",
    "filter.round-corners",
    "filter.rounded-font",
    "filter.simplify",
    "filter.extrude",
    "filter.hatch",
    "filter.roughen"
];

fn open(cx: &Cx<'_>, row: &'static str) {
    cx.desk(move |_, stand| stand.filter = Some(row));
    cx.open("23.1.1");
}

/// A filter changes the drawing in front, so it can't be used while the background is worked on.
fn state(cx: &Cx<'_>) -> RowState {
    if !has_letters(cx) || cx.in_background() { RowState::OFF } else { RowState::ON }
}

/// The most letters looked through for a picture.
const LOOKED_AT: usize = 1000;

/// Only a letter with a picture can be traced.
fn can_trace(cx: &Cx<'_>) -> RowState {
    let layer = cx.layer().or_else(|| cx.master());
    let has = |name: &String| {
        let glyph = cx.font().and_then(|font| font.glyph(name));
        glyph.zip(layer).and_then(|(glyph, layer)| glyph.layer(layer)).is_some_and(|layer| layer.info.image.is_some())
    };
    if state(cx).enabled && acting::chosen(cx).iter().take(LOOKED_AT).any(has) { RowState::ON } else { RowState::OFF }
}

/// What the window changes, as it was when it opened.
struct About {
    doc: u64,
    letters: Vec<String>,
    /// The id and the name of the layer one sees.
    layer: String,
    name: String,
    /// The master that layer belongs to, and all of them.
    master: String,
    masters: Vec<String>,
    /// What was selected in the open letter. It is taken away while the window is open, as its nodes change.
    selection: Selection,
}

/// The change that is shown.
#[derive(Default)]
struct Shown {
    /// The font as it was when the window opened.
    before: Option<Arc<Font>>,
    outcome: Outcome,
}

/// What came of it.
#[derive(Default)]
struct Outcome {
    refused: Option<String>,
    /// The letters are other than before; `None` until a change was worked out.
    changes: Option<bool>,
    /// The letters that were left as they were, by the reason.
    left: Vec<(String, Vec<String>)>,
    /// The letters that changed only in other masters, by the reason.
    some: Vec<(String, Vec<String>)>,
    /// The letters that got only a part of the change.
    less: Vec<String>,
    /// The letters whose masters matched before.
    apart: Vec<String>,
}

#[derive(Default)]
pub struct FilterWindow {
    about: Option<About>,
    steps: Vec<Step>,
    /// The step whose fields are shown.
    chosen: usize,
    /// The search behind the + for another step.
    adding: Finder,
    /// The name being typed for the steps.
    naming: Option<String>,
    /// The stem widths of the masters that change are measured first; `None` where Slanter has them.
    measured: Option<bool>,
    /// ⌥ is down: every master changes.
    all: bool,
    /// The change that was asked for last.
    asked: Option<Value>,
    shown: Rc<RefCell<Shown>>,
    cursor: Cursor,
}

impl FilterWindow {
    fn begin(&mut self, cx: &Cx<'_>) -> Option<()> {
        let kind = Kind::of_row(cx.stand.filter?)?;
        self.about = Some(About::of(cx, letters(cx))?);
        self.add(cx, kind);
        if cx.tab().is_some_and(|tab| tab.open_letter().is_some()) {
            cx.change_tab(|tab| tab.selection = Selection::new());
        }
        Some(())
    }

    /// Adds a step with the values used last and those that come from the master.
    fn add(&mut self, cx: &Cx<'_>, kind: Kind) {
        let Some(font) = cx.font() else { return };
        let mut values = kind.from_master(font, cx.master().unwrap_or_default());
        USED.with_borrow(|used| {
            for (key, value) in used.get(&kind).into_iter().flatten() {
                // The angle of an italic goes before the one used last, and so does what the masters need.
                if !["slant", COMPATIBLE].contains(key) || !values.contains_key(key) {
                    values.insert(key, value.clone());
                }
            }
        });
        self.chosen = self.steps.len();
        self.steps.push(Step { kind, values });
        self.measure(cx);
    }

    /// Whether the stems have to be measured before Slanter can go by them.
    fn measure(&mut self, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        let lacks = |master: &str| font.master(master).is_ok_and(|master| [false, true].iter().any(|way| font.first_stem(master, *way).is_none()));
        let slants = self.steps.iter().any(|step| step.kind == Kind::Slanter);
        self.measured = (slants && !font.stems.is_empty() && cx.master().is_some_and(lacks)).then(|| self.measured.unwrap_or(true));
    }

    /// The command for the first `most` letters.
    fn change(&self, about: &About, font: &Font, most: usize) -> Value {
        change(&self.steps, self.measured, about, font, most, self.all)
    }

    fn name(&self) -> &'static str {
        steps::name(&self.steps)
    }

    /// Shows the change in the font, without keeping it.
    fn follow(&mut self, cx: &Cx<'_>) {
        let (Some(about), Some(doc)) = (&self.about, cx.doc()) else { return };
        // The places of the selection are those from before the change.
        let before = Arc::clone(self.shown.borrow_mut().before.get_or_insert_with(|| Arc::clone(&doc.font)));
        let change = self.change(about, &before, FOLLOWING);
        if self.asked.as_ref() == Some(&change) {
            return;
        }
        self.asked = Some(change.clone());
        let (shown, name, layer) = (Rc::clone(&self.shown), self.name(), about.layer.clone());
        let letters: Vec<String> = about.letters.iter().take(FOLLOWING).cloned().collect();
        cx.work(move |session, _, _| {
            let outcome = match show(session, name, &change) {
                Ok(answer) => session.font().map(|now| Outcome::read(&answer, &before, now, &letters, &layer)),
                // The letters show no change, instead of the one before.
                Err(e) => session.cancel().and_then(|()| session.begin(name)).and(Err(e)),
            };
            shown.borrow_mut().outcome = outcome.unwrap_or_else(|e| Outcome { refused: Some(reason(&plain(&e))), ..Outcome::default() });
            None
        });
    }

    /// Keeps the change, for all letters, as one step of Undo.
    fn keep(&self, cx: &Cx<'_>) {
        let (Some(about), Some(before)) = (&self.about, self.shown.borrow().before.clone()) else { return };
        let (change, name) = (self.change(about, &before, usize::MAX), self.name());
        let (letters, layer) = (about.letters.clone(), about.layer.clone());
        let again = letters.len() > FOLLOWING || self.asked.as_ref() != Some(&change);
        self.remember();
        let (shown, ran) = (Rc::clone(&self.shown), self.steps.clone());
        cx.work(move |session, _, _| {
            if again {
                let outcome = show(session, name, &change).and_then(|answer| {
                    let now = session.font()?;
                    Ok(Outcome::read(&answer, &before, now, &letters, &layer))
                });
                match outcome {
                    Ok(outcome) => shown.borrow_mut().outcome = outcome,
                    Err(e) => {
                        let _ = session.cancel();
                        return Some(reason(&plain(&e)));
                    }
                }
            }
            if let Err(e) = session.commit() {
                return Some(plain(&e));
            }
            steps::ran(session, &ran);
            let words = shown.borrow().outcome.sentences(false).join(" ");
            (!words.is_empty()).then_some(words)
        });
    }

    /// The steps with their grips, when there are several. The fields of the chosen one stand below.
    fn list(&mut self, ui: &mut Ui) {
        if self.steps.len() < 2 {
            return;
        }
        let look = Look::of(ui);
        let (mut grips, mut gone) = (Grips::default(), None);
        for (at, step) in self.steps.iter().enumerate() {
            ui.push_id(("step", at), |ui| {
                ui.horizontal(|ui| {
                    grips.row(ui, "step");
                    let wide = (ui.available_width() - size::CONTROL - gap::S).max(1.0);
                    let row = ui.allocate_ui(egui::vec2(wide, size::CONTROL), |ui| list_row(ui, "name", at == self.chosen, size::CONTROL)).inner;
                    words(ui, row.0.shrink2(egui::vec2(gap::S, 0.0)), step.kind.name(), look.text);
                    row.1.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, at == self.chosen, step.kind.name()));
                    if row.1.clicked() {
                        self.chosen = at;
                    }
                    if icon_button(ui, "minus", "Remove this step", true) {
                        gone = Some(at);
                    }
                });
            });
        }
        if let Some((from, to)) = grips.end(ui)
            && from < self.steps.len()
        {
            let step = self.steps.remove(from);
            let to = if to > from { to.saturating_sub(1) } else { to }.min(self.steps.len());
            self.steps.insert(to, step);
            self.chosen = to;
        }
        if let Some(at) = gone.filter(|at| *at < self.steps.len()) {
            self.steps.remove(at);
            if at < self.chosen || self.chosen >= self.steps.len() {
                self.chosen = self.chosen.saturating_sub(1);
            }
        }
        ui.add_space(gap::M);
    }

    /// The + for another step, and the steps kept under a name.
    fn more(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let kept = steps::kept();
        let now = kept.iter().position(|one| one.steps == self.steps);
        let (mut save, mut drop) = (false, false);
        form::row(ui, "Steps", |ui| {
            if icon_button(ui, "plus", "Add a step", self.steps.len() < steps::MOST) {
                if self.adding.is_open() { self.adding.close() } else { self.adding.open(ui) }
            }
            if !kept.is_empty() {
                let mut names: Vec<String> = kept.iter().map(|one| one.name.clone()).collect();
                if now.is_none() {
                    names.push("Saved Steps".to_owned());
                }
                let picked = pick(ui, "Saved Steps", now.unwrap_or(kept.len()), &names, LIST);
                if let Some(one) = picked.and_then(|at| kept.get(at)) {
                    self.steps = one.steps.clone();
                    self.chosen = 0;
                    self.measure(cx);
                }
                drop = now.is_some() && icon_button(ui, "minus", "Remove these saved steps", true);
            }
            save = now.is_none() && self.naming.is_none() && button(ui, "Save Steps…");
        });
        if save {
            self.naming = Some(String::new());
        }
        if let Some(one) = now.filter(|_| drop).and_then(|at| kept.get(at)) {
            steps::keep(cx, &one.name, &[]);
        }
        if let Some(name) = &mut self.naming {
            let mut done = false;
            form::row(ui, "Save As", |ui| {
                typing(ui, "Name of the Steps", name, "Name", LONGEST_NAME, None, LIST);
                let there = kept.iter().any(|one| one.name == name.trim());
                done = button_if(ui, if there { "Replace" } else { "Save" }, !name.trim().is_empty());
            });
            if done {
                steps::keep(cx, name.trim(), &self.steps);
                self.naming = None;
            }
        }
        let choices: Vec<Choice> = if self.adding.is_open() { Kind::ALL.into_iter().map(Kind::choice).collect() } else { Vec::new() };
        if let Some(kind) = self.adding.within(ui, "Add a Step", &choices).and_then(|key| Kind::of_id(&key)) {
            self.add(cx, kind);
        }
    }

    /// Keeps the values for the next time.
    fn remember(&self) {
        USED.with_borrow_mut(|used| used.extend(self.steps.iter().map(|step| (step.kind, step.values.clone()))));
    }

    /// Puts the letters back, and what was selected in the open one.
    fn give_up(&mut self, cx: &Cx<'_>) {
        let Some(about) = self.about.take() else { return };
        cx.work(move |session, desk, stand| {
            if session.interaction().is_some()
                && let Err(e) = session.cancel()
            {
                return Some(plain(&e));
            }
            if let Front::Tab(id) = stand.front
                && let Some(tab) =
                    desk.tab_mut(id).filter(|tab| tab.open_letter().is_some_and(|open| about.letters.first().is_some_and(|name| name == open)))
            {
                tab.selection = about.selection;
            }
            None
        });
    }
}

impl About {
    fn of(cx: &Cx<'_>, letters: Vec<String>) -> Option<About> {
        let (doc, font, layer) = (cx.doc()?, cx.font()?, cx.layer()?.to_owned());
        let named = letters
            .first()
            .and_then(|name| font.glyph(name))
            .and_then(|glyph| glyph.layer(&layer))
            .and_then(|layer| layer.info.name.as_ref().map(ToString::to_string));
        let name = font.master(&layer).map(|master| master.name.to_string()).ok().or(named).unwrap_or_default();
        let open = cx.tab().filter(|tab| tab.open_letter().is_some());
        Some(About {
            doc: doc.id,
            letters,
            layer,
            name,
            master: cx.master().unwrap_or_default().to_owned(),
            masters: font.masters.iter().map(|master| master.id.to_string()).collect(),
            selection: open.map(|tab| tab.selection.clone()).unwrap_or_default(),
        })
    }

    /// The part of the open letter that is selected, as the engine's commands name it. `None` for the whole letter. `alike`: of the
    /// nodes only those that are a corner here or in a master that matches.
    fn part(&self, font: &Font, takes: Takes, alike: bool) -> Option<(&'static str, Value)> {
        let [letter] = &*self.letters else { return None };
        let glyph = font.glyph(letter)?;
        let layer = glyph.layer(&self.layer)?;
        let of = |path: usize| match layer.shapes.get(path) {
            Some(Shape::Path(path)) => path.nodes.len(),
            _ => 0,
        };
        match takes {
            Takes::Whole => None,
            Takes::Nodes => {
                let mut nodes = self.selection.points.clone();
                nodes.extend(self.selection.shapes.iter().flat_map(|path| (0..of(*path)).map(|node| (*path, node))));
                if nodes.is_empty() {
                    return None;
                }
                if alike {
                    let others = glyph.layers.iter().filter(|other| other.id != layer.id && other.is_source_layer());
                    let layers: Vec<&Layer> = [layer].into_iter().chain(others).collect();
                    let corners = corners_alike(&layers, true).into_iter().next().unwrap_or_default();
                    nodes.retain(|node| corners.contains(node));
                }
                Some(("points", json!(nodes)))
            }
            Takes::Paths => {
                let mut paths = self.selection.shapes.clone();
                paths.extend(self.selection.points.iter().map(|(path, _)| *path));
                paths.retain(|path| of(*path) > 0);
                (!paths.is_empty()).then(|| ("shapes", json!(paths)))
            }
        }
    }
}

/// The command that runs `steps` one after the other on the first `most` letters. `measured`: the stems are measured first where
/// Slanter goes by them. `all`: in every master.
fn change(steps: &[Step], measured: Option<bool>, about: &About, font: &Font, most: usize, all: bool) -> Value {
    let letters: Vec<&String> = about.letters.iter().take(most).collect();
    let one = std::slice::from_ref(&about.layer);
    let mut limited = false;
    let mut out = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        let (command, mut params) = step.kind.command(&step.values);
        if step.kind == Kind::Trace {
            // The engine traces one master at a time, and refuses one without a picture.
            let has = |layer: &&String| {
                let of = |name: &&String| font.glyph(name).and_then(|glyph| glyph.layer(layer)).is_some_and(|layer| layer.info.image.is_some());
                letters.iter().any(of)
            };
            let mut layers: Vec<&String> = if all { about.masters.iter().filter(has).collect() } else { Vec::new() };
            if layers.is_empty() {
                layers.push(&about.layer);
            }
            for layer in layers {
                let mut params = params.clone();
                params.extend([("glyphs".to_owned(), json!(letters)), ("layer".to_owned(), json!(layer))]);
                out.push(json!({"command": command, "params": params}));
            }
            continue;
        }
        // The places of nodes and paths count only before the first step.
        let alike = step.kind == Kind::RoundCorners && step.kind.flag(&step.values, COMPATIBLE);
        let part = about.part(font, step.kind.takes(), alike).filter(|_| at == 0);
        match (part, about.letters.first()) {
            (Some((key, places)), Some(letter)) => {
                limited = true;
                params.extend([("glyph".to_owned(), json!(letter)), ("layer".to_owned(), json!(about.layer)), (key.to_owned(), places)]);
            }
            _ => {
                let layers = if all && !limited { &*about.masters } else { one };
                params.extend([("glyphs".to_owned(), json!(letters)), ("layers".to_owned(), json!(layers))]);
            }
        }
        out.push(json!({"command": command, "params": params}));
    }
    if measured == Some(true) && steps.iter().any(|step| step.kind.flag(&step.values, "cursivy")) {
        let masters = if all { &*about.masters } else { std::slice::from_ref(&about.master) };
        let params = json!({"masters": masters, "fields": ["verticalStems", "horizontalStems"]});
        out.insert(0, json!({"command": "font.recalculateMeasurements", "params": params}));
    }
    let every = match (all, limited) {
        (false, _) => json!(false),
        (true, true) => json!(true),
        (true, false) => json!("listed"),
    };
    json!({"label": steps::name(steps), "steps": out, "everyMaster": every})
}

/// Runs the change on the font as it was before the window opened.
fn show(session: &mut Session, name: &str, change: &Value) -> Result<Value, EngineError> {
    if session.interaction().is_none() {
        session.begin(name)?;
    }
    session.preview("command.batch", change)
}

/// Why the engine refused a step, without the name of the command.
fn reason(words: &str) -> String {
    let own = words.split_once("`) failed: ").filter(|(start, _)| start.to_lowercase().starts_with("step ")).map_or(words, |(_, own)| own);
    let own = own.split_once(": ").filter(|(name, _)| name.contains('.') && !name.contains(' ')).map_or(own, |(_, own)| own);
    // The engine's word for the check box of Slanter.
    let own = own.replace("Cursivy", "Correct Curves and Stems").replace('`', "");
    let mut letters = own.chars();
    let mut sentence = letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect());
    if !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    sentence
}

impl Outcome {
    fn read(answer: &Value, before: &Font, now: &Font, letters: &[String], layer: &str) -> Outcome {
        let mut left: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut less: Vec<String> = Vec::new();
        for result in answer.get("results").and_then(Value::as_array).into_iter().flatten() {
            for entry in result.get("skipped").and_then(Value::as_array).into_iter().flatten() {
                let text = |key: &str| entry.get(key).and_then(Value::as_str);
                let (Some(glyph), Some(why)) = (text("glyph"), text("reason")) else { continue };
                let names = left.entry(why.to_owned()).or_default();
                if !names.iter().any(|name| name == glyph) {
                    names.push(glyph.to_owned());
                }
            }
            for entry in result.get("limited").and_then(Value::as_array).into_iter().flatten() {
                let Some(glyph) = entry.get("glyph").and_then(Value::as_str) else { continue };
                let none = entry.get("share").and_then(Value::as_f64) == Some(0.0);
                let names = if none { left.entry(TOO_MUCH.to_owned()).or_default() } else { &mut less };
                if !names.iter().any(|name| name == glyph) {
                    names.push(glyph.to_owned());
                }
            }
        }
        // The reason of the engine is the better one.
        if let Some(mut much) = left.remove(TOO_MUCH) {
            much.retain(|name| !left.values().any(|names| names.contains(name)));
            left.insert(TOO_MUCH.to_owned(), much);
        }
        let pairs = letters.iter().filter_map(|name| Some((name, before.glyph(name)?, now.glyph(name)?)));
        let changed: Vec<_> = pairs.filter(|(_, before, now)| !std::ptr::eq(*before, *now) && before != now).collect();
        // A letter can stay as it is in some masters only.
        let mut some: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (why, names) in &mut left {
            let (partly, whole) = std::mem::take(names).into_iter().partition(|name| changed.iter().any(|(changed, ..)| *changed == name));
            *names = whole;
            some.insert(why.clone(), partly);
        }
        let some = some.into_iter().filter(|(_, names): &(_, Vec<String>)| !names.is_empty()).collect();
        left.retain(|_, names| !names.is_empty());
        let apart = changed.iter().filter(|(_, before, now)| parted(before, now, layer)).map(|(name, ..)| (*name).clone()).collect();
        Outcome { refused: None, changes: Some(!changed.is_empty()), left: left.into_iter().collect(), some, less, apart }
    }

    /// What there is to say. `more`: ⌥ could still change the other masters too.
    fn sentences(&self, more: bool) -> Vec<String> {
        let mut said: Vec<String> = self.refused.iter().cloned().collect();
        said.extend(self.left.iter().map(|(why, names)| format!("Not changed: {} ({why}).", listed(names))));
        said.extend(self.some.iter().map(|(why, names)| format!("Not changed in every master: {} ({why}).", listed(names))));
        if !self.less.is_empty() {
            said.push(format!("Changed less than asked, so that no shape crosses itself or closes up: {}.", listed(&self.less)));
        }
        if said.is_empty() && self.changes == Some(false) {
            said.push("Nothing changes with these values.".to_owned());
        }
        if !self.apart.is_empty() {
            let names = listed(&self.apart);
            let (verb, end) = if self.apart.len() == 1 { ("no longer matches", "its") } else { ("no longer match", "their") };
            let how = if more { " With ⌥ all masters change." } else { "" };
            said.push(format!("{names} {verb} {end} other masters.{how}"));
        }
        said
    }
}

/// Whether the drawing `layer` of a glyph matched another master before and doesn't any more.
fn parted(before: &Glyph, now: &Glyph, layer: &str) -> bool {
    let masters = |glyph: &'_ Glyph| -> Vec<Layer> { glyph.layers.iter().filter(|layer| layer.id == layer.master).cloned().collect() };
    let (Some(old), Some(new)) = (before.layer(layer), now.layer(layer)) else { return false };
    let now = masters(now);
    let matched = |other: &&Layer| other.id != layer && compatible(old, other);
    masters(before).iter().filter(matched).any(|other| now.iter().find(|layer| layer.id == other.id).is_some_and(|other| !compatible(new, other)))
}

/// A field of a filter. `true` when its value changed.
fn field(ui: &mut Ui, kind: Kind, field: &Field, values: &mut Values, cursor: Option<Cursor>) -> bool {
    let used = (field.used)(kind, values);
    let name = if matches!(field.what, What::Check(_)) { "" } else { field.label };
    let entered = form::row(ui, name, |ui| match field.what {
        What::Number { least, most, unit, .. } => {
            let number = Num::new(field.label, kind.number(values, field.key)).enabled(used).unit(unit).cursor(cursor);
            number.live(ui, FIELD).map(|value| json!(value.clamp(least, most)))
        }
        What::Locked { least, most, lock } => {
            let open = values.contains_key(field.key);
            let number = Num::new(field.label, kind.number(values, field.key)).enabled(used && open);
            let entered = number.live(ui, FIELD).map(|value| json!(value.clamp(least, most)));
            let (icon, tip) = if open { ("lock-open", "Use the Same Number") } else { ("lock", "Use Its Own Number") };
            if icon_toggle(ui, icon, tip, !open) {
                values.insert(lock, json!(open));
                return Some(if open { Value::Null } else { json!(kind.number(values, field.key)) });
            }
            entered
        }
        What::Check(_) => ui.add_enabled_ui(used, |ui| check(ui, field.label, kind.flag(values, field.key))).inner.map(|on| json!(on)),
        What::Choice(words) => {
            let now = kind.word(values, field.key);
            let now = words.iter().position(|(word, _)| *word == now).unwrap_or(0);
            let labels: Vec<String> = words.iter().map(|(_, label)| (*label).to_owned()).collect();
            let picked = ui.add_enabled_ui(used, |ui| pick(ui, field.label, now, &labels, LIST)).inner;
            picked.and_then(|at| words.get(at)).map(|(word, _)| json!(word))
        }
    });
    match entered {
        Some(Value::Null) => values.remove(field.key).is_some(),
        Some(value) => values.insert(field.key, value.clone()) != Some(value),
        None => false,
    }
}

impl Part for FilterWindow {
    fn title(&mut self, cx: &Cx<'_>) -> Option<String> {
        match &*self.steps {
            [] => cx.stand.filter.and_then(Kind::of_row).map(|kind| kind.name().to_owned()),
            steps => Some(steps::name(steps).to_owned()),
        }
    }

    fn room(&self) -> Room {
        // Its three buttons stand in one row; it grows with the steps.
        Room::Size([480.0, 640.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if self.about.is_none() && self.begin(cx).is_none() {
            return;
        }
        if self.about.as_ref().is_none_or(|about| cx.doc().is_none_or(|doc| doc.id != about.doc)) {
            return;
        }
        self.all = ui.input(|input| input.modifiers.alt) && self.about.as_ref().is_some_and(|about| about.masters.len() > 1);
        let look = Look::of(ui);
        let mut stems = false;
        let (cursor, mut measured) = (self.cursor.clone(), self.measured);
        self.list(ui);
        let at = self.chosen;
        if let Some(step) = self.steps.get_mut(at).filter(|_| !self.adding.is_open()) {
            ui.push_id(("fields", at), |ui| {
                for (nth, one) in step.kind.fields().iter().enumerate() {
                    field(ui, step.kind, one, &mut step.values, Some(cursor.clone()).filter(|_| nth == 0));
                }
                if let Some(what) = step.kind.instead_of_fields() {
                    ui.label(RichText::new(what).size(size::WORDS));
                }
                if let Some(on) = measured.filter(|_| step.kind.flag(&step.values, "cursivy"))
                    && let Some(on) = form::row(ui, "", |ui| check(ui, "Take Stems from the Drawing", on))
                {
                    measured = Some(on);
                }
            });
        }
        self.measured = measured;
        ui.add_space(gap::S);
        self.more(ui, cx);
        ui.add_space(gap::S);
        let Some(about) = &self.about else { return };
        let said = self.shown.borrow().outcome.sentences(!self.all).join(" ");
        let bad = self.shown.borrow().outcome.refused.is_some();
        let first_takes_part = self.steps.first().is_some_and(|step| step.kind.takes() != Takes::Whole);
        // The fields keep their place when a sentence comes.
        let by_stems = self.steps.iter().any(|step| [Kind::RoundedFont, Kind::Slanter].contains(&step.kind));
        let room = egui::vec2(ui.available_width(), if by_stems { SAID + size::CONTROL + gap::S } else { SAID });
        ui.allocate_ui(room, |ui| {
            ui.set_min_size(room);
            let more = about.letters.len().saturating_sub(FOLLOWING);
            let more = if more > 0 {
                format!("The first {FOLLOWING} letters follow; the button changes all {}. ", about.letters.len())
            } else {
                String::new()
            };
            let whole = if self.steps.len() > 1 && !about.selection.is_empty() && first_takes_part {
                "The steps after the first change the whole letter. "
            } else {
                ""
            };
            ui.label(RichText::new(format!("{more}{whole}{said}")).size(size::SMALL).color(if bad { look.bad } else { look.warn }));
            if by_stems && bad {
                ui.add_space(gap::S);
                stems = button(ui, "Stem Widths…");
            }
        });
        if stems {
            cx.close("23.1.1");
            cx.open("22.1");
            return;
        }
        self.follow(cx);
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<String> {
        let about = self.about.as_ref()?;
        (button == CHANGE).then(|| match (self.all, about.masters.len()) {
            (true, _) => "Change All Masters".to_owned(),
            (false, 1) => "Change".to_owned(),
            (false, _) if about.name.chars().count() > LONGEST => "Change This Master".to_owned(),
            (false, _) => format!("Change {}", about.name),
        })
    }

    /// Esc closes the search for a step, or the field for the name of the steps, before the window.
    fn escape(&mut self) -> bool {
        let open = self.adding.is_open() || self.naming.is_some();
        self.adding.close();
        self.naming = None;
        open
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        match button {
            // Return adds the step that was found, and must not press the button.
            CHANGE => !self.adding.is_open() && self.shown.borrow().outcome.changes == Some(true),
            EXPORT => self.about.is_some() && self.steps.iter().all(|step| step.kind.at_export()) && self.shown.borrow().outcome.refused.is_none(),
            _ => true,
        }
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button == CHANGE {
            self.keep(cx);
            return true;
        }
        let letters = self.about.as_ref().map(|about| about.letters.clone()).unwrap_or_default();
        self.give_up(cx);
        if button == EXPORT {
            self.remember();
            let steps = self.steps.iter().map(|step| step.kind.command(&step.values));
            let steps = steps.map(|(command, params)| json!({"command": command, "params": params})).collect();
            at_export::open(cx, Handed { steps, letters });
        }
        true
    }

    fn closed(&mut self, cx: &Cx<'_>) {
        self.give_up(cx);
    }
}
