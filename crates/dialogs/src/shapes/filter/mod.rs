//! 23.1.1 Filter window: a filter of the menu with its fields. The letters in the window follow while one types; Cancel puts
//! them back, and the button keeps the change as one step of Undo. Several filters and commands of the menu Path can run in
//! one go.

mod kinds;
mod steps;
mod too;
mod trace;
mod weight;

pub use steps::from_settings;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glyphcraft_kit::controls::{button, button_if, check, icon_control, icon_toggle};
use glyphcraft_kit::engine::cmd::filter::corners_alike;
use glyphcraft_kit::engine::dialog::filters::first_values;
use glyphcraft_kit::engine::interp_cache::{InterpCache, SessionInterpExt as _};
use glyphcraft_kit::engine::model::{Font, Layer, LayerSide, Shape};
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::state::Drawing;
use glyphcraft_kit::{Cx, Front, Label, Part, Room, RowDef, RowState, Ui, Value, json, own, plain, size, told_as};
use glyphcraft_tools::Selection;
use glyphcraft_widgets::acting;
use glyphcraft_widgets::blocks::{AllMasters, Drawn, GlyphStrip, Sign, StepList, Tabs, dial, headline_quiet, line, ringed, step_choices};
use glyphcraft_widgets::fields::{Cursor, Num, typing};
use glyphcraft_widgets::form;
use glyphcraft_widgets::shape_menu::open as open_letters;
use serde_json::Map;

use super::at_export::{self, Handed};
use super::{has_letters, letters, listed};
use kinds::{ADD_THICK, ADD_THIN, COMPATIBLE, Dial, Field, Kind, STEM, TRACE_KEPT, Takes, Values, What};
use steps::Step;

/// How many letters follow while one types. The others change with the button.
const FOLLOWING: usize = 200;
/// The button of the list that keeps the change. It says the verb of the filter.
const CHANGE: &str = "Change Bold";
/// The longest name of saved steps.
const LONGEST_NAME: usize = 60;
/// See `FilterWindow::settling`.
const SETTLING: u8 = 3;

thread_local! {
    /// The values of each filter that were used last.
    static USED: RefCell<BTreeMap<Kind, Values>> = const { RefCell::new(BTreeMap::new()) };
    /// The filters that changed every master when they were used last.
    static ALL: RefCell<BTreeSet<Kind>> = const { RefCell::new(BTreeSet::new()) };
}

const NEEDS: &str = "Open a letter or select glyphs first";
/// Why a letter stays as it was when nothing of a change fits.
const TOO_MUCH: &str = "it has parts too thin or too close for this change";

