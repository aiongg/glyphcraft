//! The panel Batch Edit (card B1): the same steps for many glyphs. The recipe, its run and its file are in
//! [`crate::places::change`], the view of the glyphs over the canvas in [`view`].

mod lists;
mod view;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use craft_ext::ui::runtime::shown::{is_recent, passes};
use egui::{Align2, Rect, Role, Sense, Ui, Vec2, ViewportId, WidgetInfo, pos2, vec2};
use glyphcraft_spacing::{Field as Metric, glyph_metric};
use serde_json::{Map, Value, json};

use self::lists::{Lists, What};
use super::super::Edit;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::change::export::{cannot_run, export_steps};
use crate::places::change::recipe::{Make, Recipe, ending_of};
use crate::places::change::skipped::{Report, Why};
use crate::places::change::steps::{Height, Kind, MAX_STEPS, PATTERNS, Side, Sort, Step, Way, is_corner_name, replaces};
use crate::places::change::{Batch, BatchWords, File, Who, masters_of};
use crate::places::kit::panel::{
    Button, Choice, HeadIcon, IconButton, List, MenuRow, Number, Row, RowTurn, Section, Segment, Slider, Text, Turn, banner, body_and_foot, check,
    chips, long_list, menu, one, pair, row, segments, sides,
};
use crate::places::kit::{self, Chip, Icon, lay_line, number, say, way};
use crate::places::shared::letters::LetterWords;
use crate::places::tokens::{Look, font, part};
use crate::places::{PlaceCx, Seen};

pub const DEF: PanelDef =
    PanelDef::new("edit.batch", |w| &w.edit_batch, |w| &w.edit_batch_for, "batch", Stands::Dock, Body::Own(show)).menu(rows, picked);

/// The rows of the panel's menu.
const SAVE: &str = "batch.save";
const OPEN: &str = "batch.open";
const ADD: &str = "batch.addToExport";
/// What the panel calls the command that adds the steps to the export.
pub const ADDED: &str = "batch.added";
/// The suffixes behind the chevron.
const SUFFIXES: [&str; 3] = [".alt", ".ss01", ".sc"];
/// So many skipped glyphs show without scrolling.
const SEEN: f32 = 8.0;
/// The size of the glyphs the others are spaced like.
const LETTER: f32 = 30.0;

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {
    pub batch: Batch,
    lists: Lists,
    /// What the number that is dragged was before.
    begun: Option<f64>,
    /// The pass the panel showed in last, and where it stood then, in which window.
    seen: u64,
    stood: Option<(ViewportId, Rect)>,
    view: view::Show,
    /// The instances of the font that become files, by their places among all of them, with their names.
    instances: Vec<(usize, String)>,
    /// The place that was picked in the submenu of "Add to Export": 0 is all of them.
    chosen: Rc<Cell<Option<usize>>>,
    /// What is said once the steps are added.
    added: String,
    /// The font has more than one master.
    several: bool,
}

impl State {
    /// Somebody comes to the panel: the view opens as soon as the panel shows, also when it is there already.
    pub fn ask(&mut self) {
        self.view.ask();
    }

    /// Somebody comes to the panel with `step`, which a command brought, or for the recipe that is their own. A redraw is for
    /// the glyphs selected in Glyphs, Auto Space too where there are several, and any other step for all glyphs. `held`: the
    /// letter Edit holds, also when it is only on its way there.
    pub fn come(&mut self, step: Option<&Value>, held: &str, cx: &PlaceCx<'_>) {
        match step.and_then(|step| Step::handed(step, &cx.view.doc.font).ok()) {
            Some(step) => {
                let selected = cx.app.view.tabs().selected();
                let several = selected.len() > 1 && selected.iter().any(|name| name == held);
                // A redraw takes the place of what is drawn: never of glyphs nobody chose.
                let chosen = step.kind == Kind::Redraw || (step.kind == Kind::Space && several);
                let who = if chosen { Who::Selected } else { Who::All };
                self.batch.lead(step, who);
            }
            None => self.batch.end_lead(),
        }
        self.ask();
    }

    /// Adds a step that scales to one's own recipe, unless one that scales, slants or moves is there, and has the view open.
    pub fn offer_transform(&mut self) {
        self.batch.end_lead();
        self.ask();
        let mut recipe = self.batch.recipe().clone();
        let there = recipe.steps.iter().any(|step| matches!(step.kind, Kind::Size | Kind::Slant | Kind::Move));
        if !there && recipe.steps.len() < MAX_STEPS {
            recipe.steps.push(Step::neutral(Kind::Size, 0.0));
            self.batch.set(recipe);
        }
    }
}

/// What was pressed in the bottom row.
#[derive(Clone, Copy)]
enum Pressed {
    Go,
    Stop,
}

/// The new glyphs a recipe can make.
#[derive(Clone, Copy, PartialEq)]
enum New {
    Copies,
    SmallCaps,
    Scripts,
}

