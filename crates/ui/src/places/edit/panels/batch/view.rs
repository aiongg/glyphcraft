//! The view of Batch Edit over the canvas: every glyph the recipe is for, as the button would leave it. It draws the font of
//! the trial run ([`Batch::tried`]), so that it can't differ from what the button does. A press on a glyph leaves it out, or
//! takes it in where the steps have it off at first.
//!
//! While the view is open no key and no command of the canvas reaches the glyph under it ([`crate::places::Place::covers`]).

use std::collections::{HashMap, HashSet};
use std::ops::{Range, RangeInclusive};
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{Affine, BezPath, PathEl, Point};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft_ext::ui::runtime::shown::is_recent;
use egui::{
    Align, Align2, Color32, CursorIcon, Layout, Painter, Pos2, Rect, Response, Role, ScrollArea, Sense, Ui, ViewportId, WidgetInfo, pos2, vec2,
};
use glyphcraft_engine::pathops;
use serde_json::json;

use super::super::super::{Canvas, Edit};
use super::{DEF, State};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::change::plan::{Group, Section};
use crate::places::change::recipe::{Pair, Recipe};
use crate::places::change::skipped::Skipped;
use crate::places::change::steps::{Kind, PATTERNS};
use crate::places::change::{Batch, BatchWords, Who};
use crate::places::kit::panel::{self, Choice, IconButton, List, Number, Segment, Slider, Turn};
use crate::places::kit::text::lay_in;
use crate::places::kit::{self, Icon, Way, icon, say};
use crate::places::shared::cell::{self, Cell};
use crate::places::shared::doc::Doc;
use crate::places::shared::grid::{AROUND, GAP, Grid, NAME};
use crate::places::shared::ink::Ink;
use crate::places::shared::line::{Line, Stage};
use crate::places::shared::order::{Flow, Kind as Letter};
use crate::places::shared::pan;
use crate::places::shared::store::{Drawn, View};
use crate::places::tokens::{Look, bold, font, part, size};

/// The heights of the bar and of a line of words between the cells; the widths of the slider with its field and of the list
/// of texts.
const BAR: f32 = 40.0;
const HEAD: f32 = 34.0;
const SLIDER: f32 = 172.0;
const LIST: f32 = 240.0;
/// The least width of the list of texts, and of the view beside a panel that stands over the canvas.
const LEAST_LIST: f32 = 96.0;
const LEAST: f32 = 240.0;
/// The size of the glyphs: as the view opens, and the least and the largest.
const SIZE: f64 = 72.0;
const SIZES: RangeInclusive<f64> = 36.0..=256.0;
/// The sizes behind the field of the slider.
const COMMON: [f64; 6] = [36.0, 48.0, 72.0, 96.0, 144.0, 256.0];
/// The text before the change is so large, of the size of the text after it; the heights of its row and of the one of the text
/// after it, of that size; and where the baseline stands in a row, of its height.
const BEFORE: f32 = 0.5;
const ROW_BEFORE: f32 = 0.65;
const ROW: f32 = 1.45;
const BASE: f32 = 0.74;
/// Most letters of a text that show, and most signs of a text in the list.
const LETTERS: usize = 2_000;
const SIGNS: usize = 48;
/// So many parts of outlines are compared in one pass, one glyph at least; one with more shows without colors.
const PER_PASS: usize = 1_500;
const MOST: usize = 20_000;
/// So many shapes are kept that two forms of a glyph have in common.
const KEPT: usize = 20_000;
/// So many passes after one came back to Edit the panel may take to be drawn: beside its icon it stands over the canvas and
/// comes after it.
const BACK: u8 = 4;
/// Two places closer than this, in font units, are the same.
const SAME: f64 = 1e-6;

/// How the glyphs stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Form {
    #[default]
    Grid,
    Text,
}

/// The view while it is open: how many runs had landed when it opened, and the font it opened for.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Began {
    landed: u64,
    doc: u64,
}

/// What the view keeps from pass to pass.
pub struct Show {
    open: Option<Began>,
    /// Whether the panel showed in the pass before; `None` before the first one, so that a panel that is there from the start
    /// with a recipe that was kept does not cover the canvas.
    showed: Option<bool>,
    /// The passes left of [`BACK`].
    back: u8,
    /// What the panel was set to in the pass before.
    was: Option<(Recipe, Who)>,
    /// Something led to the panel with a step.
    asked: bool,
    form: Form,
    /// What is added and what is gone have colors.
    changes: bool,
    size: f64,
    /// The size before a drag.
    sized: f64,
    /// The sample text; `None` for the line in use.
    sample: Option<String>,
    shared: Shared,
}

impl Default for Show {
    fn default() -> Self {
        Show {
            open: None,
            showed: None,
            back: 0,
            was: None,
            asked: false,
            form: Form::Grid,
            changes: true,
            size: SIZE,
            sized: SIZE,
            sample: None,
            shared: Shared::default(),
        }
    }
}

/// Whether there is something to look at: a step, or glyphs that are made.
fn does(recipe: &Recipe) -> bool {
    !recipe.steps.is_empty() || recipe.makes_new()
}

/// `size` between the least and the largest one.
fn within(size: f64) -> f64 {
    size.max(*SIZES.start()).min(*SIZES.end())
}

