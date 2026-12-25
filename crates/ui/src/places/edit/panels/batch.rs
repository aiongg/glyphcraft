//! The panel Batch Edit (card B1): the same steps for many glyphs. The recipe, its run and its file are in
//! [`crate::places::change`], the view of the glyphs over the canvas in [`view`].

mod view;

use craft::ui::runtime::env::Env;
use craft_ext::ui::runtime::shown::{is_recent, passes};
use egui::{Align2, Rect, Ui, ViewportId, pos2, vec2};
use serde_json::Value;

use super::super::Edit;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::change::recipe::{Make, Recipe, ending_of};
use crate::places::change::skipped::Report;
use crate::places::change::steps::{Kind, MAX_STEPS, Step, Way};
use crate::places::change::{Batch, BatchWords, File, Who};
use crate::places::kit::panel::{
    Button, Choice, HeadIcon, IconButton, List, MenuRow, Number, Row, RowTurn, Section, Segment, Slider, Text, Turn, body_and_foot, check, chips,
    long_list, menu, one, pair, row, segments, sides,
};
use crate::places::kit::{Icon, say, way};
use crate::places::shared::letters::LetterWords;
use crate::places::tokens::{Look, font, part};

pub const DEF: PanelDef =
    PanelDef::new("edit.batch", |w| &w.edit_batch, |w| &w.edit_batch_for, "batch", Stands::Dock, Body::Own(show)).menu(rows, picked);

/// The rows of the panel's menu.
const SAVE: &str = "batch.save";
const OPEN: &str = "batch.open";
/// The suffixes behind the chevron.
const SUFFIXES: [&str; 3] = [".alt", ".ss01", ".sc"];
/// So many skipped glyphs show without scrolling.
const SEEN: f32 = 8.0;

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {
    pub batch: Batch,
    /// What the number that is dragged was before.
    begun: Option<f64>,
    /// The pass the panel showed in last, and where it stood then, in which window.
    seen: u64,
    stood: Option<(ViewportId, Rect)>,
    view: view::Show,
}

impl State {
    /// Somebody comes to the panel: the view opens as soon as the panel shows, also when it is there already.
    pub fn ask(&mut self) {
        self.view.ask();
    }