fn rows(edit: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let words = Env::of(ui).words::<BatchWords>();
    let empty = *edit.panels.batch.batch.recipe() == Recipe::default();
    vec![MenuRow::new(SAVE, words.save_row.as_str()).off(empty), MenuRow::new(OPEN, words.open_row.as_str()), add_row(&edit.panels.batch, &words)]
}

/// "Add to Export" with the instances beside it; off, saying why, where a step cannot run at export.
fn add_row(state: &State, words: &BatchWords) -> MenuRow {
    let recipe = state.batch.recipe();
    // Filters change the glyphs the font has: a recipe that makes new ones has no place there.
    let why = if recipe.makes_new() {
        Some(words.new_glyphs.as_str().to_string())
    } else if recipe.one_weight && state.several {
        // A filter of an instance reshapes it whatever master its outlines come from.
        Some(words.one_master.as_str().to_string())
    } else {
        cannot_run(&recipe.steps).map(|step| step.title(words).to_string())
    };
    if why.is_some() || state.instances.is_empty() || recipe.steps.iter().all(Step::idle) {
        return MenuRow::new(ADD, words.add_export.as_str()).off(true).off_for(why);
    }
    let all = std::iter::once(words.all_instances.as_str().to_string());
    let rows = all.chain(state.instances.iter().map(|(_, name)| name.clone())).collect();
    MenuRow::Sub { id: ADD, words: words.add_export.as_str().to_string(), rows, chosen: Rc::clone(&state.chosen) }
}

fn picked(edit: &mut Edit, id: &'static str, cx: &mut PlaceCx<'_>) {
    if id == ADD {
        return add_to_export(&mut edit.panels.batch, cx);
    }
    edit.panels.batch.batch.ask_file(if id == SAVE { File::Save } else { File::Open });
    if let Some(ctx) = &cx.old_window().window {
        ctx.request_repaint();
    }
}

/// Keeps the steps as filters of the instances that were picked.
fn add_to_export(state: &mut State, cx: &mut PlaceCx<'_>) {
    let Some(nth) = state.chosen.take() else { return };
    let instances: Vec<usize> = match nth.checked_sub(1) {
        None => state.instances.iter().map(|(index, _)| *index).collect(),
        Some(at) => state.instances.get(at).map(|(index, _)| *index).into_iter().collect(),
    };
    if instances.is_empty() {
        return;
    }
    let mut params = Map::new();
    params.insert("instances".into(), json!(instances));
    params.insert("steps".into(), json!(export_steps(&state.batch.recipe().steps, &cx.view.doc.font)));
    if let Some(names) = state.batch.limited_to(cx) {
        params.insert("include".into(), json!(names));
    }
    cx.ask(ADDED, "filter.addToExport", Value::Object(params));
}

impl State {
    /// The reply to [`add_to_export`]. A refusal shows by itself.
    pub fn added(&self, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        let Ok(reply) = out else { return };
        let all = |key: &str| reply.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let said = std::iter::once(self.added.as_str()).chain(all("warnings").iter().filter_map(Value::as_str));
        let said = said.collect::<Vec<_>>().join("  ");
        // Instances that have the filters already take no undo step.
        if all("instances").is_empty() { cx.say(said) } else { cx.say_undo(said) }
    }
}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let State { batch, lists, begun, seen, stood, instances, added, several, .. } = &mut edit.panels.batch;
    let words = Env::of(ui).words::<BatchWords>();
    if !is_recent(ui.ctx(), *seen) {
        batch.shown_again();
    }
    *seen = passes(ui.ctx());
    *stood = Some((ui.ctx().viewport_id(), ui.max_rect()));
    batch.tend(ui, cx);
    batch.list(cx);
    let styles = cx.view.doc.font.instances.iter().enumerate().filter(|(_, style)| style.kind.is_none());
    *instances = styles.map(|(at, style)| (at, if style.name.is_empty() { format!("#{at}") } else { style.name.clone() })).collect();
    words.added_export.as_str().clone_into(added);
    *several = cx.view.doc.font.masters.len() > 1;
    let mut recipe = batch.recipe().clone();
    let (going, ready, last) = (batch.progress(), batch.can_go(), batch.report(&cx.view.doc.font));
    let fresh = last.is_some() && batch.take_unseen();
    let count = batch.count();
    let does = if recipe.makes_new() { &words.add } else { &words.change };
    let label = does.text(count as u64, &Tongue::of(ui).count(count));
    let left = match going {
        Some(done) => format!("{:.0} %", (done * 100.0).floor()),
        None if batch.asks() => words.searching.as_str().to_string(),
        None => String::new(),
    };
    let body = |ui: &mut Ui| {
        if let Some((icon, text)) = wrong(ui, cx, batch, &words) {
            banner(ui, icon, &text, Vec::new());
        }
        let who = which(ui, cx, batch, &mut recipe, &words);
        steps(ui, cx, &mut recipe, lists, begun, &words);
        result(ui, cx, batch, &mut recipe, begun, &words);
        if let Some(last) = &last {
            last_run(ui, cx, last, fresh, &words);
        }
        who
    };
    let (who, pressed) = body_and_foot(ui, "edit.batch", body, |ui| {
        let button = if going.is_some() { Button::new(words.stop.as_str()) } else { Button::new(&label).main().off(!ready) };
        let pressed = if going.is_some() { Pressed::Stop } else { Pressed::Go };
        below(ui, &left, button).then_some(pressed)
    });
    if recipe != *batch.recipe() {
        batch.set(recipe);
    }
    if let Some(who) = who {
        batch.who = who;
    }
    match pressed {
        Some(Pressed::Go) => batch.go(cx),
        Some(Pressed::Stop) => batch.stop(),
        None => {}
    }
}