fn part_of<R>(ui: &mut Ui, rect: Rect, name: &'static str, add: impl FnOnce(&mut Ui) -> R) -> R {
    kit::part(ui, rect, name, Layout::top_down(Align::Min), add)
}

/// The room of `whole` beside the panel, which stands over the canvas while its column shows icons. `stood`: its window and
/// where it was drawn last.
fn beside(ui: &Ui, whole: Rect, stood: Option<(ViewportId, Rect)>) -> Rect {
    let over = |(window, panel): &(ViewportId, Rect)| *window == ui.ctx().viewport_id() && panel.intersects(whole.shrink(1.0));
    let Some((_, panel)) = stood.filter(over) else { return whole };
    let (left, right) = (panel.left() - part::S - whole.left(), whole.right() - panel.right() - part::S);
    if left.max(right) < LEAST {
        whole
    } else if left >= right {
        whole.with_max_x(panel.left() - part::S)
    } else {
        whole.with_min_x(panel.right() + part::S)
    }
}

impl State {
    /// The recipe this computer keeps. It is nobody's change, so the view stays as it is.
    pub fn take_kept(&mut self, value: &serde_json::Value) {
        self.batch.take_kept(value);
        self.view.was = None;
    }

    /// Whether the view lies over the canvas.
    pub fn covers(&self) -> bool {
        self.view.open.is_some()
    }

    /// Closes the view alone. Every glyph takes part again. `true` when it was open.
    pub fn close_view(&mut self) -> bool {
        if self.view.open.take().is_none() {
            return false;
        }
        self.batch.turned.clear();
        self.batch.end_trial();
        self.view.shared = Shared::default();
        true
    }

    /// Another place shows now: the view closes. Coming back is not opening the panel, so it stays closed.
    pub fn hidden(&mut self) {
        self.close_view();
        self.batch.end_trial();
        self.view.back = BACK;
    }

    /// Closes the view and the panel; the font stays as it is.
    pub fn leave(&mut self, cx: &mut PlaceCx<'_>) {
        if self.close_view() {
            cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": DEF.id, "show": false })));
        }
    }

    /// The glyphs `factor` times as large; without one as large as at first.
    pub fn zoom(&mut self, factor: Option<f32>) {
        self.view.zoom(factor);
    }

    /// Opens and closes the view as a pass begins. `large`: another view was opened over the canvas. Gives whether this one
    /// opened now.
    fn turn(&mut self, ui: &Ui, large: bool, cx: &mut PlaceCx<'_>) -> bool {
        // The panels are those of the first side: beside it nobody could change this recipe.
        let drawn = is_recent(ui.ctx(), self.seen);
        let window = &cx.old_window().view;
        let stands = window.panel_in_front(DEF.panel()) || (drawn && window.panel_beside_icon(DEF.panel()));
        let there = !cx.second && stands;
        let view = &mut self.view;
        let waits = !there && !cx.second && view.back > 0 && view.showed == Some(true);
        view.back = if there { 0 } else { view.back.saturating_sub(1) };
        if waits {
            ui.ctx().request_repaint();
        }
        let shows = there || waits;
        if cx.second {
            view.asked = false;
        }
        let showed = view.showed.replace(shows);
        let came = showed == Some(false);
        // The panel closed: a step that a command brought goes with it. One that comes before the panel shows waits for it.
        if showed == Some(true) && !shows {
            self.batch.end_lead();
        }
        let now = (self.batch.recipe().clone(), self.batch.who.clone());
        let does = does(&now.0);
        let turned = view.was.as_ref().is_some_and(|was| *was != now);
        let asked = shows && std::mem::take(&mut view.asked);
        let began = Began { landed: self.batch.landed(), doc: cx.view.doc.id };
        let Some(open) = view.open else {
            if shows && does && (came || turned || asked) {
                view.begin(&now.0, began);
            }
            view.was = Some(now);
            return view.open.is_some();
        };
        view.was = Some(now);
        if !shows || !does || large || open.doc != began.doc {
            self.close_view();
        } else if open.landed != began.landed {
            // The glyphs that were skipped stand in the panel: it stays for them.
            if self.batch.passed_by() {
                self.close_view();
            } else {
                self.leave(cx);
            }
        }
        false
    }
}

