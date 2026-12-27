//! 23.1.1 Filter window: a filter of the menu with its fields. The letters in the window follow while one types; Cancel puts
//! them back, and the button with the name of the master keeps the change as one step of Undo.

mod kinds;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::RichText;
use glyphcraft_kit::controls::{button, check, icon_toggle, pick};
use glyphcraft_kit::engine::cmd::filter::corners_alike;
use glyphcraft_kit::engine::cmd::match_masters::compatible;
use glyphcraft_kit::engine::model::{Font, Glyph, Layer, Shape};
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Cx, Front, Look, Part, Room, RowDef, RowState, Ui, Value, gap, json, plain, size};
use glyphcraft_tools::Selection;
use glyphcraft_widgets::fields::{Cursor, Num};
use glyphcraft_widgets::form;

use super::at_export::{self, Handed};
use super::{letters, listed};
use kinds::{COMPATIBLE, Field, Kind, Takes, Values, What};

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

thread_local! {
    /// The values of each filter that were used last.
    static USED: RefCell<BTreeMap<Kind, Values>> = const { RefCell::new(BTreeMap::new()) };
}

macro_rules! rows {
    ($($row:literal),*) => {
        [$(RowDef::new($row, |cx| open(cx, $row)).when(state).needs("Open a letter or select glyphs first")),*]
    };
}