/// Changes `value` as the hand does. `begun` keeps what it was before a drag.
fn turned(value: &mut f64, turn: Option<Turn<f64>>, begun: &mut Option<f64>) {
    match turn {
        Some(Turn::Begin) => *begun = Some(*value),
        Some(Turn::To(to) | Turn::Put(to)) => *value = to,
        Some(Turn::Done(to)) => {
            *value = to;
            *begun = None;
        }
        Some(Turn::Back) => *value = begun.take().unwrap_or(*value),
        None => {}
    }
}

/// What the panel says over its sections: why the steps cannot be carried out, or where the search for their glyphs ended.
fn wrong(ui: &Ui, cx: &PlaceCx<'_>, batch: &Batch, words: &BatchWords) -> Option<(Icon, String)> {
    if let Some(why) = batch.refusal() {
        return Some((Icon::Fault, plain_text::refusal(&Tongue::of(ui), why, Some(&cx.view.doc.font))));
    }
    if let Some(name) = batch.lacks() {
        return Some((Icon::Fault, words.lacking.fill(&[("glyph", name)])));
    }
    if batch.recipe().takes_one_master() && batch.recipe().takes_every_master() {
        return Some((Icon::Warning, words.masters_clash.as_str().to_string()));
    }
    // Where no glyph is listed, the view says it.
    if batch.waits() && !batch.all().is_empty() {
        return Some((Icon::Warning, words.not_drawn.fill(&[("glyphs", PATTERNS.join(", ").as_str())])));
    }
    let ended = batch.stopped_at().filter(|_| !batch.asks())?;
    Some((Icon::Warning, words.search_ended.fill(&[("glyph", ended)])))
}

/// Which glyphs change, and in which masters. Gives another choice of glyphs.
fn which(ui: &mut Ui, cx: &PlaceCx<'_>, batch: &Batch, recipe: &mut Recipe, words: &BatchWords) -> Option<Who> {
    let kinds = Env::of(ui).words::<LetterWords>();
    let doc = &cx.view.doc;
    let mut glyphs = vec![
        Choice::new(Who::Selected, words.selected.as_str()),
        Choice::new(Who::All, words.all.as_str()).note(cx.app.tongue.count(doc.order.letters().count())),
        Choice::new(Who::Set, words.current_set.as_str())
            .note(cx.app.tongue.count(cx.app.view.tabs().set().map_or_else(|| doc.order.letters().count(), |set| set.len()))),
    ];
    glyphs.extend(
        doc.order.sections.iter().map(|(kind, range)| Choice::new(Who::Kind(*kind), kinds.kind(*kind)).note(cx.app.tongue.count(range.len()))),
    );
    glyphs.extend(batch.own_sets().map(|(path, name, count)| Choice::new(Who::Own(path.clone()), name).note(cx.app.tongue.count(count))));
    let several = doc.font.masters.len() > 1 && !recipe.makes_new() && !recipe.takes_every_master();
    let held = cx.view.weight().and_then(|w| w.nearest()).filter(|_| several);
    let held = held.and_then(|id| doc.font.masters.iter().find(|m| m.id == id)).map(|m| doc.font.master_name(m).to_string());
    ui.add_space(part::M);
    Section::bare(ui, "batch.glyphs", |ui| {
        let rect = row(ui, words.glyphs.as_str());
        let who = List::new(words.glyphs.as_str(), Some(&batch.who), &glyphs).show(ui, rect);
        if let Some(held) = held {
            let mut masters = vec![Choice::new(false, words.all_masters.as_str()), Choice::new(true, held)];
            if recipe.takes_one_master() {
                masters.remove(0);
            }
            let rect = row(ui, words.masters.as_str());
            if let Some(one) = List::new(words.masters.as_str(), Some(&recipe.for_one_master()), &masters).show(ui, rect) {
                recipe.one_weight = one;
            }
        }
        who
    })
}