impl Edit {
    /// Opens and closes the view, and draws it over the whole room of `ui`. `true` while it lies over the canvas.
    pub fn batch_view(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) -> bool {
        let large = self.large_groups().is_some();
        if self.panels.batch.turn(ui, large, cx)
            && let Some(kern) = self.large_groups()
        {
            kern.close_large();
        }
        if !self.panels.batch.covers() {
            return false;
        }
        let Edit { panels, canvas, text_panel, .. } = self;
        let State { batch, view, stood, .. } = &mut panels.batch;
        let words = Env::of(ui).words::<BatchWords>();
        batch.list(cx);
        batch.try_out(cx);
        if batch.recipe().makes_new() {
            view.form = Form::Grid;
        }

        let look = Look::of(ui);
        let whole = ui.max_rect();
        // Nothing under the view takes a press or the wheel.
        let _ = ui.interact(whole, cx.slot.with("batch view"), Sense::click_and_drag());
        ui.painter().rect_filled(whole, 0.0, look.paper);
        let room = beside(ui, whole, *stood);
        let bar = Rect::from_min_size(room.min, vec2(room.width(), BAR.min(room.height())));
        ui.painter().rect_filled(bar, 0.0, look.pane);
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, look.rule());
        let used = line_in_use(canvas);
        let samples = text_panel.samples(cx);
        let closes = part_of(ui, bar, "batch view bar", |ui| view.bar(ui, batch, used.is_empty(), &samples, &words));
        let middle = Rect::from_min_max(pos2(room.left(), bar.bottom()), room.max);
        if let Some(by) = pan::pinch(ui, middle) {
            view.zoom(Some(by));
        }
        view.shared.begin();
        let pressed = part_of(ui, middle, "batch view glyphs", |ui| {
            let shows = Shows::new(ui, batch, cx, &words);
            match view.form {
                Form::Grid => view.grid(ui, &shows, cx),
                Form::Text => {
                    let lines = match view.sample.as_ref().or_else(|| samples.first().filter(|_| used.is_empty())) {
                        Some(text) => vec![sample(&cx.view.doc, text)],
                        None => used,
                    };
                    view.text(ui, &shows, &lines, cx).map(Switch::Glyph)
                }
            }
        });
        match pressed {
            Some(Switch::Glyph(name)) => batch.turn(&name),
            Some(Switch::Group(group)) => batch.turn_group(group),
            None => {}
        }
        if batch.fulfil() || view.shared.waits {
            ui.ctx().request_repaint();
        }
        if closes {
            panels.batch.leave(cx);
        }
        true
    }
}

/// A row of letters, as they stand from left to right.
struct Letters {
    names: Vec<Arc<str>>,
    /// It is read from right to left.
    to_left: bool,
}

/// The lines of the text in use, as the canvas has them.
fn line_in_use(canvas: &Canvas) -> Vec<Letters> {
    let Some((id, _)) = canvas.line_in_use() else { return Vec::new() };
    let mut left = LETTERS;
    let mut lines = Vec::new();
    for line in canvas.laid.lines.iter().filter(|line| line.text == id) {
        let own = line.letters.iter().filter(|l| l.missing.is_none() && l.on.is_none() && !l.is_around() && !l.name.is_empty());
        let names: Vec<Arc<str>> = own.map(|l| Arc::clone(&l.name)).take(left).collect();
        left -= names.len().min(left);
        if !names.is_empty() {
            lines.push(Letters { names, to_left: line.to_left });
        }
    }
    lines
}

fn sample(doc: &Doc, text: &str) -> Letters {
    let mut names = doc.letters(text);
    names.truncate(LETTERS);
    let flow = names.iter().filter_map(|name| doc.order.entry(name)).map(|entry| entry.flow).find(|flow| *flow != Flow::Either);
    let to_left = flow == Some(Flow::ToLeft);
    if to_left {
        names.reverse();
    }
    Letters { names, to_left }
}

/// What a press in the view switches.
enum Switch {
    Glyph(Arc<str>),
    Group(Group),
}

/// Glyphs that stand together in the grid, by their places in the list.
struct Block<'a> {
    /// What stands over them, and the section it switches; `None` for those that take part from the start.
    head: Option<(&'a str, &'a Section)>,
    range: Range<usize>,
}

impl Block<'_> {
    /// How high the line over the glyphs is.
    fn over(&self) -> f32 {
        if self.head.is_some() { HEAD } else { 0.0 }
    }
}

/// What a pass draws.
struct Shows<'a> {
    words: &'a BatchWords,
    all: Rc<Vec<Pair>>,
    /// The groups `all` stands in.
    sections: Rc<Vec<Section>>,
    skipped: Rc<Vec<Skipped>>,
    batch: &'a Batch,
    /// The font as the steps leave it; `None` until the first run ended.
    tried: Option<View>,
    /// What stands over the glyphs.
    says: Option<(String, Color32)>,
}

impl<'a> Shows<'a> {
    fn new(ui: &Ui, batch: &'a Batch, cx: &PlaceCx<'_>, words: &'a BatchWords) -> Shows<'a> {
        let (look, all) = (Look::of(ui), batch.all());
        let says = if let Some(why) = batch.refusal() {
            Some((plain_text::refusal(&Tongue::of(ui), why, Some(&cx.view.doc.font)), look.bad))
        } else if let Some(name) = batch.lacks() {
            Some((words.lacking.fill(&[("glyph", name)]), look.bad))
        } else if all.is_empty() && batch.waits() {
            Some((words.not_drawn.fill(&[("glyphs", PATTERNS.join(", ").as_str())]), look.quiet))
        } else if all.is_empty() {
            // Until the engine answers, nobody knows that there are none.
            let words = if batch.asks() { &words.searching } else { &words.no_glyphs };
            Some((words.as_str().to_string(), look.quiet))
        } else {
            None
        };
        Shows { words, all, sections: batch.sections(), skipped: batch.skipped(), batch, tried: batch.tried(), says }
    }

    /// The glyphs as they stand in the grid. Those that are made follow the others that take part without a break.
    fn blocks(&self) -> Vec<Block<'_>> {
        let mut blocks: Vec<Block<'_>> = Vec::new();
        for section in self.sections.iter() {
            let head = section.group.title(self.words).map(|title| (title, section));
            match blocks.last_mut() {
                Some(last) if head.is_none() && last.head.is_none() => last.range.end = section.range.end,
                _ => blocks.push(Block { head, range: section.range.clone() }),
            }
        }
        blocks
    }