macro_rules! rows {
    ($($row:literal),*) => {
        [RowDef::new("filter.rerun-last-filter", steps::rerun).when(steps::can_rerun).names(|_| steps::last()).needs("Use a filter on a letter first"),
        RowDef::new("filter.trace-image", |cx| open(cx, "filter.trace")).when(can_trace).needs("Open a letter with a picture first"),
        RowDef::new("filter.hatch", |cx| open(cx, "filter.hatch")).when(front).needs("Open a letter first; Hatch works in the drawing in front"),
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
    "filter.roughen"
];

fn open(cx: &Cx<'_>, row: &'static str) {
    cx.desk(move |_, stand| stand.filter = Some(row));
    cx.open("23.1.1");
}

/// A filter changes the letters selected, in the drawing worked on: the one in front, or the background. A mask is none.
fn state(cx: &Cx<'_>) -> RowState {
    if has_letters(cx) && !cx.in_mask() { RowState::ON } else { RowState::OFF }
}

/// Hatch copies the drawing to the background before it changes it.
fn front(cx: &Cx<'_>) -> RowState {
    if cx.in_background() { RowState::OFF } else { state(cx) }
}

/// The most letters looked through for a picture.
const LOOKED_AT: usize = 1000;

/// Only a letter with a picture can be traced: with one in the layer worked on, or behind the drawing.
fn can_trace(cx: &Cx<'_>) -> RowState {
    let layers = [cx.layer(), cx.master()];
    let has = |name: &String| {
        let Some(glyph) = cx.font().and_then(|font| font.glyph(name)) else { return false };
        layers.iter().flatten().filter_map(|id| glyph.layer(id)).any(|layer| glyph.picture_layer(layer).is_some())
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
    /// The background of the open letter is worked on.
    background: bool,
    /// The background that was open and holds the picture to trace.
    picture: Option<String>,
    /// What was selected in the open letter. It is taken away while the window is open, as its nodes change.
    selection: Selection,
}

/// The change that is shown.
#[derive(Default)]
struct Shown {
    /// The font as it was when the window opened.
    before: Option<Arc<Font>>,
    outcome: Outcome,
    /// The lowest numbers of Change Weight at which a letter still changes, and what else was set when they were looked for.
    floor: Option<(Besides, Weights)>,
}

/// What a change is made of beside the numbers of Change Weight.
type Besides = (bool, Vec<Step>);
/// The numbers of Change Weight: for the stems, and for the horizontal strokes when they have their own.
type Weights = [Option<f64>; 2];
/// How long the window looks for a lowest number.
const SEARCH: Duration = Duration::from_millis(1500);

/// What came of it.
#[derive(Default)]
struct Outcome {
    refused: Option<String>,
    /// The letters are other than before; `None` until a change was worked out.
    changes: Option<bool>,
    /// A letter has parts too thin or too close for any of the change.
    tight: bool,
    /// The letters that were left as they were, by the reason.
    left: Vec<(String, Vec<String>)>,
    /// The letters that changed only in other masters, by the reason.
    some: Vec<(String, Vec<String>)>,
    /// The letters that got only a part of the change.
    less: Vec<String>,
    /// The letters whose masters matched before.
    apart: Vec<String>,
    /// The letters that change without having been selected.
    too: Vec<Sign>,
}

#[derive(Default)]
pub struct FilterWindow {
    about: Option<About>,
    steps: Vec<Step>,
    /// The step whose fields are shown.
    chosen: usize,
    /// The name being typed for the steps.
    naming: Option<String>,
    /// The list that stands in the place of the fields, and the row in hand.
    listing: Option<(Listing, usize)>,
    /// The frames until a menu that closes has given the keys back to its button, which takes them from what it opened.
    settling: u8,
    /// Every master changes.
    all: bool,
    /// The strokes of the master in view, for Change Weight, and what was asked about them last.
    strokes: Rc<Cell<weight::Measured>>,
    wondered: Option<Value>,
    /// A stem width that was measured in the drawing.
    measured: Rc<Cell<Option<f64>>>,
    /// The window was left through its menu; it is about to close.
    left: bool,
    /// The change that was asked for last.
    asked: Option<Value>,
    shown: Rc<RefCell<Shown>>,
    /// Trace Image: the letter in view traced with the numbers of now.
    trial: trace::Trial,
    cursor: Cursor,
    /// The one of the field for the name, which the first field of a step doesn't ask for.
    name_cursor: Cursor,
}

/// The lists behind the three dots.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Listing {
    /// What there is to do with the steps, and the saved ones.
    More,
    /// The filters a step can be added from.
    Add,
}

/// What the list behind the three dots asks for.
#[derive(Clone)]
enum Asked {
    Add,
    Remove,
    Name,
    Run(Vec<Step>),
    Forget(String),
    Export,
}

impl FilterWindow {
    fn begin(&mut self, cx: &Cx<'_>) -> Option<()> {
        let kind = Kind::of_row(cx.stand.filter?)?;
        let mut about = About::of(cx, letters(cx))?;
        // The outline of a picture belongs into the letter, not into the background that holds the picture.
        if kind == Kind::Trace && cx.background_open() {
            about = about.in_front(cx);
            cx.change_tab(|tab| tab.open_drawing(Drawing::default()));
        }
        self.all = about.masters.len() > 1 && ALL.with_borrow(|all| all.contains(&kind));
        self.about = Some(about);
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
                // Change Weight opens with the numbers of now.
                if (kind != Kind::ChangeWeight || *key == "keep")
                    && *key != STEM
                    && (!["slant", COMPATIBLE].contains(key) || !values.contains_key(key))
                {
                    values.insert(key, value.clone());
                }
            }
        });
        self.chosen = self.steps.len();
        self.steps.push(Step { kind, values });
    }

    fn remove(&mut self, at: usize) {
        if at >= self.steps.len() || self.steps.len() < 2 {
            return;
        }
        self.steps.remove(at);
        if at < self.chosen || self.chosen >= self.steps.len() {
            self.chosen = self.chosen.saturating_sub(1);
        }
    }

    /// Adds the stems the font has no line for, with the widths in the drawings of all `masters` (a width of 0 would
    /// spoil the hints of the others), as a step of its own that Cancel leaves in the font.
    fn measure_stems(&mut self, cx: &Cx<'_>, masters: &[String]) {
        let Some(font) = cx.font() else { return };
        let mut steps = Vec::new();
        let mut fields = Vec::new();
        for (horizontal, name, way, field) in
            [(false, "Vertical", "vertical", "verticalStems"), (true, "Horizontal", "horizontal", "horizontalStems")]
        {
            if !font.stems.iter().any(|stem| stem.horizontal == horizontal) {
                let taken = |name: &str| font.stems.iter().any(|stem| stem.name == name);
                let params = if taken(name) { json!({"orientation": way}) } else { json!({"orientation": way, "name": name}) };
                steps.push(json!({"command": "font.stems.add", "params": params}));
                fields.push(field);
            }
        }
        steps.push(json!({"command": "font.recalculateMeasurements", "params": {"masters": masters, "fields": fields}}));
        self.asked = None;
        *self.shown.borrow_mut() = Shown::default();
        cx.work(move |session, _, _| {
            let ended = if session.interaction().is_some() { session.cancel() } else { Ok(()) };
            let change = json!({"label": "Stem Widths", "steps": steps});
            ended.and_then(|()| session.execute("command.batch", &change)).err().map(|e| reason(&plain(&e)))
        });
    }

    /// The command for the first `most` letters.
    fn change(&self, about: &About, font: &Font, most: usize) -> Value {
        change(&self.steps, about, font, most, self.all)
    }

    fn name(&self) -> &'static str {
        steps::name(&self.steps)
    }

    /// Trace Image alone: its outline lies over the scan, and the font stays as it is until the button.
    fn traces_alone(&self) -> bool {
        matches!(self.steps.as_slice(), [one] if one.kind == Kind::Trace)
    }

    /// Traces the letter in view. `false` while that goes on, or when there is no more to show.
    fn traced(&mut self, ui: &Ui, cx: &Cx<'_>) -> bool {
        let (Some(about), Some(doc)) = (&self.about, cx.doc()) else { return false };
        let alone = self.traces_alone();
        if alone && self.asked.take().is_some() {
            // The steps that were taken out are still in the font.
            *self.shown.borrow_mut() = Shown::default();
            cx.work(|session, _, _| if session.interaction().is_some() { session.cancel().err().map(|e| plain(&e)) } else { None });
            ui.ctx().request_repaint();
            return false;
        }
        let trace = self.steps.get(self.chosen).filter(|step| step.kind == Kind::Trace);
        let Some(step) = trace.or_else(|| self.steps.iter().find(|step| step.kind == Kind::Trace)) else {
            self.trial.lay(cx, doc.id, false);
            return true;
        };
        let before = self.shown.borrow().before.clone();
        // While steps are tried in the font it has another revision at each key.
        let (font, revision) = before.map_or_else(|| (Arc::clone(&doc.font), doc.revision), |before| (before, 0));
        self.trial.follow(ui, cx, about, (&font, revision), &step.values);
        self.trial.lay(cx, doc.id, alone);
        !alone && self.trial.is_settled()
    }

    /// Shows the change in the font, without keeping it.
    fn follow(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if !self.traced(ui, cx) {
            return;
        }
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
        let selected = about.letters.clone();
        let besides = self.besides();
        let now = self.strokes.get().now;
        let weights = self.steps.iter().find(|step| step.kind == Kind::ChangeWeight).map(|step| {
            let add = weight::adds(&step.values, self.all);
            let weights = weight::keys(add).map(|key| step.values.get(key).and_then(Value::as_f64));
            // The numbers that change nothing.
            let same = if add { [0.0, 0.0] } else { now.map_or([0.0, 0.0], |(thick, thin)| [thick, thin]) };
            (weights, same)
        });
        cx.work(move |session, _, _| {
            let read = |session: &mut Session, weights: Option<Weights>| {
                let change = weights.map_or_else(|| change.clone(), |weights| with_weights(&change, weights));
                let answer = show(session, name, &change)?;
                Outcome::read(&answer, &before, session, (&letters, &selected), &layer)
            };
            let outcome = match read(session, None) {
                Ok(outcome) => match weights.filter(|(weights, same)| lighter(*weights, *same) && outcome.lacks_room()) {
                    Some((weights, same)) => lowest(weights, same, |weights| read(session, Some(weights))).and_then(|floors| {
                        let stop = |weight: Option<f64>, floor: Option<f64>| weight.map(|weight| floor.map_or(weight, |floor| weight.max(floor)));
                        let stopped = [stop(weights[0], floors[0]), stop(weights[1], floors[1])];
                        if floors.iter().any(Option::is_some) {
                            shown.borrow_mut().floor = Some((besides, floors));
                        }
                        read(session, Some(stopped))
                    }),
                    None => Ok(outcome),
                },
                // The letters show no change, instead of the one before.
                Err(e) => session.cancel().and_then(|()| session.begin(name)).and(Err(e)),
            };
            shown.borrow_mut().outcome = outcome.unwrap_or_else(|e| Outcome { refused: Some(reason(&plain(&e))), ..Outcome::default() });
            None
        });
    }

    /// Keeps the change, for all letters, as one step of Undo.
    fn keep(&mut self, cx: &Cx<'_>) {
        if self.traces_alone() {
            let (Some(about), Some(doc)) = (&self.about, cx.doc()) else { return };
            self.trial.lay(cx, doc.id, false);
            self.remember();
            let change = self.change(about, &doc.font, usize::MAX);
            trace::go(cx, self.steps.clone(), change, about, Arc::clone(&doc.font));
            return;
        }
        let (Some(about), Some(before)) = (&self.about, self.shown.borrow().before.clone()) else { return };
        let (change, name) = (self.change(about, &before, usize::MAX), self.name());
        let (letters, layer) = (about.letters.clone(), about.layer.clone());
        let again = letters.len() > FOLLOWING || self.asked.as_ref() != Some(&change);
        self.remember();
        let (shown, ran) = (Rc::clone(&self.shown), self.steps.clone());
        cx.work(move |session, _, _| {
            if again {
                let outcome = show(session, name, &change).and_then(|answer| Outcome::read(&answer, &before, session, (&letters, &letters), &layer));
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
            // What the commit checked can have ended in something else than what was shown.
            if let Some(answer) = session.committed().cloned()
                && let Ok(outcome) = Outcome::read(&answer, &before, session, (&letters, &letters), &layer)
            {
                shown.borrow_mut().outcome = outcome;
            }
            steps::ran(session, &ran);
            let words = shown.borrow().outcome.sentences().join("\n");
            (!words.is_empty()).then_some(words)
        });
    }

    /// The rows behind the three dots, and where the saved steps begin among them.
    fn more(&self) -> (Vec<(Label<'static>, Asked)>, usize) {
        let kept = steps::kept();
        let now = kept.iter().find(|one| one.steps == self.steps).map(|one| one.name.clone());
        let exports = self.steps.iter().all(|step| step.kind.at_export()) && self.shown.borrow().outcome.refused.is_none();
        let mut rows = Vec::new();
        let mut row = |name: &'static str, asked: Asked| rows.push((Label::from(name), asked));
        if self.steps.len() < steps::MOST {
            row("Add Step…", Asked::Add);
        }
        if self.steps.len() > 1 {
            row("Remove Step", Asked::Remove);
        }
        match now {
            None => row("Save Steps…", Asked::Name),
            Some(name) => row("Remove Saved Steps", Asked::Forget(name)),
        }
        if exports {
            row("Use at Export…", Asked::Export);
        }
        let split = rows.len();
        rows.extend(kept.into_iter().map(|one| (own(one.name), Asked::Run(one.steps))));
        (rows, split)
    }

    /// The list behind the three dots, while it is open.
    fn listed_rows(&mut self, ui: &mut Ui, cx: &Cx<'_>) -> bool {
        let Some((listing, mut chosen)) = self.listing else { return false };
        let take = self.settling == 0;
        match listing {
            Listing::Add => {
                let names: Vec<&str> = Kind::ALL.into_iter().map(Kind::name).collect();
                let taken = step_choices(ui, "Add Step", &names, &mut chosen, 0, take).and_then(|at| Kind::ALL.get(at).copied());
                self.listing = Some((listing, chosen));
                if let Some(kind) = taken {
                    self.listing = None;
                    self.add(cx, kind);
                    ui.ctx().request_repaint();
                }
            }
            Listing::More => {
                let (rows, split) = self.more();
                let names: Vec<Label<'_>> = rows.iter().map(|(name, _)| Label::from(name)).collect();
                let taken = step_choices(ui, "More", &names, &mut chosen, split, take).and_then(|at| rows.get(at));
                self.listing = Some((listing, chosen));
                if let Some((_, asked)) = taken {
                    self.listing = None;
                    self.asked(asked.clone(), cx);
                    ui.ctx().request_repaint();
                }
            }
        }
        true
    }

    /// The steps, when there are several. The fields of the chosen one stand below.
    fn list(&mut self, ui: &mut Ui) {
        if self.steps.len() < 2 {
            return;
        }
        let rows: Vec<(&str, String)> = self.steps.iter().map(|step| (step.kind.name(), step.kind.summary(&step.values))).collect();
        let done = StepList::new("Steps", &rows, self.chosen).show(ui);
        if let Some(at) = done.chosen {
            self.chosen = at;
        }
        if let Some((from, to)) = done.moved
            && from < self.steps.len()
        {
            let step = self.steps.remove(from);
            let to = to.min(self.steps.len());
            self.steps.insert(to, step);
            self.chosen = to;
        }
        if let Some(at) = done.removed {
            self.remove(at);
        }
        line(ui);
    }

    /// The name the steps are to be kept under.
    fn naming(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(name) = &mut self.naming else { return };
        let cursor = Some(&self.name_cursor).filter(|_| self.settling == 0);
        let there = steps::kept().iter().any(|one| one.name == name.trim());
        let mut done = false;
        form::row(ui, "Name", |ui| {
            typing(ui, "Name of the Steps", name, "", LONGEST_NAME, cursor, 2.0 * size::FIELD);
            done = button_if(ui, if there { "Replace" } else { "Save" }, !name.trim().is_empty());
        });
        done |= ui.input(|input| input.key_pressed(egui::Key::Enter)) && !name.trim().is_empty();
        if done {
            steps::keep(cx, name.trim(), &self.steps);
            self.naming = None;
        }
    }

    fn asked(&mut self, what: Asked, cx: &Cx<'_>) {
        match what {
            Asked::Add => {
                self.naming = None;
                self.listing = Some((Listing::Add, 0));
                self.settling = SETTLING;
            }
            Asked::Remove => self.remove(self.chosen),
            Asked::Name => {
                self.naming = Some(String::new());
                self.name_cursor = Cursor::default();
                self.settling = SETTLING;
            }
            Asked::Run(steps) => {
                self.steps = steps;
                self.chosen = 0;
            }
            Asked::Forget(name) => steps::keep(cx, &name, &[]),
            Asked::Export => {
                let Some(letters) = self.about.as_ref().map(|about| about.letters.clone()) else { return };
                self.give_up(cx);
                self.remember();
                let name = steps::name(&self.steps);
                let value = match self.steps.as_slice() {
                    [one] => one.kind.fields().iter().find(|field| matches!(field.what, What::Number { .. }) && (field.shown)(one.kind, &one.values)),
                    _ => None,
                }
                .and_then(|field| self.steps.first().map(|one| format!("{}", one.kind.number(&one.values, field.key))))
                .unwrap_or_default();
                let steps = self.steps.iter().map(|step| step.kind.command(&step.values));
                let steps = steps.map(|(command, params)| json!({"command": command, "params": params})).collect();
                at_export::open(cx, Handed { steps, letters, name, value });
                self.left = true;
                cx.close("23.1.1");
            }
        }
    }

    /// Keeps the values for the next time.
    fn remember(&self) {
        let kept = |step: &Step| {
            let mut values = step.values.clone();
            values.retain(|key, _| step.kind != Kind::Trace || TRACE_KEPT.contains(key));
            (step.kind, values)
        };
        USED.with_borrow_mut(|used| used.extend(self.steps.iter().map(kept)));
        // Where there is one master, nothing was chosen.
        if self.about.as_ref().is_some_and(|about| about.masters.len() > 1) {
            ALL.with_borrow_mut(|all| {
                for step in &self.steps {
                    if self.all {
                        all.insert(step.kind);
                    } else {
                        all.remove(&step.kind);
                    }
                }
            });
        }
    }

    fn besides(&self) -> Besides {
        let mut steps = self.steps.clone();
        for step in steps.iter_mut().filter(|step| step.kind == Kind::ChangeWeight) {
            let [thick, thin] = weight::keys(weight::adds(&step.values, self.all));
            step.values.remove(thick);
            if let Some(thin) = step.values.get_mut(thin) {
                *thin = Value::Null;
            }
        }
        (self.all, steps)
    }

    /// Asks how thick the strokes are, when the answer may be another one than the last.
    fn wonder(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let (Some(about), Some(step)) = (&self.about, self.steps.get(self.chosen).filter(|step| step.kind == Kind::ChangeWeight)) else { return };
        let question = weight::question(&step.values, self.all, &about.master, about.letters.first().map(String::as_str));
        if self.wondered.as_ref() == Some(&question) {
            return;
        }
        self.wondered = Some(question.clone());
        let strokes = Rc::clone(&self.strokes);
        cx.work(move |session, _, _| match session.execute("filter.strokeThickness", &question) {
            Ok(answer) => {
                strokes.set(weight::Measured::read(&answer));
                None
            }
            Err(e) => Some(reason(&plain(&e))),
        });
        ui.ctx().request_repaint();
    }

    /// Measures the stem in the drawing, for a master that has none written down.
    fn measure(&self, cx: &Cx<'_>) {
        let Some(about) = &self.about else { return };
        let targets = Map::from_iter([("glyphs".to_owned(), json!(about.letters)), ("layers".to_owned(), json!([about.layer]))]);
        let measured = Rc::clone(&self.measured);
        let (master, all) = (about.master.clone(), self.all);
        cx.work(move |session, _, _| {
            // This master alone has its own width. For all of them the widest rounds the same endings in each.
            let own = if all { None } else { stem_of(session, &master) };
            let stem = own.or_else(|| {
                let mut values = Map::from_iter([(STEM.to_owned(), json!(0.0))]);
                first_values(session, "filter.roundedFont", &Map::new(), &targets, &mut values);
                values.get(STEM).and_then(Value::as_f64).filter(|stem| *stem > 0.0)
            });
            measured.set(stem);
            stem.is_none().then(|| "No stem to measure.".to_owned())
        });
    }

    /// Puts the letters back, and what was selected in the open one.
    fn give_up(&mut self, cx: &Cx<'_>) {
        let Some(about) = self.about.take() else { return };
        self.trial.rest();
        self.trial.lay(cx, about.doc, false);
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
        let name = font.master(&layer).map(|master| master.name.to_string()).ok().or(named.filter(|name| !name.trim().is_empty()));
        // A color drawing without a name of its own is called as its row in Layers is.
        let name = name.unwrap_or_else(|| "Color".to_owned());
        let open = cx.tab().filter(|tab| tab.open_letter().is_some());
        Some(About {
            doc: doc.id,
            letters,
            layer,
            name,
            master: cx.master().unwrap_or_default().to_owned(),
            masters: font.masters.iter().map(|master| master.id.to_string()).collect(),
            background: cx.in_background(),
            picture: None,
            selection: open.map(|tab| tab.selection.clone()).unwrap_or_default(),
        })
    }

    /// The same for the drawing in front of the background that is open.
    fn in_front(self, cx: &Cx<'_>) -> About {
        let name = cx.font().and_then(|font| font.master(&self.master).ok()).map_or(self.name, |master| master.name.to_string());
        let picture = Some(self.layer).filter(|layer| !self.background && *layer != self.master);
        About { layer: self.master.clone(), name, background: false, picture, selection: Selection::new(), ..self }
    }

    /// The part of the open letter that is selected, as the engine's commands name it. `None` for the whole letter. `alike`: of the
    /// nodes only those that are a corner here or in a master that matches.
    fn part(&self, font: &Font, takes: Takes, alike: bool) -> Option<(&'static str, Value)> {
        let [letter] = &*self.letters else { return None };
        let glyph = font.glyph(letter)?;
        let layer = glyph.layer(&self.layer)?;
        let side = if self.background { LayerSide::Background } else { LayerSide::Foreground };
        let shapes = layer.parts(side).shapes;
        let of = |path: usize| match shapes.get(path) {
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
                if alike && !self.background {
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

/// The command that runs `steps` one after the other on the first `most` letters. `all`: in every master.
fn change(steps: &[Step], about: &About, font: &Font, most: usize, all: bool) -> Value {
    let letters: Vec<&String> = about.letters.iter().take(most).collect();
    let one = std::slice::from_ref(&about.layer);
    let mut limited = false;
    let mut out = Vec::new();
    // In a background each step would have to be told so; the two sides are exchanged around the steps instead. Each master
    // is named then, and a selection counts only for the one that is seen.
    let background = about.background;
    let changed: &[String] = if background && all { &about.masters } else { one };
    for (at, step) in steps.iter().enumerate() {
        let (command, mut params) = step.kind.command(&step.values);
        if step.kind == Kind::Trace {
            // The engine traces one master at a time, and refuses one without a picture.
            let has = |layer: &&String| {
                let of = |name: &&String| {
                    font.glyph(name).is_some_and(|glyph| glyph.layer(layer).is_some_and(|layer| glyph.picture_layer(layer).is_some()))
                };
                letters.iter().any(of)
            };
            let mut layers: Vec<&String> = if all { about.masters.iter().filter(has).collect() } else { Vec::new() };
            if layers.is_empty() {
                layers.push(&about.layer);
            }
            for layer in layers {
                let mut params = params.clone();
                params.extend([("glyphs".to_owned(), json!(letters)), ("layer".to_owned(), json!(layer))]);
                if let Some(picture) = about.picture.as_ref().filter(|_| *layer == about.layer) {
                    params.insert("picture".to_owned(), json!(picture));
                }
                out.push(json!({"command": command, "params": params}));
            }
            continue;
        }
        // The places of nodes and paths count only before the first step.
        let alike = step.kind == Kind::RoundCorners && step.kind.flag(&step.values, COMPATIBLE);
        // Hatch writes to the background itself.
        if background && step.kind == Kind::Hatch {
            continue;
        }
        let part = about.part(font, step.kind.takes(), alike).filter(|_| at == 0 && !(background && all));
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
    // Slanter goes by the stems of each master; those that are missing are measured in the drawing first.
    let cursivy = steps.iter().any(|step| step.kind == Kind::Slanter && step.kind.flag(&step.values, "cursivy"));
    if cursivy {
        let masters = if all { &*about.masters } else { std::slice::from_ref(&about.master) };
        for (horizontal, field) in [(false, "verticalStems"), (true, "horizontalStems")] {
            if !font.stems.iter().any(|stem| stem.horizontal == horizontal) {
                continue;
            }
            let lacks = |id: &&String| font.master(id).is_ok_and(|master| font.first_stem(master, horizontal).is_none());
            let lacking: Vec<&String> = masters.iter().filter(lacks).collect();
            if !lacking.is_empty() {
                out.insert(0, json!({"command": "font.recalculateMeasurements", "params": {"masters": lacking, "fields": [field]}}));
            }
        }
    }
    if background {
        let swap =
            |widths: Vec<Value>| json!({"command": "path.swapWithBackground", "params": {"glyphs": letters, "layers": changed, "widths": widths}});
        // The advance is that of the drawing in front, and stays.
        let widths = letters.iter().filter_map(|name| Some((name, font.glyph(name)?))).flat_map(|(name, glyph)| {
            changed.iter().filter_map(|id| Some(json!({"glyph": name, "layer": id, "width": glyph.layer(id)?.width}))).collect::<Vec<_>>()
        });
        let widths = widths.collect();
        out.insert(0, swap(Vec::new()));
        out.push(swap(widths));
    }
    let every = match (all && !background, limited) {
        (false, _) => json!(false),
        (true, true) => json!(true),
        (true, false) => json!("listed"),
    };
    json!({"label": steps::name(steps), "steps": out, "everyMaster": every})
}

/// The vertical stem measured in the drawing of one master, on a copy of the font.
fn stem_of(session: &Session, master: &str) -> Option<f64> {
    let mut copy = Session::from(session.detached().ok()?.session());
    copy.execute("font.recalculateMeasurements", &json!({"masters": [master], "fields": ["verticalStems"]})).ok()?;
    let font = copy.font().ok()?;
    font.first_stem(font.master(master).ok()?, false)
}

/// Runs the change on the font as it was before the window opened.
fn show(session: &mut Session, name: &str, change: &Value) -> Result<Value, EngineError> {
    if session.interaction().is_none() {
        session.begin(name)?;
    }
    session.preview("command.batch", change)
}

/// `change` with other numbers for Change Weight.
fn with_weights(change: &Value, weights: Weights) -> Value {
    let mut change = change.clone();
    for step in change.get_mut("steps").and_then(Value::as_array_mut).into_iter().flatten() {
        if step.get("command").and_then(Value::as_str) == Some("filter.changeWeight")
            && let Some(params) = step.get_mut("params").and_then(Value::as_object_mut)
        {
            let keys = weight::keys(params.contains_key(ADD_THICK) || params.contains_key(ADD_THIN));
            for (key, weight) in keys.into_iter().zip(weights) {
                params.extend(weight.map(|weight| (key.to_owned(), json!(weight))));
            }
        }
    }
    change
}

/// Whether a number asks for thinner strokes than the one that changes nothing.
fn lighter(weights: Weights, same: [f64; 2]) -> bool {
    weights.into_iter().zip(same).any(|(weight, same)| weight.is_some_and(|weight| weight < same))
}

/// The lowest whole number above each of `weights`, where that is too low, at which a letter changes. `same` are the numbers
/// that change nothing. Each is looked for with the other one there, so that it is that of its own strokes. `None` for one that
/// isn't too low, has no such number or takes too long.
fn lowest(weights: Weights, same: [f64; 2], mut read: impl FnMut(Weights) -> Result<Outcome, EngineError>) -> Result<Weights, EngineError> {
    let mut floors = [None, None];
    for (at, floor) in floors.iter_mut().enumerate() {
        let (Some(weight), Some(unchanged)) = (weights.get(at).copied().flatten(), same.get(at).copied()) else { continue };
        if weight >= unchanged {
            continue;
        }
        let own = |weight: f64| if at == 0 { [Some(weight), weights[1].map(|_| same[1])] } else { [Some(same[0]), Some(weight)] };
        if weights[1].is_some() && !read(own(weight))?.lacks_room() {
            continue;
        }
        let (since, mut low, mut high) = (Instant::now(), weight.floor(), unchanged);
        while high - low > 1.0 && since.elapsed() < SEARCH {
            let middle = f64::midpoint(low, high).floor();
            if read(own(middle))?.changes == Some(true) {
                high = middle;
            } else {
                low = middle;
            }
        }
        *floor = Some(high).filter(|_| high < unchanged && high - low <= 1.0);
    }
    Ok(floors)
}

/// Why the engine refused a step, without the name of the command.
fn reason(words: &str) -> String {
    let own = words.split_once("`) failed: ").filter(|(start, _)| start.to_lowercase().starts_with("step ")).map_or(words, |(_, own)| own);
    let own = own.split_once(": ").filter(|(name, _)| name.contains('.') && !name.contains(' ')).map_or(own, |(_, own)| own);
    // The engine's word for the check box of Slanter.
    let own = own.replace("Cursivy", "Keep stems").replace('`', "");
    let mut letters = own.chars();
    let mut sentence = letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect());
    if !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    sentence
}

impl Outcome {
    /// What came of the change of `letters` that `session` shows. More of them can be `selected`.
    fn read(
        answer: &Value,
        before: &Arc<Font>,
        session: &mut Session,
        (letters, selected): (&[String], &[String]),
        layer: &str,
    ) -> Result<Outcome, EngineError> {
        // A layer that a check left out of the preview would settle is not known to stay as it is.
        let text = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let open = session.is_unchecked().then(|| answer.get("skipped").and_then(Value::as_array)).flatten();
        let open: BTreeSet<String> =
            open.into_iter().flatten().filter(|entry| text(entry, "why") == "unsure").map(|entry| text(entry, "glyph")).collect();
        let now = Arc::clone(&session.doc()?.font);
        let now = &*now;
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
        let tight = left.contains_key(TOO_MUCH);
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
        // A letter made of components follows the letters it is made of; the window says so for the open one.
        for names in left.values_mut() {
            names.retain(|name| now.glyph(name).and_then(|glyph| glyph.layer(layer)).is_none_or(|layer| parts_of(layer).is_empty()));
        }
        left.retain(|_, names| !names.is_empty());
        // As the app counts them: the masters matched before and don't any more.
        let mut old = InterpCache::default();
        let mut parted = |name: &str| session.glyph_compat(name).is_some_and(|now| !now.ok) && old.compat(before, 0, name).is_ok_and(|was| was.ok);
        let apart = changed.iter().map(|(name, ..)| *name).filter(|name| !open.contains(*name) && parted(name)).cloned().collect();
        let too = too::too(before, now, selected);
        let changes = Some(!changed.is_empty() || !too.is_empty());
        Ok(Outcome { refused: None, changes, tight, left: left.into_iter().collect(), some, less, apart, too })
    }

    /// Whether nothing changes because the letters have no room for it.
    fn lacks_room(&self) -> bool {
        self.changes == Some(false) && self.tight
    }

    /// What there is to say, in English. Each sentence is shown as a line of its own: a message is looked up by its lines.
    fn sentences(&self) -> Vec<String> {
        let mut said: Vec<String> = self.refused.iter().cloned().collect();
        for (why, names) in &self.left {
            let names = listed(names);
            let message = format!("Not changed: {names} ({why}).");
            said.push(message);
        }
        for (why, names) in &self.some {
            let names = listed(names);
            said.push(format!("Not changed in every master: {names} ({why})."));
        }
        if !self.less.is_empty() {
            let names = listed(&self.less);
            said.push(format!("Changed less than asked, so that no shape crosses itself or closes up: {names}."));
        }
        if !self.apart.is_empty() {
            let names = listed(&self.apart);
            said.push(match self.apart.len() {
                1 => format!("{names} no longer matches its other masters."),
                _ => format!("{names} no longer match their other masters."),
            });
        }
        said
    }
}

/// The letters a drawing is made of, when it holds components and no path of its own.
fn parts_of(layer: &Layer) -> Vec<String> {
    let mut parts = Vec::new();
    for shape in layer.shapes.iter() {
        match shape {
            Shape::Path(_) => return Vec::new(),
            Shape::Component(part) => parts.push(part.glyph.to_string()),
            _ => {}
        }
    }
    parts
}

/// `A and acute`.
fn listed_parts(parts: &[String]) -> String {
    match parts.split_last() {
        Some((last, before)) if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        _ => parts.join(""),
    }
}

/// The icon a number without a unit is dragged by.
const ACROSS: &str = "arrows-across";
const UPRIGHT: &str = "arrows-down";

/// The row of a field. `stem` is the first upright stem of the master.
/// `true` when the stem is to be measured.
fn field(ui: &mut Ui, kind: Kind, field: &Field, values: &mut Values, stem: Option<f64>, cursor: Option<Cursor>) -> bool {
    let used = (field.used)(kind, values);
    let name = if matches!(field.what, What::Check(_)) { "" } else { field.label };
    let mut measure = false;
    let sign = match field.key {
        "vertical" => UPRIGHT,
        _ => ACROSS,
    };
    let entered = form::row(ui, name, |ui| match field.what {
        What::Number { least, most, unit, signed, dial: turned, .. } => {
            let (least, most) = kind.limits(field.key, values, stem, (least, most));
            // A number from before the range was narrowed stops at the limit too, and shows it.
            let typed = kind.number(values, field.key);
            let value = typed.clamp(least, most);
            let number = Num::new(field.label, value).enabled(used).between(least, most).cursor(cursor);
            let number = if unit.is_empty() { number.icon(sign) } else { number.unit(unit).by_unit() };
            let number = if signed { number.signed() } else { number };
            let entered = number.live(ui, size::FIELD).map(|value| json!(value.clamp(least, most)));
            let entered = entered.or_else(|| (value != typed).then(|| json!(value)));
            match turned {
                Some(Dial::Turn) => dial(ui, value),
                Some(Dial::Lean) => dial(ui, 90.0 - value),
                None => {}
            }
            entered.map(|value| (field.key, value))
        }
        What::Locked { least, most, lock, signed, .. } => {
            let open = values.contains_key(field.key);
            let typed = kind.number(values, field.key);
            let (least, most) = kind.limits(field.key, values, stem, (least, most));
            let value = typed.clamp(least, most);
            let number = Num::new(field.label, value).enabled(used && open).icon(sign).between(least, most);
            let number = if signed { number.signed() } else { number };
            let entered = number.live(ui, size::FIELD).map(|value| json!(value.clamp(least, most)));
            let entered = entered.or_else(|| (open && value != typed).then(|| json!(value)));
            let (icon, tip) = if open { ("link-broken", "Use the Same Number") } else { ("link", "Use Its Own Number") };
            if icon_toggle(ui, icon, tip, !open) {
                values.insert(lock, json!(open));
                return Some((field.key, if open { Value::Null } else { json!(typed) }));
            }
            entered.map(|value| (field.key, value))
        }
        What::Pair { least, most, second, names, signs, between, .. } => {
            let mut entered = None;
            for ((key, name), (sign, cursor)) in [field.key, second].into_iter().zip(names).zip(signs.into_iter().zip([cursor, None])) {
                if key == second && !between.is_empty() {
                    headline_quiet(ui, own(between));
                }
                let number = Num::new(name, kind.number(values, key)).enabled(used).between(least, most).cursor(cursor);
                let number = if sign.is_empty() { number.icon(ACROSS) } else { number.sign(sign) };
                if let Some(value) = number.live(ui, size::FIELD) {
                    entered = Some((key, json!(value.clamp(least, most))));
                }
            }
            entered
        }
        What::Check(_) => ui.add_enabled_ui(used, |ui| check(ui, field.label, kind.flag(values, field.key))).inner.map(|on| (field.key, json!(on))),
        What::Choice(words) => {
            let now = kind.word(values, field.key);
            let now = words.iter().position(|(word, ..)| *word == now).unwrap_or(0);
            let labels: Vec<&str> = words.iter().map(|(_, label, _)| *label).collect();
            let icons: Vec<&str> = words.iter().map(|(.., icon)| *icon).collect();
            let tabs = Tabs::new(field.label, &labels, now).fitted();
            let tabs = if icons.iter().all(|icon| !icon.is_empty()) { tabs.icons(&icons) } else { tabs };
            tabs.show(ui).and_then(|at| words.get(at)).map(|(word, ..)| (field.key, json!(word)))
        }
        What::Switch(sides) => {
            let labels = [sides[0].0, sides[1].0];
            let icons = [sides[0].1, sides[1].1];
            let tabs = Tabs::new(field.label, &labels, usize::from(kind.flag(values, field.key))).fitted();
            let tabs = if icons.iter().all(|icon| !icon.is_empty()) { tabs.icons(&icons) } else { tabs };
            tabs.show(ui).map(|at| (field.key, json!(at == 1)))
        }
        What::Stem => {
            let value = values.get(field.key).and_then(Value::as_f64).or(stem);
            let typed = ringed(ui, value.is_none(), |ui| {
                Num::maybe(field.label, value).icon(ACROSS).between(1.0, f64::MAX).cursor(cursor).live(ui, size::FIELD)
            });
            measure = value.is_none() && button(ui, "Measure");
            typed.map(|value| (field.key, if value > 0.0 { json!(value) } else { Value::Null }))
        }
    });
    match entered {
        Some((key, Value::Null)) => {
            values.remove(key);
        }
        Some((key, value)) => {
            values.insert(key, value);
        }
        None => {}
    }
    measure
}

impl Part for FilterWindow {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        match &*self.steps {
            [] => cx.stand.filter.and_then(Kind::of_row).map(|kind| Label::from(kind.name())),
            [one] => Some(Label::from(one.kind.name())),
            _ => Some(Label::from("Filter")),
        }
    }

    fn room(&self) -> Room {
        // As high as its content, and higher when steps are added: the frame grows a window of this kind.
        Room::Size([352.0, size::FILTER_TALL])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if self.left || (self.about.is_none() && self.begin(cx).is_none()) {
            return;
        }
        if self.about.as_ref().is_none_or(|about| cx.doc().is_none_or(|doc| doc.id != about.doc)) {
            return;
        }
        if let Some(stem) = self.measured.take()
            && let Some(step) = self.steps.get_mut(self.chosen).filter(|step| step.kind == Kind::RoundedFont)
        {
            step.values.insert(STEM, json!(stem));
        }
        if self.settling > 0 {
            self.settling -= 1;
            ui.ctx().request_repaint();
        }
        self.list(ui);
        if self.listed_rows(ui, cx) {
            self.follow(ui, cx);
            return;
        }
        let (alone, before) = (self.traces_alone(), self.shown.borrow().before.clone());
        let Some(about) = &self.about else { return };
        let stem = cx.font().and_then(|font| font.first_stem(font.master(&about.master).ok()?, false));
        let (strokes, all_masters) = (self.strokes.get(), self.all);
        let cursor = self.cursor.clone();
        let (at, mut measure, mut lacking) = (self.chosen, false, false);
        let besides = self.besides();
        let floor = self.shown.borrow().floor.as_ref().filter(|(set, _)| *set == besides).map(|(_, floors)| *floors).unwrap_or_default();
        let top = ui.cursor().top();
        if let Some(step) = self.steps.get_mut(at) {
            ui.push_id(("fields", at), |ui| {
                if step.kind == Kind::Trace {
                    if let Some(font) = before.as_deref().or(cx.font()) {
                        self.trial.rows(ui, &mut step.values, font, about, all_masters, &cursor);
                    }
                    return;
                }
                let fields = step.kind.fields();
                // The cursor goes into the first field one types in.
                let first = fields.iter().position(|one| matches!(one.what, What::Number { .. } | What::Pair { .. } | What::Stem));
                let weight = step.kind == Kind::ChangeWeight;
                if weight {
                    weight::show(ui, &mut step.values, strokes, all_masters, floor, Some(cursor.clone()));
                }
                for (nth, one) in fields.iter().enumerate() {
                    // Change Weight has rows of its own for its numbers.
                    if (one.shown)(step.kind, &step.values) && !(weight && matches!(one.what, What::Number { .. })) {
                        let cursor = Some(cursor.clone()).filter(|_| first == Some(nth));
                        measure |= field(ui, step.kind, one, &mut step.values, stem, cursor);
                    }
                }
                // nn stands at the end of the first row.
                if fields.is_empty() {
                    form::row(ui, "", |_| ());
                }
            });
            lacking = step.kind == Kind::RoundedFont && stem.is_none() && !step.values.contains_key(STEM);
        }
        if measure {
            self.measure(cx);
        }
        let outcome = self.shown.borrow();
        // Letters that stay because no number was typed are no fault.
        let untouched = self.steps.iter().all(|step| step.kind == Kind::ChangeWeight && !weight::typed(&step.values));
        // A stem that is missing shows at its field.
        let mut said = if lacking || untouched { Vec::new() } else { outcome.outcome.sentences() };
        if alone {
            said.extend(self.trial.refused().cloned());
        }
        let refused = outcome.outcome.refused.is_some();
        let unchanged = outcome.outcome.changes == Some(false);
        let others = outcome.outcome.too.clone();
        drop(outcome);
        let font = cx.font().filter(|_| unchanged && !about.background);
        let parts = |name: &String| {
            let layer = font.and_then(|font| font.glyph(name)).and_then(|glyph| glyph.layer(&about.layer));
            layer.map(parts_of).unwrap_or_default()
        };
        // The open letter is made of others: they are named, and the first can be opened.
        let mut base = None;
        if let [letter] = &*about.letters {
            let parts = parts(letter);
            if let Some(first) = parts.first() {
                let names = listed_parts(&parts);
                let message = format!("{letter} follows {names}.");
                said.push(message);
                base = Some((first.clone(), about.master.clone()));
            }
        } else if font.is_some() && said.is_empty() && about.letters.iter().take(FOLLOWING).all(|name| !parts(name).is_empty()) {
            said.push("These letters follow the letters they are made of.".to_owned());
        }
        let first_takes_part = self.steps.first().is_some_and(|step| step.kind.takes() != Takes::Whole);
        if self.steps.len() > 1 && !about.selection.is_empty() && first_takes_part {
            said.push("The steps after the first change the whole letter.".to_owned());
        }
        let step = self.steps.get(at);
        let kept_alike = |step: &Step| step.kind == Kind::RoundCorners && step.kind.flag(&step.values, COMPATIBLE);
        if !self.all && about.masters.len() > 1 && step.is_some_and(|step| kept_alike(step) && step.kind.number(&step.values, "radius") > 0.0) {
            said.push("The other masters won't match.".to_owned());
        }
        let said = said.join("\n");
        let sign = Some(said.as_str()).filter(|said| !said.is_empty());
        // With a selection, a filter that can't keep to it says what it changes.
        if !about.selection.is_empty() && step.is_some_and(|step| step.kind == Kind::ChangeWeight) {
            form::row(ui, "", |ui| headline_quiet(ui, "Whole letter"));
        }
        let mut all = self.all;
        if about.masters.len() > 1 {
            if let Some(taken) = AllMasters::new(all).sign(sign).show(ui, top) {
                all = taken;
                for step in self.steps.iter_mut().filter(|step| step.kind == Kind::ChangeWeight) {
                    weight::clear(&mut step.values);
                }
                ui.ctx().request_repaint();
            }
        } else if let Some(what) = sign {
            form::row(ui, "", |ui| glyphcraft_widgets::blocks::warning(ui, told_as(what)));
        }
        if let Some((name, master)) = base {
            if form::row(ui, "", |ui| button(ui, glyphcraft_kit::fill!("Open {name}", name))) {
                cx.close("23.1.1");
                open_letters(cx, vec![name], master);
                return;
            }
        }
        // What a stem of the list lacks in a master is measured with the change; one the list lacks is added here.
        let slanting = self.steps.iter().any(|step| step.kind == Kind::Slanter);
        let listed = |font: &Font, way: bool| font.stems.iter().any(|stem| stem.horizontal == way);
        let lacking = cx.font().is_some_and(|font| !(listed(font, false) && listed(font, true)));
        if refused && slanting && lacking && form::row(ui, "", |ui| button(ui, "Measure Stems")) {
            let masters = about.masters.clone();
            self.measure_stems(cx, &masters);
            return;
        }
        if !others.is_empty() {
            headline_quiet(ui, "These change too");
            GlyphStrip::new(&others).show_large(ui, Drawn::of(cx));
        }
        self.all = all;
        self.naming(ui, cx);
        self.wonder(ui, cx);
        self.follow(ui, cx);
    }

    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        if self.about.is_some() && icon_control(ui, "more", "More", true).clicked() {
            self.listing = if self.listing.is_some() { None } else { Some((Listing::More, 0)) };
            self.naming = None;
            self.settling = SETTLING;
            ui.ctx().request_repaint();
        }
        self.trial.ring(ui);
    }

    fn label(&self, button: &str, cx: &Cx<'_>) -> Option<Label<'static>> {
        (button == CHANGE).then(|| match &*self.steps {
            [] => Label::from(cx.stand.filter.and_then(Kind::of_row).map_or("Change", Kind::verb)),
            [one] => Label::from(one.kind.verb()),
            steps => glyphcraft_kit::fill!("Apply {steps}", steps = steps.len()),
        })
    }

    /// Esc closes the list behind the three dots, or the field for their name, before the window.
    fn escape(&mut self) -> bool {
        self.listing.take().is_some() || self.naming.take().is_some()
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        // Return in the field for the name saves the steps, and must not press the button.
        let changes = || match &self.about {
            // Of several letters, or in several masters, others can have a scan that can be traced.
            Some(about) if self.traces_alone() => about.letters.len() > 1 || self.all || self.trial.refused().is_none(),
            _ => self.shown.borrow().outcome.changes == Some(true),
        };
        button != CHANGE || (self.listing.is_none() && self.naming.is_none() && changes())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button == CHANGE {
            self.keep(cx);
        } else {
            self.give_up(cx);
        }
        true
    }

    fn closed(&mut self, cx: &Cx<'_>) {
        self.give_up(cx);
    }
}