/// The steps, a section each, and the button that adds one.
fn steps(ui: &mut Ui, cx: &mut PlaceCx<'_>, recipe: &mut Recipe, lists: &mut Lists, begun: &mut Option<f64>, words: &BatchWords) {
    let (mut gone, mut leads) = (None, None);
    let masters = masters_of(recipe, cx);
    for (nth, step) in recipe.steps.iter_mut().enumerate() {
        let trash = HeadIcon::new("delete", Icon::Trash, words.delete_step.as_str());
        let section = Section::new(step.kind.id(), step.title(words)).empty(step.kind.bare()).icon(trash);
        let body = |ui: &mut Ui, cx: &mut PlaceCx<'_>| {
            if step.kind == Kind::Space {
                leads = space(ui, cx, step, lists, begun, &masters, words).or(leads.take());
            } else {
                fields(ui, cx, step, lists, begun, words);
            }
        };
        let pressed = ui.push_id(("batch.step", nth), |ui| section.show(ui, cx, body)).inner;
        if pressed.is_some() {
            gone = Some(nth);
        }
    }
    if let Some(nth) = gone.filter(|nth| *nth < recipe.steps.len()) {
        recipe.steps.remove(nth);
    }
    if let Some(name) = leads {
        cx.open_in_edit(Seen { tool: Some("space"), ..Seen::letter(&name) });
    }
    let above = ui.allocate_space(vec2(ui.available_width(), part::L)).1;
    ui.painter().hline(above.x_range(), above.top() + 0.5, Look::of(ui).rule());
    // An accent makes the letters themselves. A redraw needs other masters, and is for one.
    let (new, every, one_only) = (recipe.makes_new(), recipe.takes_every_master(), recipe.takes_one_master());
    let several = cx.view.doc.font.masters.len() > 1;
    // A step for every master would have Auto Space change the others too, one that is spaced already among them.
    let single = recipe.one_weight && recipe.spaces() && several;
    let offered = |kinds: &[Kind]| -> Vec<MenuRow> {
        let off = |kind: Kind| match kind {
            Kind::Redraw => new || every,
            Kind::Accent => new || one_only || single,
            _ => (one_only || single) && kind.takes_every_master(),
        };
        let kinds = kinds.iter().filter(|kind| several || **kind != Kind::Redraw);
        kinds.map(|kind| MenuRow::new(kind.id(), kind.title(words)).off(off(*kind))).collect()
    };
    let (usual, more) = Kind::ALL.split_at(Kind::USUAL);
    let mut kinds = offered(usual);
    kinds.push(MenuRow::Line);
    kinds.extend(offered(more));
    let added = Section::bare(ui, "batch.add", |ui| {
        let rect = one(ui);
        let button = Button::new(words.add_step.as_str()).icon(Icon::Plus).off(recipe.steps.len() >= MAX_STEPS).show(ui, rect);
        menu(ui, &button, words.add_step.as_str(), &kinds)
    });
    if let Some(kind) = added.and_then(Kind::of) {
        let width = cx.view.get(&cx.glyph).width;
        let mut step = Step::neutral(kind, if width > 0.0 { width } else { cx.view.em() / 2.0 });
        if kind == Kind::Space {
            step = Step::space(cx.app.session.settings());
            // A master that is spaced already is not spaced again with the one in use.
            recipe.one_weight |= recipe.steps.is_empty();
        }
        lists.preset(&mut step, cx);
        recipe.steps.push(step);
    }
}

/// The slider for the first number of a step, called `name`, where it has one.
fn amount(ui: &mut Ui, em: f64, step: &mut Step, name: &str, begun: &mut Option<f64>, words: &BatchWords) {
    if let Some(((low, high), log)) = step.kind.track(step.way, em) {
        let unit = match (step.kind, step.way) {
            (Kind::Size | Kind::Width, _) | (Kind::Thickness, Way::Percent) => "%",
            (Kind::Slant, _) => "°",
            _ => "",
        };
        // A recipe from a file can go farther than the track.
        let number = Number::new(name, Some(step.a)).range(low.min(step.a)..=high.max(step.a)).unit(unit);
        let slider = Slider::new(number).usual(Step::neutral(step.kind, 0.0).a, words.reset.as_str());
        let turn = if log { slider.log() } else { slider }.show(ui);
        turned(&mut step.a, turn, begun);
    }
}