    /// How high the words over the glyphs are.
    fn top(&self) -> f32 {
        if self.says.is_some() { HEAD } else { 0.0 }
    }

    /// Writes them in a line that begins at `corner`.
    fn say(&self, ui: &Ui, way: Way, corner: Pos2, wide: f32) {
        if let Some((words, colour)) = &self.says {
            let line = lay_in(ui.painter(), words, font(part::TEXT), *colour, wide - 2.0 * part::S);
            let at = Rect::from_min_size(pos2(corner.x + part::S, corner.y + (HEAD - line.size().y) / 2.0), line.size());
            ui.painter().galley(way.rect(at).min, line, *colour);
        }
    }

    fn is_out(&self, name: &str) -> bool {
        !self.batch.takes_part(name)
    }

    /// `response` with the reasons why the steps leave `name` as it is.
    fn told(&self, response: Response, name: &str) -> Response {
        let left = self.batch.untouched().iter().filter(|_| response.hovered()).find(|left| &*left.glyph == name);
        match left {
            Some(left) => {
                let left = left.drawn(&Tongue::of_ctx(&response.ctx));
                response.on_hover_text(left.lines(self.words).join("\n"))
            }
            None => response,
        }
    }
}

impl Show {
    /// Opens. Spacing can't be judged in single cells, so a recipe that changes it begins with a text.
    fn begin(&mut self, recipe: &Recipe, began: Began) {
        let spaces = recipe.steps.iter().any(|step| matches!(step.kind, Kind::Sides | Kind::Space | Kind::OneWidth));
        self.form = if spaces && !recipe.makes_new() { Form::Text } else { Form::Grid };
        self.open = Some(began);
    }

    /// Something leads to the panel: the view opens as soon as the panel shows.
    pub fn ask(&mut self) {
        self.asked = true;
    }

    fn zoom(&mut self, factor: Option<f32>) {
        self.size = factor.map_or(SIZE, |factor| within(self.size * f64::from(factor)));
    }

    /// The bar. `true` when the view is to close. `empty`: no line is in use, or it has no letters.
    fn bar(&mut self, ui: &mut Ui, batch: &Batch, empty: bool, samples: &[String], words: &BatchWords) -> bool {
        let line = ui.max_rect().shrink2(vec2(part::M, 0.0));
        let way = Way::of(line);
        let at = |left: f32, wide: f32, high: f32| Rect::from_min_size(pos2(left, line.center().y - high / 2.0), vec2(wide, high));
        let close = at(line.right() - part::icon(), part::icon(), part::icon());
        let closes = IconButton::new(Icon::Close, words.close_view.as_str()).key("Esc").show(ui, way.rect(close)).clicked();
        let compare = at(close.left() - part::XS - part::icon(), part::icon(), part::icon());
        if IconButton::new(Icon::Compare, words.show_changes.as_str()).on(self.changes).show(ui, way.rect(compare)).clicked() {
            self.changes = !self.changes;
        }

        let forms = [(Form::Grid, &words.view_grid), (Form::Text, &words.view_text)];
        let widest = forms.iter().map(|(_, words)| panel::Button::new(words.as_str()).width(ui)).fold(0.0, f32::max);
        let segments = at(line.left(), 2.0 * widest, part::field());
        let new = batch.recipe().makes_new();
        let choices = forms.map(|(form, words)| Segment::words(form, words.as_str()).off(new && form == Form::Text));
        if let Some(form) = panel::segments(ui, way.rect(segments), Some(self.form), &choices) {
            self.form = form;
        }

        let (left, mut right) = (segments.right() + part::L, compare.left() - part::L);
        // The button that resets it stands out over its end.
        let slider = at(right - part::OUT - SLIDER, SLIDER, part::field());
        if slider.left() >= left {
            right = slider.left() - part::L;
            let number = Number::new(words.glyph_size.as_str(), Some(self.size)).range(SIZES).decimals(0).common(&COMMON);
            match Slider::new(number).usual(SIZE, words.reset.as_str()).log().show_in(ui, way.rect(slider)) {
                Some(Turn::Begin) => self.sized = self.size,
                Some(Turn::Back) => self.size = self.sized,
                Some(Turn::To(size) | Turn::Done(size) | Turn::Put(size)) => self.size = within(size),
                None => {}
            }
        }
        if self.form == Form::Text && right - left >= LEAST_LIST {
            let mut texts = vec![Choice::new(None, words.line_in_use.as_str()).off(empty)];
            texts.extend(samples.iter().map(|text| Choice::new(Some(text.clone()), shortened(text))));
            let now = self.sample.clone().or_else(|| samples.first().filter(|_| empty).cloned());
            let list = at(left, (right - left).min(LIST), part::field());
            if let Some(text) = List::new(words.sample_text.as_str(), Some(&now), &texts).show(ui, way.rect(list)) {
                self.sample = text;
            }
        }
        closes
    }

    // ── Grid ──