    /// Adds a step that scales, unless one that scales, slants or moves is there, and has the view open.
    pub fn offer_transform(&mut self) {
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
    vec![MenuRow::new(SAVE, words.save_row.as_str()).off(empty), MenuRow::new(OPEN, words.open_row.as_str())]
}

fn picked(edit: &mut Edit, id: &'static str, cx: &mut PlaceCx<'_>) {
    edit.panels.batch.batch.ask_file(if id == SAVE { File::Save } else { File::Open });
    if let Some(ctx) = &cx.old_window().window {
        ctx.request_repaint();
    }
}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let State { batch, begun, seen, stood, .. } = &mut edit.panels.batch;
    let words = Env::of(ui).words::<BatchWords>();
    if !is_recent(ui.ctx(), *seen) {
        batch.shown_again();
    }
    *seen = passes(ui.ctx());
    *stood = Some((ui.ctx().viewport_id(), ui.max_rect()));
    batch.tend(ui, cx);
    batch.list(cx);
    let mut recipe = batch.recipe().clone();
    let (going, ready, last) = (batch.progress(), batch.can_go(), batch.report(&cx.view.doc.font));
    let fresh = last.is_some() && batch.take_unseen();
    let count = batch.count();
    let does = if recipe.makes_new() { &words.add } else { &words.change };
    let label = does.text(count as u64, &Tongue::of(ui).count(count));
    let body = |ui: &mut Ui| {
        let who = which(ui, cx, batch, &mut recipe, &words);
        steps(ui, cx, &mut recipe, begun, &words);
        result(ui, cx, batch, &mut recipe, begun, &words);
        if let Some(last) = &last {
            last_run(ui, cx, last, fresh, &words);
        }
        who
    };
    let (who, pressed) = body_and_foot(ui, "edit.batch", body, |ui| below(ui, going, &label, ready, &words));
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

/// Which glyphs change, and in which masters. Gives another choice of glyphs.
fn which(ui: &mut Ui, cx: &PlaceCx<'_>, batch: &Batch, recipe: &mut Recipe, words: &BatchWords) -> Option<Who> {
    let kinds = Env::of(ui).words::<LetterWords>();
    let doc = &cx.view.doc;
    let mut glyphs = vec![
        Choice::new(Who::Selected, words.selected.as_str()),
        Choice::new(Who::All, words.all.as_str()).note(cx.app.tongue.count(doc.order.letters().count())),
    ];
    glyphs.extend(
        doc.order.sections.iter().map(|(kind, range)| Choice::new(Who::Kind(*kind), kinds.kind(*kind)).note(cx.app.tongue.count(range.len()))),
    );
    glyphs.extend(batch.own_sets().map(|(path, name, count)| Choice::new(Who::Own(path.clone()), name).note(cx.app.tongue.count(count))));
    let several = doc.font.masters.len() > 1 && !recipe.makes_new();
    let held = cx.view.weight().and_then(|w| w.nearest()).filter(|_| several);
    let held = held.and_then(|id| doc.font.masters.iter().find(|m| m.id == id)).map(|m| doc.font.master_name(m).to_string());
    ui.add_space(part::M);
    Section::bare(ui, "batch.glyphs", |ui| {
        let rect = row(ui, words.glyphs.as_str());
        let who = List::new(words.glyphs.as_str(), Some(&batch.who), &glyphs).show(ui, rect);
        if let Some(held) = held {
            let masters = [Choice::new(false, words.all_masters.as_str()), Choice::new(true, held)];
            let rect = row(ui, words.masters.as_str());
            if let Some(one) = List::new(words.masters.as_str(), Some(&recipe.one_weight), &masters).show(ui, rect) {
                recipe.one_weight = one;
            }
        }
        who
    })
}

/// The steps, a section each, and the button that adds one.
fn steps(ui: &mut Ui, cx: &mut PlaceCx<'_>, recipe: &mut Recipe, begun: &mut Option<f64>, words: &BatchWords) {
    let em = cx.view.em();
    let mut gone = None;
    for (nth, step) in recipe.steps.iter_mut().enumerate() {
        let trash = HeadIcon::new("delete", Icon::Trash, words.delete_step.as_str());
        let section = Section::new(step.kind.id(), step.kind.title(words)).empty(step.kind.bare()).icon(trash);
        let pressed = ui.push_id(("batch.step", nth), |ui| section.show(ui, cx, |ui, _| fields(ui, step, em, begun, words))).inner;
        if pressed.is_some() {
            gone = Some(nth);
        }
    }
    if let Some(nth) = gone.filter(|nth| *nth < recipe.steps.len()) {
        recipe.steps.remove(nth);
    }
    let above = ui.allocate_space(vec2(ui.available_width(), part::L)).1;
    ui.painter().hline(above.x_range(), above.top() + 0.5, Look::of(ui).rule());
    let mut kinds: Vec<MenuRow> = Kind::ALL.iter().map(|kind| MenuRow::new(kind.id(), kind.title(words))).collect();
    kinds.insert(Kind::USUAL.min(kinds.len()), MenuRow::Line);
    let added = Section::bare(ui, "batch.add", |ui| {
        let rect = one(ui);
        let button = Button::new(words.add_step.as_str()).icon(Icon::Plus).off(recipe.steps.len() >= MAX_STEPS).show(ui, rect);
        menu(ui, &button, words.add_step.as_str(), &kinds)
    });
    if let Some(kind) = added.and_then(Kind::of) {
        let width = cx.view.get(&cx.glyph).width;
        recipe.steps.push(Step::neutral(kind, if width > 0.0 { width } else { em / 2.0 }));
    }
}

/// The numbers of a step.
fn fields(ui: &mut Ui, step: &mut Step, em: f64, begun: &mut Option<f64>, words: &BatchWords) {
    if let Some(((low, high), log)) = step.kind.track(step.way, em) {
        let unit = match (step.kind, step.way) {
            (Kind::Size | Kind::Width, _) | (Kind::Thickness, Way::Percent) => "%",
            (Kind::Slant, _) => "°",
            _ => "",
        };
        // A recipe from a file can go farther than the track.
        let number = Number::new(words.amount.as_str(), Some(step.a)).range(low.min(step.a)..=high.max(step.a)).unit(unit);
        let slider = Slider::new(number).usual(Step::neutral(step.kind, 0.0).a, words.reset.as_str());
        let turn = if log { slider.log() } else { slider }.show(ui);
        turned(&mut step.a, turn, begun);
    }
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

/// Whether the glyphs themselves change or new ones are made, and which.
fn result(ui: &mut Ui, cx: &mut PlaceCx<'_>, batch: &Batch, recipe: &mut Recipe, begun: &mut Option<f64>, words: &BatchWords) {
    let em = cx.view.em();
    let mut bad = None;
    Section::new("batch.result", words.result.as_str()).show(ui, cx, |ui, _| {
        let ways = [Segment::words(false, words.change_glyphs.as_str()), Segment::words(true, words.new_glyphs.as_str())];
        let rect = one(ui);
        match segments(ui, rect, Some(recipe.makes_new()), &ways) {
            Some(true) => recipe.make = Make::copies(),
            Some(false) => recipe.make = Make::Same,
            None => {}
        }
        bad = made(ui, recipe, em, begun, words);
        for (why, count) in batch.beside() {
            counted(ui, why.words(words), count);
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

/// The bottom row: the button that carries the recipe out, or how far the run is and the one that stops it.
fn below(ui: &mut Ui, going: Option<f32>, label: &str, ready: bool, words: &BatchWords) -> Option<Pressed> {
    let line = ui.available_rect_before_wrap();
    let way = way::Way::of(line);
    let button = if let Some(done) = going {
        let text = format!("{:.0} %", (done * 100.0).floor());
        let at = way.pos(pos2(line.left() + part::SIDE, line.center().y));
        say(ui, at, way.anchor(Align2::LEFT_CENTER), &text, font(part::TEXT), Look::of(ui).quiet);
        Button::new(words.stop.as_str())
    } else {
        Button::new(label).main().off(!ready)
    };
    let right = line.right() - part::S;
    let wide = button.width(ui).min((right - line.left() - part::S).max(0.0));
    let rect = Rect::from_center_size(pos2(right - wide / 2.0, line.center().y), vec2(wide, part::field()));
    button.show(ui, way.rect(rect)).clicked().then_some(if going.is_some() { Pressed::Stop } else { Pressed::Go })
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