/// What a step is given: its numbers, or the glyphs it names.
fn fields(ui: &mut Ui, cx: &PlaceCx<'_>, step: &mut Step, lists: &mut Lists, begun: &mut Option<f64>, words: &BatchWords) {
    amount(ui, cx.view.em(), step, words.amount.as_str(), begun, words);
    match step.kind {
        Kind::Sides | Kind::Move => {
            let ([first, second], slot) = if step.kind == Kind::Sides { sides(ui) } else { pair(ui) };
            let (a, b) = if step.kind == Kind::Move {
                let across = Number::new(words.horizontal.as_str(), Some(step.a)).letter("X").show(ui, first);
                (across, Number::new(words.vertical.as_str(), Some(step.b)).letter("Y").show(ui, second))
            } else {
                let left = Number::new(words.left.as_str(), Some(step.a)).icon(Icon::SideLeft).show(ui, first);
                (left, Number::new(words.right.as_str(), Some(step.b)).icon(Icon::SideRight).show(ui, second))
            };
            turned(&mut step.a, a, begun);
            turned(&mut step.b, b, begun);
            if IconButton::new(Icon::Reset, words.reset.as_str()).off(step.idle()).show(ui, slot).clicked() {
                (step.a, step.b) = (0.0, 0.0);
            }
        }
        Kind::OneWidth => {
            let rect = row(ui, words.width.as_str());
            let turn = Number::new(words.width.as_str(), Some(step.a)).range(0.0..=f64::from(u16::MAX)).show(ui, rect);
            turned(&mut step.a, turn, begun);
        }
        Kind::Roughen => {
            let rect = row(ui, words.segment.as_str());
            let turn = Number::new(words.segment.as_str(), Some(step.b)).range(1.0..=10_000.0).show(ui, rect);
            turned(&mut step.b, turn, begun);
        }
        Kind::Hatch | Kind::Extrude => {
            let rect = row(ui, words.angle.as_str());
            let turn = Number::new(words.angle.as_str(), Some(step.b)).range(-360.0..=360.0).unit("°").show(ui, rect);
            turned(&mut step.b, turn, begun);
        }
        Kind::Shape => shape(ui, cx, step, lists, words),
        Kind::Accent => {
            let field = Field { name: words.accent.as_str(), find: words.find_accent.as_str(), none: words.no_accents.as_str() };
            if let Some(name) = named(ui, cx, lists, (What::Accent, &step.part), &field) {
                step.part = name;
            }
        }
        Kind::Replace => exchange(ui, cx, step, lists, words),
        _ => {}
    }
    if !step.kind.ways().is_empty() {
        let title = if step.kind == Kind::Thickness { words.unit.as_str() } else { words.stems.as_str() };
        let ways: Vec<Choice<Way>> = step.kind.ways().iter().map(|way| Choice::new(*way, way.title(words))).collect();
        let rect = row(ui, title);
        if let Some(way) = List::new(title, Some(&step.way), &ways).show(ui, rect) {
            step.way = way;
        }
    }
}

/// What Auto Space is given: the method, the distance and the glyphs the others follow, each with its sidebearings in the master
/// in use. `masters` are the ones that change. Gives the glyph that was pressed, which is to be spaced by hand.
fn space(
    ui: &mut Ui,
    cx: &PlaceCx<'_>,
    step: &mut Step,
    lists: &mut Lists,
    begun: &mut Option<f64>,
    masters: &[String],
    words: &BatchWords,
) -> Option<Arc<str>> {
    let ways: Vec<Choice<Way>> = step.kind.ways().iter().map(|way| Choice::new(*way, way.title(words))).collect();
    let rect = row(ui, words.method.as_str());
    if let Some(way) = List::new(words.method.as_str(), Some(&step.way), &ways).show(ui, rect) {
        step.way = way;
    }
    if step.way == Way::Fixed {
        let rect = row(ui, words.sidebearings.as_str());
        let turn = Number::new(words.sidebearings.as_str(), Some(step.b)).range(-100.0..=100.0).unit("%").show(ui, rect);
        turned(&mut step.b, turn, begun);
    }
    if step.way != Way::Optical {
        return None;
    }
    let font = &cx.view.doc.font;
    if step.measures_white(font, masters) {
        // There is nothing it could be a difference from: it is the white itself, and empty until somebody gives it.
        let rect = row(ui, words.distance.as_str());
        let turn = Number::new(words.distance.as_str(), step.white).range(-10_000.0..=10_000.0).show(ui, rect);
        if turn.is_some() {
            let mut white = step.white.unwrap_or_default();
            turned(&mut white, turn, begun);
            step.white = Some(white);
        }
    } else {
        let _ = row(ui, words.distance.as_str());
        amount(ui, cx.view.em(), step, words.distance.as_str(), begun, words);
    }

    let _ = row(ui, words.spaced_like.as_str());
    let own = |name: &str| step.like.iter().any(|like| like == name);
    // Of the master in use: between two of them the letter on the canvas is a blend.
    let at = cx.view.weight().and_then(|w| w.nearest()).or(font.masters.first().map(|m| m.id.as_str()));
    let side = |name: &str, field: Metric| {
        let glyph = font.glyph(name)?;
        glyph_metric(font, glyph, glyph.layer(at?)?, field).ok().flatten()
    };
    let chip = |name: &str| {
        let sides = side(name, Metric::Left).zip(side(name, Metric::Right));
        let under = sides.map(|(left, right)| format!("{} {}", number(left), number(right))).unwrap_or_default();
        let out = if own(name) { words.remove_glyph.as_str().to_string() } else { String::new() };
        Chip { name: name.into(), under, out, ..Chip::default() }
    };
    let chips: Vec<Chip> = step.patterns().filter(|name| font.glyph(name).is_some()).map(chip).collect();
    let offer = lists.offer(What::Any, "", cx);
    let mut added = None;
    let pressed = kit::chips_out(ui, "batch.like", &cx.view, cx.ink, &chips, LETTER, |ui| {
        let room = ui.allocate_space(vec2(part::icon(), LETTER)).1;
        let at = Rect::from_center_size(room.center(), Vec2::splat(part::icon()));
        let plus = IconButton::new(Icon::Plus, words.add_glyph.as_str()).off(offer.choices.is_empty()).show(ui, at);
        added = List::new(words.add_glyph.as_str(), None, &offer.choices).find(words.find_glyph.as_str()).under(ui, &plus);
    });
    if let Some(name) = added.filter(|name| !own(name)) {
        step.like.push(name.to_string());
    }
    match pressed {
        Some((name, true)) => {
            step.like.retain(|like| **like != *name);
            None
        }
        Some((name, false)) => Some(name),
        None => None,
    }
}