    /// Every glyph in a cell, group by group, and under them the ones nothing can come of. Gives what was pressed.
    fn grid(&mut self, ui: &mut Ui, shows: &Shows<'_>, cx: &PlaceCx<'_>) -> Option<Switch> {
        let grid = Grid::new(self.size as f32, ui.available_width());
        let blocks = shows.blocks();
        let high = |block: &Block<'_>| block.over() + grid.high(block.range.len());
        let own = shows.top() + blocks.iter().map(high).sum::<f32>();
        let others = if shows.skipped.is_empty() { 0.0 } else { HEAD + grid.high(shows.skipped.len()) };
        kit::bare_scroll(ui);
        let mut pressed = None;
        ScrollArea::vertical().id_salt("batch view grid").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
            let (way, corner) = (Way::of(ui.max_rect()), ui.max_rect().min + vec2(AROUND, AROUND));
            let wide = ui.max_rect().width() - 2.0 * AROUND;
            ui.set_height(own + others + 2.0 * AROUND);
            shows.say(ui, way, corner, wide);
            let in_view = |top: f32, count: usize| grid.seen(seen.top() - AROUND - top, seen.bottom() - AROUND - top, count);
            let mut top = shows.top();
            for block in &blocks {
                let first = top + block.over();
                if let Some((title, section)) = block.head {
                    let line = Rect::from_min_size(corner + vec2(0.0, top), vec2(wide, HEAD));
                    if group(ui, way, line, title, section).is_some_and(|response| response.clicked()) {
                        pressed = Some(Switch::Group(section.group));
                    }
                }
                let pairs = shows.all.get(block.range.clone()).unwrap_or_default();
                for nth in in_view(first, pairs.len()) {
                    let Some(pair) = pairs.get(nth) else { continue };
                    let rect = way.rect(grid.at(nth).translate(corner.to_vec2() + vec2(0.0, first)));
                    if self.cell(ui, shows, cx, pair, rect).clicked() {
                        pressed = Some(Switch::Glyph(Arc::clone(&pair.to)));
                    }
                }
                top += high(block);
            }
            if shows.skipped.is_empty() {
                return;
            }
            let look = Look::of(ui);
            let middle = corner.y + own + HEAD / 2.0;
            let (from, start) = (way.pos(pos2(corner.x + part::S, middle)), way.anchor(Align2::LEFT_CENTER));
            let title = way.rect(say(ui, from, start, shows.words.not_possible.as_str(), bold(part::TEXT), look.text));
            let count = Tongue::of(ui).count(shows.skipped.len());
            say(ui, way.pos(pos2(title.right() + part::M, middle)), start, &count, font(part::TEXT), look.quiet);
            for nth in in_view(own + HEAD, shows.skipped.len()) {
                let Some(skipped) = shows.skipped.get(nth) else { continue };
                let rect = way.rect(grid.at(nth).translate(corner.to_vec2() + vec2(0.0, own + HEAD)));
                let response = ui.interact(rect, ui.scope_id().with(("batch not possible", nth)), Sense::hover());
                response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &*skipped.glyph));
                cell::letter(ui.painter(), look, &cx.view, cx.ink, &skipped.glyph, self.stand(rect, cx), look.pale);
                below(ui.painter(), rect, &skipped.glyph, look.quiet);
                if response.hovered() {
                    let skipped = skipped.drawn(&Tongue::of(ui));
                    let _ = response.on_hover_text(skipped.lines(shows.words).join("\n"));
                }
            }
        });
        pressed
    }

    /// Where the glyph of a cell stands.
    fn stand(&self, rect: Rect, cx: &PlaceCx<'_>) -> Cell {
        let size = self.size as f32;
        let room = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - NAME)).shrink2(vec2(GAP, 0.0));
        Cell { room, base: room.center().y + size * 0.35, scale: size / cx.view.em() as f32 }
    }

    fn cell(&mut self, ui: &Ui, shows: &Shows<'_>, cx: &PlaceCx<'_>, pair: &Pair, rect: Rect) -> Response {
        let (look, out) = (Look::of(ui), shows.is_out(&pair.to));
        let response = ui.interact(rect, ui.scope_id().with(("batch cell", &*pair.to)), Sense::click());
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, !out, &*pair.to));
        if response.hovered() {
            ui.painter().rect_filled(rect, part::S, look.band);
        }
        let there = cx.view.doc.font.glyph(&pair.to).is_some();
        let stand = self.stand(rect, cx);
        let tried = shows.tried.as_ref().filter(|tried| !out && tried.doc.font.glyph(&pair.to).is_some());
        let after = tried.zip(cx.view.weight()).map(|(tried, weight)| tried.shown_at(weight, &pair.to));
        match after.filter(|(after, _)| after.bounds.is_some()) {
            Some((after, instead)) => {
                let (at, scale) = cell::stand(&after, stand, stand.room.height() / 6.0);
                if instead.is_some() {
                    cx.ink.letter(ui.painter(), &after, at, scale, look.pale);
                } else {
                    // Of a new glyph everything is added: it has no colors.
                    let before = there.then(|| cx.view.shown(&pair.to).0);
                    self.paint((ui.painter(), look, cx.ink), before.as_deref(), &after, at, scale);
                }
            }
            None => {
                // The steps leave nothing of it, or it is not worked out yet.
                let gone = tried.zip(cx.view.weight()).is_some_and(|(tried, weight)| tried.ready_at(weight, &pair.to));
                let colour = match (out, gone) {
                    (true, _) => look.between,
                    (_, true) => look.pale,
                    _ => look.ink,
                };
                if !gone || self.changes {
                    let name = if there { &pair.to } else { &pair.from };
                    cell::letter(ui.painter(), look, &cx.view, cx.ink, name, stand, colour);
                }
            }
        }
        let way = Way::of(rect);
        let middle = rect.left_top() + vec2(part::S, part::S) + vec2(part::BOX, part::BOX) / 2.0;
        panel::check_box(ui, way.pos(middle), &response, Some(!out), false, look.edge);
        if !there {
            let plus = Rect::from_min_size(rect.right_top() - vec2(size::icon() + part::XS, -part::XS), vec2(size::icon(), size::icon()));
            icon::paint(ui.painter(), way.rect(plus), Icon::Plus, part::L, look.quiet);
        }
        below(ui.painter(), rect, &pair.to, look.quiet);
        shows.told(response, &pair.to)
    }

    // ── Text ──

    /// The `lines` as the steps leave them, and small over each what it was. Gives the glyph that was pressed.
    fn text(&mut self, ui: &mut Ui, shows: &Shows<'_>, lines: &[Letters], cx: &PlaceCx<'_>) -> Option<Arc<str>> {
        let weight = cx.view.weight()?.clone();
        let after = shows.tried.as_ref().unwrap_or(&cx.view);
        let (look, words) = (Look::of(ui), shows.words);
        let can: HashSet<&str> = shows.all.iter().map(|pair| &*pair.to).collect();
        let size = self.size as f32;
        let scale = size / cx.view.em() as f32;
        let named = [words.before.as_str(), words.after.as_str()];
        let widest = named.map(|name| kit::lay(ui.painter(), name, font(part::OVER_LIST), look.quiet).size().x).into_iter().fold(0.0, f32::max);
        let margin = part::L + widest + part::L;
        let room = (ui.available_width() - margin - part::L).max(size);

        let set = |view: &View, names: &[Arc<str>]| Line::kerned(view, &weight, names, |left, right| view.kern_at(&weight, left, right));
        let blank = |name: &str| cx.view.doc.order.entry(name).is_some_and(|entry| entry.kind == Letter::Blank);
        let mut rows: Vec<(&[Arc<str>], bool)> = Vec::new();
        for line in lines {
            let parts = broken(&set(after, &line.names), line.to_left, f64::from(room / scale), blank);
            rows.extend(parts.into_iter().filter_map(|part| Some((line.names.get(part)?, line.to_left))));
        }
        let (small_high, high) = (ROW_BEFORE * size, ROW * size);
        let step = small_high + high + part::L;

        kit::bare_scroll(ui);
        let mut pressed = None;
        ScrollArea::vertical().id_salt("batch view text").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
            let whole = ui.max_rect();
            let (way, corner) = (Way::of(whole), whole.min + vec2(0.0, AROUND));
            ui.set_height(shows.top() + rows.len() as f32 * step + 2.0 * AROUND);
            shows.say(ui, way, corner + vec2(AROUND, 0.0), whole.width() - 2.0 * AROUND);
            for (nth, (names, to_left)) in rows.iter().enumerate() {
                let top = shows.top() + nth as f32 * step;
                if top + step < seen.top() - AROUND || top > seen.bottom() {
                    continue;
                }
                let start = corner.y + top;
                let bases @ [over, base] = [start + small_high * BASE, start + small_high + high * BASE];
                if nth == 0 {
                    for (name, base) in named.into_iter().zip(bases) {
                        let (at, anchor) = (way.pos(pos2(whole.left() + part::L, base)), way.anchor(Align2::LEFT_BOTTOM));
                        say(ui, at, anchor, name, font(part::OVER_LIST), look.quiet);
                    }
                }
                // The room of the letters lies at the other side of the names where the window reads from the right.
                let field = way.rect(Rect::from_min_max(pos2(whole.left() + margin, corner.y), pos2(whole.left() + margin + room, corner.y)));
                let from = |line: &Line, scale: f32| if *to_left { field.right() - line.width as f32 * scale } else { field.left() };
                let small = set(&cx.view, names);
                Stage { origin: pos2(from(&small, scale * BEFORE), over), scale: scale * BEFORE }.draw(
                    ui.painter(),
                    look,
                    cx.ink,
                    &small,
                    look.quiet,
                );

                let large = set(after, names);
                let stage = Stage { origin: pos2(from(&large, scale), base), scale };
                for (place, letter) in large.letters.iter().enumerate() {
                    let (at, out) = (stage.point(letter.x, 0.0), shows.is_out(&letter.name));
                    let takes_part = can.contains(&*letter.name);
                    if takes_part {
                        let rect = Rect::from_min_max(pos2(at.x, base - high * BASE), pos2(stage.x(letter.end()), base + high * (1.0 - BASE)));
                        let response = ui.interact(rect, ui.scope_id().with(("batch letter", nth, place)), Sense::click());
                        let response = response.on_hover_cursor(CursorIcon::PointingHand);
                        response.widget_info(|| WidgetInfo::selected(Role::Button, true, !out, &*letter.name));
                        if response.hovered() {
                            ui.painter().rect_filled(rect, part::S, look.band);
                        }
                        if shows.told(response, &letter.name).clicked() {
                            pressed = Some(Arc::clone(&letter.name));
                        }
                    }
                    if out || letter.instead.is_some() {
                        cx.ink.letter(ui.painter(), &letter.letter, at, scale, look.pale);
                    } else {
                        let before = takes_part.then(|| cx.view.shown(&letter.name).0);
                        self.paint((ui.painter(), look, cx.ink), before.as_deref(), &letter.letter, at, scale);
                    }
                }
            }
        });
        pressed
    }

    // ── The colors ──

    /// Draws a glyph as it is to be, with its origin `at`: what stays in the color of letters, what is added in that of the
    /// held thing, and what is gone pale. Both forms stand centered on each other.
    fn paint(&mut self, (painter, look, ink): (&Painter, &Look, &Ink), before: Option<&Drawn>, after: &Drawn, at: Pos2, scale: f32) {
        let changed = before.filter(|before| self.changes && !stays(&before.outline, &after.outline, self.form == Form::Text));
        let Some((before, shared)) = changed.and_then(|before| Some((before, self.shared.of(before, after)?))) else {
            ink.letter(painter, after, at, scale, look.ink);
            return;
        };
        let aside = centered(before, after) as f32 * scale;
        ink.letter(painter, before, at + vec2(aside, 0.0), scale, look.pale);
        ink.letter(painter, after, at, scale, look.hold);
        ink.letter(painter, &shared, at, scale, look.ink);
    }
}