/// The rows of the menu that open the window.
pub const ROWS: [RowDef; 11] = rows![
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
    if letters(cx).is_empty() || cx.in_background() { RowState::OFF } else { RowState::ON }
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

struct Step {
    kind: Kind,
    values: Values,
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
    /// The letters whose masters matched before.
    apart: Vec<String>,
}

#[derive(Default)]
pub struct FilterWindow {
    about: Option<About>,
    steps: Vec<Step>,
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
        let (doc, font, kind) = (cx.doc()?, cx.font()?, Kind::of_row(cx.stand.filter?)?);
        let layer = cx.layer()?.to_owned();
        let letters = letters(cx);
        let named = letters
            .first()
            .and_then(|name| font.glyph(name))
            .and_then(|glyph| glyph.layer(&layer))
            .and_then(|layer| layer.info.name.as_ref().map(ToString::to_string));
        let name = font.master(&layer).map(|master| master.name.to_string()).ok().or(named).unwrap_or_default();
        let mut values = kind.from_master(font, cx.master().unwrap_or_default());
        USED.with_borrow(|used| {
            for (key, value) in used.get(&kind).into_iter().flatten() {
                // The angle of an italic goes before the one used last, and so does what the masters need.
                if !["slant", COMPATIBLE].contains(key) || !values.contains_key(key) {
                    values.insert(key, value.clone());
                }
            }
        });
        let open = cx.tab().filter(|tab| tab.open_letter().is_some());
        let lacks = |master: &str| font.master(master).is_ok_and(|master| [false, true].iter().any(|way| font.first_stem(master, *way).is_none()));
        self.measured = (kind == Kind::Slanter && !font.stems.is_empty() && cx.master().is_some_and(lacks)).then_some(true);
        self.steps = vec![Step { kind, values }];
        self.about = Some(About {
            doc: doc.id,
            letters,
            layer,
            name,
            master: cx.master().unwrap_or_default().to_owned(),
            masters: font.masters.iter().map(|master| master.id.to_string()).collect(),
            selection: open.map(|tab| tab.selection.clone()).unwrap_or_default(),
        });
        if open.is_some() {
            cx.change_tab(|tab| tab.selection = Selection::new());
        }
        Some(())
    }

    /// The command for the first `most` letters.
    fn change(&self, about: &About, font: &Font, most: usize) -> Value {
        let mut limited = false;
        let mut steps = Vec::new();
        for (at, step) in self.steps.iter().enumerate() {
            let (command, mut params) = step.kind.command(&step.values);
            // The places of nodes and paths count only before the first step.
            let alike = step.kind == Kind::RoundCorners && step.kind.flag(&step.values, COMPATIBLE);
            let part = about.part(font, step.kind.takes(), alike).filter(|_| at == 0);
            limited |= part.is_some();
            match (part, about.letters.first()) {
                (Some((key, places)), Some(letter)) => {
                    params.extend([("glyph".to_owned(), json!(letter)), ("layer".to_owned(), json!(about.layer)), (key.to_owned(), places)]);
                }
                _ => {
                    let letters: Vec<&String> = about.letters.iter().take(most).collect();
                    let one = std::slice::from_ref(&about.layer);
                    let layers = if self.all && !limited { &*about.masters } else { one };
                    params.extend([("glyphs".to_owned(), json!(letters)), ("layers".to_owned(), json!(layers))]);
                }
            }
            steps.push(json!({"command": command, "params": params}));
        }
        if self.measured == Some(true) && self.steps.iter().any(|step| step.kind.flag(&step.values, "cursivy")) {
            let masters = if self.all { &*about.masters } else { std::slice::from_ref(&about.master) };
            let params = json!({"masters": masters, "fields": ["verticalStems", "horizontalStems"]});
            steps.insert(0, json!({"command": "font.recalculateMeasurements", "params": params}));
        }
        let every = match (self.all, limited) {
            (false, _) => json!(false),
            (true, true) => json!(true),
            (true, false) => json!("listed"),
        };
        json!({"label": self.name(), "steps": steps, "everyMaster": every})
    }

    fn name(&self) -> &'static str {
        self.steps.first().map_or("Filter", |step| step.kind.row().1)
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
                Err(e) => Err(e),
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
        let shown = Rc::clone(&self.shown);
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
            let words = shown.borrow().outcome.sentences(false).join(" ");
            (!words.is_empty()).then_some(words)
        });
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
        for result in answer.get("results").and_then(Value::as_array).into_iter().flatten() {
            for entry in result.get("skipped").and_then(Value::as_array).into_iter().flatten() {
                let text = |key: &str| entry.get(key).and_then(Value::as_str);
                let (Some(glyph), Some(why)) = (text("glyph"), text("reason")) else { continue };
                let names = left.entry(why.to_owned()).or_default();
                if !names.iter().any(|name| name == glyph) {
                    names.push(glyph.to_owned());
                }
            }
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
        Outcome { refused: None, changes: Some(!changed.is_empty()), left: left.into_iter().collect(), some, apart }
    }

    /// What there is to say. `more`: ⌥ could still change the other masters too.
    fn sentences(&self, more: bool) -> Vec<String> {
        let mut said: Vec<String> = self.refused.iter().cloned().collect();
        said.extend(self.left.iter().map(|(why, names)| format!("Not changed: {} ({why}).", listed(names))));
        said.extend(self.some.iter().map(|(why, names)| format!("Not changed in every master: {} ({why}).", listed(names))));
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
    fn title(&self, cx: &Cx<'_>) -> Option<String> {
        cx.stand.filter.and_then(Kind::of_row).map(|kind| kind.row().1.to_owned())
    }

    fn room(&self) -> Room {
        // Its three buttons stand in one row.
        Room::Wide(480.0)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if self.about.is_none() && self.begin(cx).is_none() {
            return;
        }
        let Some(about) = &self.about else { return };
        if cx.doc().is_none_or(|doc| doc.id != about.doc) {
            return;
        }
        self.all = ui.input(|input| input.modifiers.alt) && about.masters.len() > 1;
        let look = Look::of(ui);
        let mut stems = false;
        for (at, step) in self.steps.iter_mut().enumerate() {
            ui.push_id(at, |ui| {
                for (nth, one) in step.kind.fields().iter().enumerate() {
                    let cursor = Some(self.cursor.clone()).filter(|_| at == 0 && nth == 0);
                    field(ui, step.kind, one, &mut step.values, cursor);
                }
                if step.kind == Kind::RoundedFont {
                    ui.label(RichText::new("Makes the ends of all stems round. It goes by the stem widths of the master.").size(size::WORDS));
                }
                if let Some(measured) = self.measured.filter(|_| step.kind.flag(&step.values, "cursivy"))
                    && let Some(on) = form::row(ui, "", |ui| check(ui, "Take Stems from the Drawing", measured))
                {
                    self.measured = Some(on);
                }
            });
        }
        ui.add_space(gap::S);
        let said = self.shown.borrow().outcome.sentences(!self.all).join(" ");
        let bad = self.shown.borrow().outcome.refused.is_some();
        // A dialog keeps the height it opens with.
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
            ui.label(RichText::new(format!("{more}{said}")).size(size::SMALL).color(if bad { look.bad } else { look.warn }));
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

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        match button {
            CHANGE => self.shown.borrow().outcome.changes == Some(true),
            EXPORT => self.about.is_some() && self.shown.borrow().outcome.refused.is_none(),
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