/// The words of a field that names a glyph: its own, those of its search, and what it says where the font has none.
struct Field<'a> {
    name: &'a str,
    find: &'a str,
    none: &'a str,
}

/// The field for a glyph of the sort `what` that stands at `now`. Gives the name of another one that was picked.
fn named(ui: &mut Ui, cx: &PlaceCx<'_>, lists: &mut Lists, (what, now): (What<'_>, &str), field: &Field<'_>) -> Option<String> {
    let offer = lists.offer(what, now, cx);
    let rect = row(ui, field.name);
    if offer.choices.is_empty() {
        let none = [Choice::new(false, field.none)];
        let _ = List::new(field.name, Some(&false), &none).off(true).show(ui, rect);
        return None;
    }
    let now: Arc<str> = now.into();
    let picked = List::new(field.name, Some(&now), &offer.choices).find(field.find).bad(offer.bad).show(ui, rect);
    picked.map(|name| name.to_string())
}

/// The shape, the height it hangs at and, for a corner shape, the side of the stem.
fn shape(ui: &mut Ui, cx: &PlaceCx<'_>, step: &mut Step, lists: &mut Lists, words: &BatchWords) {
    let field = Field { name: words.shape.as_str(), find: words.find_shape.as_str(), none: words.no_shapes.as_str() };
    if let Some(name) = named(ui, cx, lists, (What::Shape, &step.part), &field) {
        // A cap had no side.
        if Sort::of(&step.part) == Sort::Cap {
            step.side = side_at(step.height);
        }
        step.part = name;
    }
    let heights = [
        (Height::Baseline, &words.baseline),
        (Height::XHeight, &words.x_height),
        (Height::CapHeight, &words.cap_height),
        (Height::Ascender, &words.ascender),
        (Height::Descender, &words.descender),
    ];
    let heights = heights.map(|(height, words)| Choice::new(height, words.as_str()));
    let rect = row(ui, words.height.as_str());
    if let Some(height) = List::new(words.height.as_str(), Some(&step.height), &heights).show(ui, rect) {
        // The usual side goes with the height; another one stays.
        if step.side == side_at(step.height) {
            step.side = side_at(height);
        }
        step.height = height;
    }
    if is_corner_name(&step.part) {
        let (left, right) = (Segment::words(Side::Left, words.left.as_str()), Segment::words(Side::Right, words.right.as_str()));
        // They are the sides of a letter: the left one stands at the left also in a window that reads from the right.
        let [first, second] = if way::from_right() { [right, left] } else { [left, right] };
        let sides = [first, second, Segment::words(Side::Both, words.both.as_str())];
        let rect = row(ui, words.side.as_str());
        if let Some(side) = segments(ui, rect, Some(step.side), &sides) {
            step.side = side;
        }
    }
}

/// The side a corner shape begins with at `height`: feet and capitals have it on both, the top of a small stem on the left.
fn side_at(height: Height) -> Side {
    if matches!(height, Height::XHeight | Height::Ascender) { Side::Left } else { Side::Both }
}

/// The part that goes and the one that takes its place.
fn exchange(ui: &mut Ui, cx: &PlaceCx<'_>, step: &mut Step, lists: &mut Lists, words: &BatchWords) {
    let field = Field { name: words.from.as_str(), find: words.find_component.as_str(), none: words.no_components.as_str() };
    if let Some(name) = named(ui, cx, lists, (What::From, &step.from), &field) {
        step.from = name;
        // What was chosen for a part of another sort cannot take the place of this one, and neither can the part itself.
        if !replaces(&step.part, &step.from) {
            step.part.clear();
        }
    }
    if step.from.is_empty() {
        let rect = row(ui, words.to.as_str());
        let _ = List::<bool>::new(words.to.as_str(), None, &[]).off(true).show(ui, rect);
        return;
    }
    let (find, none) = match Sort::of(&step.from) {
        Sort::Glyph => (&words.find_glyph, &words.no_glyphs),
        _ => (&words.find_shape, &words.no_shapes),
    };
    let field = Field { name: words.to.as_str(), find: find.as_str(), none: none.as_str() };
    if let Some(name) = named(ui, cx, lists, (What::To(&step.from), &step.part), &field) {
        step.part = name;
    }
}