/// The line over a group that is off at first: the check for all of its glyphs, partly on while some of them take part, what
/// they are and how many. `None` while it is out of sight. `line` counts from where one begins to read.
fn group(ui: &Ui, way: Way, line: Rect, title: &str, section: &Section) -> Option<Response> {
    if !ui.is_rect_visible(way.rect(line)) {
        return None;
    }
    let look = Look::of(ui);
    let words = kit::lay(ui.painter(), title, bold(part::TEXT), look.text);
    let start = line.left() + part::S + part::BOX + part::INSET;
    let end = start + words.size().x;
    let press = Rect::from_min_max(line.min, pos2((end + part::S).min(line.right()), line.bottom()));
    let id = ui.scope_id().with(("batch group", section.group as u8));
    let response = kit::press_check(ui, way.rect(press), id, title, true, section.on);
    if response.hovered() {
        ui.painter().rect_filled(way.rect(press), part::S, look.band);
    }
    let middle = pos2(line.left() + part::S + part::BOX / 2.0, line.center().y);
    panel::check_box(ui, way.pos(middle), &response, section.on, false, look.edge);
    let at = Rect::from_min_size(pos2(start, line.center().y - words.size().y / 2.0), words.size());
    ui.painter().galley(way.rect(at).min, words, look.text);
    let count = Tongue::of(ui).count(section.range.len());
    let from = way.pos(pos2(press.right() + part::M - part::S, line.center().y));
    say(ui, from, way.anchor(Align2::LEFT_CENTER), &count, font(part::TEXT), look.quiet);
    Some(response)
}