/// Whether the glyphs themselves change or new ones are made, and which.
fn result(ui: &mut Ui, cx: &mut PlaceCx<'_>, batch: &Batch, recipe: &mut Recipe, begun: &mut Option<f64>, words: &BatchWords) {
    let em = cx.view.em();
    let mut bad = None;
    Section::new("batch.result", words.result.as_str()).show(ui, cx, |ui, _| {
        let new = Segment::words(true, words.new_glyphs.as_str()).off(recipe.keeps_glyphs());
        let ways = [Segment::words(false, words.change_glyphs.as_str()), new];
        let rect = one(ui);
        match segments(ui, rect, Some(recipe.makes_new()), &ways) {
            Some(true) => recipe.make = Make::copies(),
            Some(false) => recipe.make = Make::Same,
            None => {}
        }
        bad = made(ui, recipe, em, begun, words);
        // What a command says is a sentence of its own for each glyph: the view has them.
        let mut said = 0_usize;
        for (why, count) in batch.beside() {
            match why {
                Why::Said(_) => said = said.saturating_add(count),
                _ => counted(ui, why.words(words), count),
            }
        }
        if said > 0 {
            counted(ui, words.not_possible.as_str(), said);
        }
        if batch.decomposed() > 0 {
            counted(ui, words.decomposed.as_str(), batch.decomposed());
        }
    });
    if let Some(text) = bad {
        cx.say(words.bad_suffix.fill(&[("text", text.as_str())]));
    }
}

/// A row with a number that cannot be changed.
fn counted(ui: &mut Ui, name: &str, count: usize) {
    let rect = row(ui, name);
    let way = way::Way::of(rect);
    say(ui, way.pos(rect.left_center()), way.anchor(Align2::LEFT_CENTER), &Tongue::of(ui).count(count), font(part::TEXT), Look::of(ui).text);
}

/// What the last run did, and the glyphs it skipped with the reason. A press on one holds it. A `fresh` one comes into view.
fn last_run(ui: &mut Ui, cx: &mut PlaceCx<'_>, last: &Report, fresh: bool, words: &BatchWords) {
    let top = ui.cursor().min;
    let mut hold = None;
    Section::new("batch.last", words.last_run.as_str()).show(ui, cx, |ui, cx| {
        counted(ui, if last.new { words.run_added.as_str() } else { words.run_changed.as_str() }, last.changed);
        counted(ui, words.run_skipped.as_str(), last.skipped.len());
        if last.skipped.is_empty() {
            return;
        }
        long_list(ui, "batch.skipped", SEEN * part::row(), last.skipped.len(), |ui, nth| {
            let Some(skipped) = last.skipped.get(nth) else { return };
            let there = cx.view.doc.font.glyph(&skipped.glyph).is_some();
            let brief = skipped.brief(words);
            let (response, turn) = Row::new(nth, &skipped.glyph).quiet(&brief).on(there && cx.glyph == skipped.glyph).off(!there).show(ui);
            let _ = response.on_hover_text(skipped.lines(words).join("\n"));
            if matches!(turn, Some(RowTurn::Press(_) | RowTurn::Open)) {
                hold = Some(&skipped.glyph);
            }
        });
    });
    if fresh {
        let all = Rect::from_min_max(top, pos2(ui.max_rect().right(), ui.cursor().top()));
        ui.scroll_to_rect_animation(all, None, egui::style::ScrollAnimation::none());
    }
    if let Some(name) = hold {
        cx.hold(name);
    }
}