/// How far `before` moves to the right to stand centered on `after`, in font units.
fn centered(before: &Drawn, after: &Drawn) -> f64 {
    (after.width - before.width) / 2.0
}

/// The name under a cell.
fn below(painter: &Painter, rect: Rect, name: &str, colour: Color32) {
    let words = lay_in(painter, name, font(part::OVER_LIST), colour, rect.width() - 2.0 * GAP);
    let at = Align2::CENTER_CENTER.anchor_size(pos2(rect.center().x, rect.bottom() - NAME / 2.0), words.size()).min;
    painter.galley(at, words, colour);
}

fn shortened(text: &str) -> String {
    let mut signs = text.chars();
    let mut short: String = signs.by_ref().take(SIGNS).collect();
    if signs.next().is_some() {
        short.push('…');
    }
    short
}

/// Where `line` is broken so that no part is wider than `room`, in font units: after a space, else between two letters. In
/// the order one reads them, each by the places of its letters from the left.
fn broken(line: &Line, to_left: bool, room: f64, blank: impl Fn(&str) -> bool) -> Vec<Range<usize>> {
    let count = line.letters.len();
    // From where the line begins to be read.
    let place = |x: f64, end: f64| if to_left { (line.width - end, line.width - x) } else { (x, end) };
    let mut letters: Vec<((f64, f64), bool)> = line.letters.iter().map(|l| (place(l.x, l.end()), blank(&l.name))).collect();
    if to_left {
        letters.reverse();
    }
    let (mut parts, mut start, mut space) = (Vec::new(), 0, 0);
    for (nth, ((_, end), is_blank)) in letters.iter().enumerate() {
        let from = letters.get(start).map_or(0.0, |((from, _), _)| *from);
        // A space at the end may stand over.
        if nth > start && !is_blank && end - from > room {
            let cut = if space > start { space } else { nth };
            parts.push(start..cut);
            start = cut;
        }
        if *is_blank {
            space = nth + 1;
        }
    }
    if start < count {
        parts.push(start..count);
    }
    if to_left {
        parts = parts.into_iter().map(|part| count.saturating_sub(part.end)..count.saturating_sub(part.start)).collect();
    }
    parts
}

/// Whether two outlines are the same; with `moved` also when one stands beside the other's place, at the same height.
fn stays(a: &BezPath, b: &BezPath, moved: bool) -> bool {
    let (a, b) = (a.elements(), b.elements());
    let first = |path: &[PathEl]| path.first().and_then(|el| points(el).into_iter().flatten().next()).map_or(0.0, |p| p.x);
    let by = if moved { first(b) - first(a) } else { 0.0 };
    let same = |a: Option<Point>, b: Option<Point>| match (a, b) {
        (Some(a), Some(b)) => (b.x - a.x - by).abs() < SAME && (b.y - a.y).abs() < SAME,
        (None, None) => true,
        _ => false,
    };
    let alike = |(a, b): (&PathEl, &PathEl)| {
        std::mem::discriminant(a) == std::mem::discriminant(b) && points(a).into_iter().zip(points(b)).all(|(a, b)| same(a, b))
    };
    a.len() == b.len() && a.iter().zip(b).all(alike)
}

fn points(el: &PathEl) -> [Option<Point>; 3] {
    match *el {
        PathEl::MoveTo(p) | PathEl::LineTo(p) => [Some(p), None, None],
        PathEl::QuadTo(a, p) => [Some(a), Some(p), None],
        PathEl::CurveTo(a, b, p) => [Some(a), Some(b), Some(p)],
        PathEl::ClosePath => [None, None, None],
    }
}

/// What two forms of a glyph have in common while they stand centered on each other, worked out a few in each pass.
#[derive(Default)]
struct Shared {
    /// By the two forms; `None` where it can't be told.
    made: HashMap<(u64, u64), Option<Rc<Drawn>>>,
    /// How many parts of outlines were compared in this pass.
    done: usize,
    /// Some are still to come.
    waits: bool,
}

impl Shared {
    /// A pass begins.
    fn begin(&mut self) {
        (self.done, self.waits) = (0, false);
        if self.made.len() > KEPT {
            self.made.clear();
        }
    }

    /// `None` also while it is not worked out.
    fn of(&mut self, before: &Drawn, after: &Drawn) -> Option<Rc<Drawn>> {
        let key = (before.id, after.id);
        if let Some(made) = self.made.get(&key) {
            return made.clone();
        }
        let work = before.outline.elements().len().saturating_add(after.outline.elements().len());
        let made = if work > MOST {
            None
        } else if self.done > 0 && self.done.saturating_add(work) > PER_PASS {
            self.waits = true;
            return None;
        } else {
            self.done += work;
            common(before, after)
        };
        self.made.insert(key, made.clone());
        made
    }
}

fn common(before: &Drawn, after: &Drawn) -> Option<Rc<Drawn>> {
    let mut both = BezPath::new();
    if before.bounds.is_some() && after.bounds.is_some() {
        let there = Affine::translate((centered(before, after), 0.0)) * before.outline.clone();
        let parts = pathops::intersection(&[there], std::slice::from_ref(&after.outline)).ok()?;
        both.extend(parts.into_iter().flatten());
    }
    Some(Rc::new(Drawn::new(both, after.width)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(widths: &[f64]) -> Line {
        let mut line = Line::default();
        for width in widths {
            let letter = Rc::new(Drawn::new(BezPath::new(), *width));
            let name = if *width == 50.0 { "space" } else { "n" };
            let placed = crate::places::shared::line::Placed { name: name.into(), letter, x: line.width, kern: 0.0, instead: None };
            line.width += width;
            line.letters.push(placed);
        }
        line
    }

    #[test]
    fn a_line_breaks_after_a_space_and_a_long_word_between_letters() {
        let blank = |name: &str| name == "space";
        let words = line(&[100.0, 110.0, 50.0, 120.0, 130.0]);
        assert_eq!(broken(&words, false, 1000.0, blank).len(), 1);
        assert_eq!(broken(&words, false, 300.0, blank), [0..3, 3..5]);
        // The space before the break may stand over the end.
        assert_eq!(broken(&words, false, 250.0, blank), [0..3, 3..5]);
        // Read from the right the first part is the one at the right.
        assert_eq!(broken(&words, true, 300.0, blank), [2..5, 0..2]);
        assert_eq!(broken(&line(&[100.0, 110.0, 120.0]), false, 215.0, blank), [0..2, 2..3]);
        assert_eq!(broken(&line(&[100.0, 110.0]), false, 10.0, blank), [0..1, 1..2]);
        assert!(broken(&Line::default(), false, 10.0, blank).is_empty());
    }

    #[test]
    fn what_a_bolder_letter_keeps_is_measured_with_both_centered() {
        let bar = |from: f64, to: f64| BezPath::from_svg(&format!("M{from},0 L{to},0 L{to},100 L{from},100 Z")).unwrap_or_default();
        let (thin, bold) = (Drawn::new(bar(40.0, 60.0), 100.0), Drawn::new(bar(40.0, 80.0), 120.0));
        let shared = common(&thin, &bold).and_then(|shared| shared.bounds);
        assert_eq!(shared.map(|b| (b.x0.round(), b.x1.round())), Some((50.0, 70.0)));
        assert!(stays(&bar(40.0, 60.0), &bar(50.0, 70.0), true) && !stays(&bar(40.0, 60.0), &bar(50.0, 70.0), false));
        assert!(!stays(&bar(40.0, 60.0), &bar(40.0, 80.0), true));
    }
}