/// What the new glyphs are. Gives what was entered as a suffix and cannot be one.
fn made(ui: &mut Ui, recipe: &mut Recipe, em: f64, begun: &mut Option<f64>, words: &BatchWords) -> Option<String> {
    let now = match &recipe.make {
        Make::Same => return None,
        Make::New { .. } => New::Copies,
        Make::SmallCaps { .. } => New::SmallCaps,
        Make::Small { .. } => New::Scripts,
    };
    let kinds = [
        Choice::new(New::Copies, words.copies.as_str()),
        Choice::new(New::SmallCaps, words.small_caps.as_str()),
        Choice::new(New::Scripts, words.scripts.as_str()),
    ];
    let rect = row(ui, words.kind.as_str());
    match List::new(words.kind.as_str(), Some(&now), &kinds).show(ui, rect) {
        Some(New::Copies) => recipe.make = Make::copies(),
        Some(New::SmallCaps) => recipe.make = Make::small_caps(),
        Some(New::Scripts) => recipe.make = Make::scripts(),
        None => {}
    }
    let mut bad = None;
    match &mut recipe.make {
        Make::Same => {}
        Make::New { ending } => bad = suffix(ui, ending, words),
        Make::SmallCaps { ending, height, symbols } => {
            bad = suffix(ui, ending, words);
            let rect = row(ui, words.height.as_str());
            // The slot is where the reset of a slider stands.
            let slot = Rect::from_center_size(pos2(rect.right() + part::OUT - part::slot() / 2.0, rect.center().y), vec2(part::slot(), part::slot()));
            let field = Rect::from_min_max(rect.min, pos2(slot.left() - part::XS, rect.bottom()));
            let [slot, field] = [slot, field].map(|at| way::Way::of(rect).rect(at));
            let from = if height.is_none() { words.x_height.as_str() } else { "" };
            let turn = Number::new(words.height.as_str(), *height).range(1.0..=10_000.0).from(from).show(ui, field);
            if turn.is_some() {
                let mut value = height.unwrap_or_default();
                turned(&mut value, turn, begun);
                *height = Some(value).filter(|v| *v > 0.0);
            }
            if IconButton::new(Icon::Reset, words.reset.as_str()).off(height.is_none()).show(ui, slot).clicked() {
                *height = None;
            }
            if let Some(on) = check(ui, words.symbols.as_str(), Some(*symbols), false) {
                *symbols = on;
            }
        }
        Make::Small { size, stems, sets } => {
            for (name, value, most) in [(&words.size, size, 100.0), (&words.stem_width, stems, 300.0)] {
                let rect = row(ui, name.as_str());
                let turn = Number::new(name.as_str(), Some(*value)).range(5.0..=most).unit("%").show(ui, rect);
                turned(value, turn, begun);
            }
            let shown: Vec<(&str, bool)> = sets.iter().map(|set| (set.feature.as_str(), set.on)).collect();
            let pressed = chips(ui, &shown);
            if let Some(set) = pressed.and_then(|nth| sets.get_mut(nth)) {
                set.on = !set.on;
            }
            for set in sets.iter_mut().filter(|set| set.on) {
                let name = words.shift.fill(&[("suffix", set.ending.as_str())]);
                let mut field = row(ui, &set.ending);
                // The numerators follow the figures until a number is typed, and again after Reset.
                if set.feature == "numr" {
                    let slot = Rect::from_center_size(
                        pos2(field.right() + part::OUT - part::slot() / 2.0, field.center().y),
                        vec2(part::slot(), part::slot()),
                    );
                    let way = way::Way::of(field);
                    field = way.rect(Rect::from_min_max(field.min, pos2(slot.left() - part::XS, field.bottom())));
                    if IconButton::new(Icon::Reset, words.reset.as_str()).off(set.up.is_none()).show(ui, way.rect(slot)).clicked() {
                        set.up = None;
                    }
                }
                let units = set.up.map(|up| (up * em / 1000.0).round());
                let from = if units.is_none() { words.figures.as_str() } else { "" };
                let turn = Number::new(&name, units).from(from).show(ui, field);
                if turn.is_some() {
                    let mut value = units.unwrap_or_default();
                    turned(&mut value, turn, begun);
                    set.up = Some(value * 1000.0 / em);
                }
            }
        }
    }
    // The engine draws these two again in place; copies that are there stay as they are.
    if matches!(recipe.make, Make::SmallCaps { .. } | Make::Small { .. })
        && let Some(on) = check(ui, words.replace.as_str(), Some(recipe.again), false)
    {
        recipe.again = on;
    }
    bad
}

/// The field for a suffix. Gives what was entered when it cannot be one; the suffix stays then.
fn suffix(ui: &mut Ui, ending: &mut String, words: &BatchWords) -> Option<String> {
    let rect = row(ui, words.suffix.as_str());
    let entered = Text::new(words.suffix.as_str(), Some(ending.as_str())).choices(&SUFFIXES).show(ui, rect)?;
    match ending_of(&entered) {
        Some(good) => {
            *ending = good;
            None
        }
        None => Some(entered),
    }
}

/// The bottom row: `button`, and what goes on at the other end: how far the run is, or that the glyphs are still looked for.
/// Gives whether the button was pressed.
fn below(ui: &mut Ui, left: &str, button: Button<'_>) -> bool {
    let line = ui.available_rect_before_wrap();
    let way = way::Way::of(line);
    let right = line.right() - part::S;
    let wide = button.width(ui).min((right - line.left() - part::S).max(0.0));
    let rect = Rect::from_center_size(pos2(right - wide / 2.0, line.center().y), vec2(wide, part::field()));
    let room = Rect::from_min_max(pos2(line.left() + part::SIDE, line.top()), pos2(rect.left() - part::S, line.bottom()));
    if !left.is_empty() && room.width() > 0.0 {
        let room = way.rect(room);
        let response = ui.interact(room, ui.scope_id().with("batch.goes on"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, left));
        lay_line(ui, room.left_center(), left, font(part::TEXT), Look::of(ui).quiet, room.width());
    }
    button.show(ui, way.rect(rect)).clicked()
}

/// The recipe among the work this computer keeps.
pub const WORK: &str = "edit.batch";

impl State {
    pub fn work(&self) -> (&'static str, Value) {
        (WORK, self.batch.kept())
    }
}

#[cfg(test)]
mod tests;
