//! The compatibility of the masters (card W4), under Properties in the right pane: a row for every glyph whose masters do
//! not blend, and after them one for every glyph that blends and may still turn or break between the masters. The row of the
//! held glyph stands open with the glyph in every master, and repairs it. [`super::faults`] finds the problems.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use craft_ext::ui::runtime::clicks;
use egui::{Align, Align2, Layout, Rect, ScrollArea, Stroke, Ui, Vec2, pos2, vec2};
use glyphcraft_geom::Affine;
use glyphcraft_model::{Font, Glyph, Shape};
use serde_json::{Value, json};

use super::again::{self, AGAIN, Again, Why};
use super::ends::{self, Did, Past};
use super::faults::{self, Fault, Flaw, Kink, What, outline};
use super::lists::{Listing, Pick};
use super::pane::{Telling, named, tell};
use super::{Mode, Weights, WeightsWords, edit, fill};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::canvas::paint::nodes::{dashed_ring, start_mark};
use crate::places::edit::checks::blending;
use crate::places::kit::panel::{HeadIcon, MenuRow, Row, RowTurn, Section, body_and_foot, context_menu, empty, foot, list, tabs};
use crate::places::kit::{self, Icon, Way, icon, number, press};
use crate::places::shared::stand::Stand;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, font, gap, part, size};
use crate::places::{PlaceCx, Seen};

craft::ui::words! {
    /// The words of the panel Compatibility.
    pub struct CompatWords {
        title: "glyphcraftCompatibility.title" = "Compatibility";
        menu: "glyphcraftCompatibility.menu" = "Panel Menu";
        nodes: "glyphcraftCompatibility.nodes" = "Different node counts";
        types: "glyphcraftCompatibility.types" = "Different node types";
        undrawn: "glyphcraftCompatibility.undrawn" = "Empty in one master";
        shapes: "glyphcraftCompatibility.shapes" = "Different path counts";
        parts: "glyphcraftCompatibility.parts" = "Different components";
        order: "glyphcraftCompatibility.order" = "Different path order";
        start: "glyphcraftCompatibility.start" = "Different start node";
        reverse: "glyphcraftCompatibility.reverse" = "Different path direction";
        anchors: "glyphcraftCompatibility.anchors" = "Different anchors";
        kink: "glyphcraftCompatibility.kink" = "Kink between masters";
        crosses: "glyphcraftCompatibility.crosses" = "Path crosses itself";
        closed: "glyphcraftCompatibility.closed" = "Path nearly collapsed";
        handle: "glyphcraftCompatibility.handle" = "Handle points back";
        /// The sign at a glyph that keeps variable fonts and calculated styles from being made.
        stops: "glyphcraftCompatibility.stops" = "Doesn’t match";
        /// The sign at a glyph that is calculated and comes out wrong, where no style is named.
        distorts: "glyphcraftCompatibility.distorts" = "Distorted";
        /// The row over those of the glyphs that another place asked for: it brings back the others.
        show_all: "glyphcraftCompatibility.showAll" = "Show All";
        none: "glyphcraftCompatibility.none" = "No problems";
        /// Beside a style, and an axis, that goes past the last master, and what the style's tooltip says.
        beyond: "glyphcraftCompatibility.beyond" = "Beyond the last master";
        extrapolated: "glyphcraftCompatibility.extrapolated" = "Beyond the last master, shapes are extrapolated";
        goes_past: "glyphcraftCompatibility.goesPast" = "Goes past the last master";
        map_turns: "glyphcraftCompatibility.mapTurns" = "Axis map goes backwards";
        end_at_last: "glyphcraftCompatibility.endAtLast" = "End at Last Master";
        looking: "glyphcraftCompatibility.looking" = "Checking…";
        fix: "glyphcraftCompatibility.fix" = "Fix";
        fix_all: "glyphcraftCompatibility.fixAll" = "Fix All";
        /// Why the repair of a glyph is off.
        alone: "glyphcraftCompatibility.alone" = "No drawing to redraw from";
        apart: "glyphcraftCompatibility.apart" = "Other masters don’t match";
        /// Of two weights that are drawn, and of one that would be made from the others.
        in_order: template "glyphcraftCompatibility.inOrder" = "{heavy} is no bolder than {light}";
        part_in_order: template "glyphcraftCompatibility.partInOrder" = "In {part}, {heavy} is no bolder than {light}";
        would_be: template "glyphcraftCompatibility.wouldBe" = "{heavy} would be no bolder than {light}";
        unlike: "glyphcraftCompatibility.unlike" = "No letter shows how it should change";
        no_part: template "glyphcraftCompatibility.noPart" = "{part} is not drawn in {weight}";
        /// Why one of many glyphs is not redrawn: it would lose its drawing for a plain copy.
        copy_only: template "glyphcraftCompatibility.copyOnly" = "Would only copy {name}";
        check: "glyphcraftCompatibility.check" = "Check Again";
        grid: "glyphcraftCompatibility.grid" = "Show in Grid";
        next: "glyphcraftCompatibility.next" = "Next Problem";
        /// In the place of a drawing, where the font does not say how that one differs from the others.
        copy: "glyphcraftCompatibility.copy" = "Replace with Copy of {name}";
        between: "glyphcraftCompatibility.between" = "Show Between Masters";
        edit: "glyphcraftCompatibility.edit" = "Open in Edit";
        /// The picture of a glyph in one master.
        picture: template "glyphcraftCompatibility.picture" = "{glyph} in {name}";
        /// A glyph, and what is wrong with it in a sentence.
        told: template "glyphcraftCompatibility.told" = "{glyph}: {problem}";
    }
}

/// The room of the glyph before a row, and its size there.
const LETTER: f32 = 26.0;
const LETTER_SIZE: f32 = 24.0;
/// The height of a line of pictures, the size of the glyph in them, and how many masters a line has at most.
const PICTURE: f32 = 64.0;
const PICTURE_SIZE: f32 = 48.0;
const ACROSS: usize = 5;
/// How far under the middle of its room a baseline lies, as a part of the size.
const BASE: f32 = 0.26;
/// Most paths of a picture that have a number or a start.
const MAX_STARTS: usize = 40;
/// The size of the arrowhead where a path begins, as a part of the one on the canvas, and the ring where the others begin.
const START_MARK: f32 = 0.75;
const BEGIN_RING: f32 = 6.0;
/// The most of the pane that the panel takes.
const SHARE: f32 = 0.45;

/// A row.
struct Problem {
    name: Arc<str>,
    fault: Rc<Fault>,
    /// The masters do not blend; without it somebody only has to look.
    stops: bool,
}

/// What repairs the glyph that is selected.
enum Mend {
    Now(CommandRef),
    /// The drawing begins again from the others.
    Again(Rc<Again>),
}

/// What was done with the rows.
enum Turn {
    Row(usize),
    /// An icon or a row of a menu, at this row.
    Do(&'static str, usize),
    /// A picture, and whether it opens.
    Picture(String, bool),
}

/// Why a drawing cannot begin again, in the words of the window; `name` gives the name of a drawing.
pub fn reason(why: &Why, words: &CompatWords, name: impl Fn(&str) -> String) -> String {
    let two = |light: &str, heavy: &str| [name(light), name(heavy)];
    match why {
        Why::Alone => words.alone.as_str().to_string(),
        Why::Apart => words.apart.as_str().to_string(),
        Why::Unlike => words.unlike.as_str().to_string(),
        Why::Order { light, heavy, part } => {
            let [light, heavy] = two(light, heavy);
            match part {
                Some(part) => words.part_in_order.fill(&[("part", part), ("light", &light), ("heavy", &heavy)]),
                None => words.in_order.fill(&[("light", &light), ("heavy", &heavy)]),
            }
        }
        Why::Would { light, heavy } => {
            let [light, heavy] = two(light, heavy);
            words.would_be.fill(&[("light", &light), ("heavy", &heavy)])
        }
        Why::Part { part, weight } => words.no_part.fill(&[("part", part), ("weight", &name(weight))]),
        Why::CopyOnly { of } => words.copy_only.fill(&[("name", &name(of))]),
    }
}

fn label(t: &Tongue, fault: &Fault, words: &CompatWords) -> String {
    let text = match &fault.what {
        What::Undrawn => &words.undrawn,
        What::Points => &words.nodes,
        What::Types => &words.types,
        What::Shapes(..) => &words.shapes,
        What::Parts => &words.parts,
        What::Order => &words.order,
        What::Direction => &words.reverse,
        What::Start => &words.start,
        What::Anchors(_) => &words.anchors,
        What::Kink(_) => &words.kink,
        What::Broken(Flaw::Crosses) => &words.crosses,
        What::Broken(Flaw::Closed) => &words.closed,
        What::Broken(Flaw::Handle) => &words.handle,
        What::Said(text) => return plain_text::refusal(t, text, None),
    };
    text.as_str().to_string()
}

/// The master at fault, both where either may be, with what can be said in a number or a name.
fn value(fault: &Fault, name: impl Fn(&str) -> String) -> String {
    let at_fault = if fault.either { format!("{}, {}", name(&fault.against), name(&fault.layer)) } else { name(&fault.layer) };
    match &fault.what {
        What::Shapes(own, others) if fault.either => format!("{at_fault}: {others} / {own}"),
        What::Shapes(own, others) => format!("{at_fault}: {own} / {others}"),
        What::Anchors(Some(anchor)) => anchor.clone(),
        What::Kink(kink) => format!("{}\u{b0}", number(kink.angle.round())),
        _ => at_fault,
    }
}

/// The drawing somebody has to look at first.
fn drawing(fault: &Fault) -> &str {
    if let What::Kink(kink) = &fault.what { &kink.between.0 } else { &fault.layer }
}

/// How many of `count` masters stand in a line, so that the lines are about as long.
fn across(count: usize) -> usize {
    count.div_ceil(count.div_ceil(ACROSS).max(1)).max(1)
}

/// Draws those of `count` rows that are in view, and leaves the room of the others.
fn rows_in_view(ui: &mut Ui, id: &'static str, count: usize, mut row: impl FnMut(&mut Ui, usize)) {
    ui.push_id(id, |ui| {
        let (high, wide) = (part::row(), ui.available_width());
        let (top, view) = (ui.cursor().top(), ui.clip_rect());
        let at = |y: f32| (((y - top) / high).max(0.0) as usize).min(count);
        let (first, last) = (at(view.top()), (at(view.bottom()) + 1).min(count));
        ui.allocate_space(vec2(wide, first as f32 * high));
        for nth in first..last {
            row(ui, nth);
        }
        ui.allocate_space(vec2(wide, count.saturating_sub(last) as f32 * high));
    });
}

/// Draws the glyph `name` as `weight` has it into the middle of `rect`; where its origin is, and the points per unit.
fn paint(ui: &Ui, cx: &PlaceCx<'_>, weight: &Weight, name: &str, rect: Rect, size: f32) -> (egui::Pos2, f32) {
    let drawn = cx.view.letter_at(weight, name);
    let wide = drawn.width.max(1.0) as f32;
    let scale = (size / cx.view.em() as f32).min((rect.width() - gap::XS).max(1.0) / wide);
    let at = pos2(rect.center().x - drawn.width as f32 * scale / 2.0, rect.center().y + size * BASE);
    cx.ink.letter(&ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)), &drawn, at, scale, Look::of(ui).ink);
    (at, scale)
}

/// What is wrong with the drawing `id`, on its picture: a ring at the place, an arrowhead where each path begins, with a ring
/// of dashes where the others begin it, and the numbers of the paths where they stand in another order.
fn mark(ui: &Ui, rect: Rect, (origin, scale): (egui::Pos2, f32), glyph: &Glyph, id: &str, fault: &Fault) {
    let look = Look::of(ui);
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    let at = |x: f64, y: f64| origin + vec2(x as f32 * scale, -y as f32 * scale);
    // The whole path, where one is at fault.
    let wrong = fault.path(glyph).filter(|_| fault.layer == id);
    if let Some(path) = wrong.and_then(|path| path.to_bez().ok()) {
        let (scale, x, y) = (f64::from(scale), f64::from(origin.x), f64::from(origin.y));
        for line in crate::canvas::paint::flatten(&path, Affine::new([scale, 0.0, 0.0, -scale, x, y])) {
            painter.add(egui::Shape::line(line, Stroke::new(1.0, look.bad)));
        }
    }
    let numbers = fault.what == What::Order;
    if let Some(layer) = glyph.layer(id).filter(|_| numbers || matches!(fault.what, What::Start | What::Direction)) {
        for (nth, shape) in outline(layer).enumerate().take(MAX_STARTS) {
            let Shape::Path(path) = shape else { continue };
            let Some(node) = path.nodes.get(path.start()) else { continue };
            let first = at(node.x, node.y);
            // The path that is named warns, in the drawing that is named.
            let warns = !numbers && wrong.is_some_and(|wrong| std::ptr::eq(wrong, path));
            let ink = if warns { look.warn } else { look.hold };
            // It points to the next node that lies elsewhere.
            let ahead = path.from_start().map(|n| at(n.x, n.y) - first).find(|way| way.length() > 0.01);
            match ahead.filter(|_| !numbers) {
                Some(way) => {
                    let mark = start_mark(first, way.normalized(), node.smooth, START_MARK);
                    painter.add(egui::Shape::convex_polygon(mark, look.paper, Stroke::new(1.2, ink)));
                }
                None => {
                    painter.circle_filled(first, 2.0, ink);
                }
            }
            if let Some(begin) = fault.cause.as_ref().filter(|_| warns).and_then(|cause| path.nodes.get(cause.begin?)) {
                painter.extend(dashed_ring(at(begin.x, begin.y), BEGIN_RING, Stroke::new(1.2, look.warn)));
            }
            if numbers {
                let laid = kit::lay(&painter, &(nth + 1).to_string(), font(size::CAPTION), look.hold);
                painter.galley(Align2::LEFT_CENTER.anchor_size(first + vec2(3.0, 0.0), laid.size()).min, laid, look.hold);
            }
        }
    }
    if fault.layer != id && !(fault.either && fault.against == id) {
        return;
    }
    let sign = Way::of(rect).rect(Rect::from_min_size(rect.right_top() - vec2(16.0, -2.0), Vec2::splat(12.0)));
    icon::paint(&painter, sign, Icon::Warning, 12.0, look.warn);
    // Where a path begins or runs wrong, its arrowhead says it.
    let said = matches!(fault.what, What::Start | What::Direction);
    if let Some((x, y)) = fault.at.filter(|_| fault.layer == id && !said) {
        painter.circle_stroke(at(x, y), 5.0, Stroke::new(1.5, look.bad));
    }
}

/// The glyph of `problem` in every master, over the width of the panel. The master that was pressed, and whether it opens.
fn pictures(ui: &mut Ui, cx: &PlaceCx<'_>, listing: &Listing, problem: &Problem, fault: &Fault, words: &CompatWords) -> Option<(String, bool)> {
    let look = Look::of(ui);
    let across = across(listing.masters.len());
    let shown = cx.view.doc.show(&problem.name);
    let mut turn = None;
    for (nth, line) in listing.masters.chunks(across).enumerate() {
        let rect = ui.allocate_space(vec2(ui.available_width(), PICTURE)).1.expand2(vec2(part::SIDE, 0.0));
        if !ui.is_rect_visible(rect) {
            continue;
        }
        ui.painter().rect_filled(rect, 0.0, look.paper);
        let wide = rect.width() / across as f32;
        for (i, master) in line.iter().enumerate() {
            let Some(id) = &master.weight.drawn else { continue };
            // From the left in every language, as the masters stand along the axis.
            let cell = Rect::from_min_size(pos2(rect.left() + i as f32 * wide, rect.top()), vec2(wide, rect.height()));
            let name = words.picture.fill(&[("glyph", &shown), ("name", &master.weight.name)]);
            let response = press(ui, cell, ui.scope_id().with(("compatibility.picture", nth, i)), &name, true);
            if response.hovered() {
                ui.painter().rect_filled(cell, 0.0, look.hover);
            }
            let place = paint(ui, cx, &master.weight, &problem.name, cell, PICTURE_SIZE);
            if let Some(glyph) = cx.view.doc.font.glyph(&problem.name) {
                mark(ui, cell, place, glyph, id, fault);
            }
            if clicks::twice(&response) {
                turn = Some((id.clone(), true));
            } else if response.clicked() {
                turn = Some((id.clone(), false));
            }
            response.on_hover_text(master.weight.name.as_str());
        }
    }
    turn
}

impl Weights {
    /// The right pane: `above`, which scrolls, and under it the compatibility of the masters where the font has several, or
    /// something goes past the only one.
    pub(super) fn right_pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, above: impl FnOnce(&mut Weights, &mut Ui, &mut PlaceCx<'_>)) {
        let font = &cx.view.doc.font;
        // Properties is a panel here; the other views have no head over what they show.
        let headed = self.mode == Mode::Masters;
        if font.axes.is_empty() || (font.masters.len() < 2 && self.past(cx).is_empty()) {
            if headed {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                self.properties_head(ui, cx);
            }
            above(self, ui, cx);
            return;
        }
        let problems = self.problems(&cx.view.doc.font);
        let open = self.open_row(&problems, cx);
        let lines = font.masters.len().div_ceil(across(font.masters.len()));
        let past = self.past(cx);
        let all = ((problems.len() + past.len()).max(1) + usize::from(self.only.is_some())) as f32 * part::row()
            + if open.is_some() { lines as f32 * PICTURE } else { 0.0 };
        let around = part::tabs() + part::foot() + part::L;
        // The frame scrolls the pane as a whole: both parts stay in what one sees of it, each with a scroll bar of its own.
        let pane = Rect::from_x_y_ranges(ui.max_rect().x_range(), ui.clip_rect().y_range());
        let most = (pane.height() * SHARE).max(around + 2.0 * part::row());
        let line = pane.bottom() - (all + around).min(most).min(pane.height());
        let (top, under) = (Rect::from_min_max(pane.min, pos2(pane.right(), line)), Rect::from_min_max(pos2(pane.left(), line), pane.max));
        kit::part(ui, top, "masters.above", Layout::top_down(Align::Min), |ui| {
            if headed {
                self.properties_head(ui, cx);
            }
            ScrollArea::vertical().id_salt("masters.above").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                above(self, ui, cx);
                ui.add_space(gap::L);
            });
        });
        kit::part(ui, under, "masters.compatibility", Layout::top_down(Align::Min), |ui| self.compatibility(ui, cx, &problems));
        ui.painter().hline(under.x_range(), under.top() + 0.5, Look::of(ui).rule());
        // The frame leaves room under what stands in the pane.
        ui.allocate_space(vec2(pane.width(), (pane.height() - gap::L - 1.0).max(0.0)));
    }

    /// What goes past the last master, first in the list; not while the list has only the glyphs another place asked for.
    fn past(&mut self, cx: &PlaceCx<'_>) -> Rc<Vec<Past>> {
        if self.only.is_some() { Rc::default() } else { self.ends.past(cx) }
    }

    /// Shows an axis or a style that goes past the last master where one changes it: in its list.
    fn show_past(&mut self, cx: &mut PlaceCx<'_>, one: &Past, listing: &Listing) {
        self.finish(cx);
        self.mode = Mode::Masters;
        match one {
            Past::Axis { axis, .. } => self.pick_row(&Pick::Axis(*axis), cx, listing),
            Past::Style(i) => self.pick_row(&Pick::Style(*i), cx, listing),
        }
        self.lists.follow = true;
    }

    /// The rows: what does not blend, then what comes out distorted, then what one may look at, each in the order of the
    /// font. Another place may have asked for some of the glyphs; once none of these has a problem, all rows are back.
    fn problems(&mut self, font: &Arc<Font>) -> Vec<Problem> {
        let mut all = self.all_problems();
        if let Some(only) = &self.only {
            if all.iter().any(|p| only.contains(&p.name)) {
                all.retain(|p| only.contains(&p.name));
            } else if self.faults.settled(font) {
                self.only = None;
            } else {
                all.clear();
            }
        }
        all
    }

    fn all_problems(&self) -> Vec<Problem> {
        let one = |name: &Arc<str>, stops: bool| Some(Problem { name: Arc::clone(name), fault: self.faults.of(name)?, stops });
        let (bad, look) = (self.faults.list(), self.faults.to_look());
        bad.iter().filter_map(|name| one(name, true)).chain(look.iter().filter_map(|name| one(name, false))).collect()
    }

    /// The row that stands open: the held glyph's, unless it was closed.
    fn open_row(&self, problems: &[Problem], cx: &PlaceCx<'_>) -> Option<usize> {
        problems.iter().position(|p| p.name == cx.glyph).filter(|_| !self.shut)
    }

    /// What repairs `fault` of the held glyph; `None` where somebody has to draw.
    fn mend(&mut self, cx: &mut PlaceCx<'_>, fault: &Fault) -> Option<Mend> {
        let held = Arc::clone(&cx.glyph);
        let english = Telling::english();
        if let Some(command) = fault.repair(&english) {
            return Some(Mend::Now(command));
        }
        if let What::Kink(kink) = &fault.what {
            self.faults.smoothing(cx, &held, kink)?;
            let Kink { shape, node, .. } = kink;
            let smooth = edit::step("interpolation.repairKinks", json!({ "glyph": &*held, "point": [shape, node] }));
            return Some(Mend::Now(edit::batch(english.own.smooth.as_str(), vec![smooth])));
        }
        fault.begins_again().then(|| self.how_again(cx, &fault.layer)).flatten().map(Mend::Again)
    }

    /// How the drawing `layer` of the held glyph begins again, kept while neither changes.
    fn how_again(&mut self, cx: &PlaceCx<'_>, layer: &str) -> Option<Rc<Again>> {
        let doc = Rc::clone(&cx.view.doc);
        let held = &cx.glyph;
        if let Some((.., how)) = self.again.as_ref().filter(|(font, name, of, _)| Arc::ptr_eq(font, &doc.font) && name == held && of == layer) {
            return Some(Rc::clone(how));
        }
        let how = Rc::new(again::of(&doc, doc.font.glyph(held)?, layer));
        self.again = Some((Arc::clone(&doc.font), Arc::clone(held), layer.to_string(), Rc::clone(&how)));
        Some(how)
    }

    /// Begins the drawing of `fault` again; `held` is the one that is selected.
    fn redraw(&mut self, cx: &mut PlaceCx<'_>, fault: &Fault, how: &Again, held: Option<&str>, words: &WeightsWords) {
        let Some(command) = how.command(WeightsWords::english().repair_again.as_str()) else { return };
        self.finish(cx);
        let doc = Rc::clone(&cx.view.doc);
        // "It" is the drawing that is selected; another one that was filled is named.
        let holds = held == Some(fault.layer.as_str());
        let (text, other) = match how {
            Again::Copy { of, .. } => {
                let text = match again::bolder(&doc.font, &fault.layer, of).filter(|_| holds) {
                    Some(true) => &words.copied_bolder,
                    Some(false) => &words.copied_lighter,
                    None => &words.copied,
                };
                (text, named(words, &doc, of))
            }
            _ => (&words.began_again, String::new()),
        };
        self.begun = Some(craft::i18n::fmt(text.as_str(), &[("weight", &named(words, &doc, &fault.layer)), ("other", &other)]));
        cx.ask(AGAIN, &command.id, command.params);
    }

    /// Opens Batch Edit in Edit with the step that redraws the selected glyphs in the drawing of `fault`.
    fn redraw_several(&mut self, cx: &mut PlaceCx<'_>, fault: &Fault) {
        self.finish(cx);
        // The field "Masters" of the panel takes the master that is held.
        self.select_master(&fault.layer, cx);
        // The command brings the panel up. The held glyph is named so that Edit takes it into its line: a line that holds
        // another one would leave that glyph as all that is selected.
        let at = json!({ "place": "change", "step": { "kind": "redraw" }, "master": fault.layer, "glyph": &*cx.glyph });
        cx.fire(CommandRef::with_params("places.go", at));
    }

    /// The calls of `audit.fix` that repair every glyph of `problems` which needs no new drawing. None of them moves a node:
    /// kinks stay for the person, glyph by glyph.
    fn calls(&self, problems: &[Problem]) -> Vec<Value> {
        let shown = |name: &Arc<str>| problems.iter().any(|p| p.name == *name);
        let mixed: Vec<Arc<str>> = self.faults.matchable().into_iter().filter(shown).collect();
        let turned = |p: &&Problem| matches!(p.fault.what, What::Order | What::Direction | What::Start) && !p.fault.is_matchable();
        let turned: Vec<&str> = problems.iter().filter(turned).map(|p| &*p.name).collect();
        let mut calls = Vec::new();
        if !mixed.is_empty() {
            calls.push(blending::call(&mixed));
        }
        if !turned.is_empty() {
            let checks = ["check.variations.contourOrder", "check.variations.wrongStartPoint"];
            calls.push(json!({ "checks": checks, "glyphs": turned, "safeOnly": false, "keepOriginal": "none", "maxResults": blending::ALL_RESULTS }));
        }
        calls
    }

    /// The panel: its tab, the rows and the bottom row.
    fn compatibility(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, problems: &[Problem]) {
        let (words, telling, english) = (Env::of(ui).words::<CompatWords>(), Telling::of(ui), Telling::english());
        let shared = Arc::clone(&telling.own);
        let doc = Rc::clone(&cx.view.doc);
        let listing = self.lists.listing(cx);
        let looked = self.faults.settled(&doc.font);
        let ready = looked && !cx.repairs().busy(doc.id);
        let selected = problems.iter().position(|p| p.name == cx.glyph);
        let open = self.open_row(problems, cx);
        // The engine names one of several drawings that differ; the one that is selected comes first.
        let held = self.held_drawing(cx, &listing);
        let fault = selected.and_then(|i| problems.get(i)).map(|problem| {
            let own = doc.font.glyph(&problem.name).and_then(|glyph| problem.fault.at(glyph, held.as_deref()));
            own.map_or_else(|| Rc::clone(&problem.fault), Rc::new)
        });
        let mend = fault.as_ref().and_then(|fault| self.mend(cx, fault));
        // Whether the held glyph is one of several that are selected, and the drawing at fault is a master's: Batch Edit redraws
        // those only.
        let of_master = fault.as_ref().is_some_and(|fault| doc.font.master(&fault.layer).is_ok());
        let several = of_master && {
            let held = Arc::clone(&cx.glyph);
            let chosen = cx.old_window().view.tabs().selected();
            chosen.len() > 1 && chosen.iter().any(|name| **name == *held)
        };
        let again = |how: &Again| match how {
            Again::Copy { of, asks: true, .. } => fill(words.copy.as_str(), "name", &named(&shared, &doc, of)),
            _ => shared.repair_again.as_str().to_string(),
        };
        let mends: Option<MenuRow> = mend.as_ref().map(|mend| match mend {
            Mend::Now(_) => MenuRow::new("fix", words.fix.as_str()).off(!ready),
            Mend::Again(_) if several => MenuRow::new("redraw", shared.repair_several.as_str()).off(!ready),
            Mend::Again(how) => MenuRow::new("redraw", again(how)).off(!ready || matches!(**how, Again::Not(_))),
        });
        let own_rows: Vec<MenuRow> = fault.as_ref().map_or_else(Vec::new, |fault| {
            let blends = self.faults.blends(fault);
            let there = doc.font.glyph(&cx.glyph).filter(|_| blends).and_then(|glyph| fault.place(&doc, glyph));
            let more = [MenuRow::new("between", words.between.as_str()).off(there.is_none()), MenuRow::new("edit", words.edit.as_str())];
            mends.clone().into_iter().chain(more).collect()
        });

        let mut menu = vec![MenuRow::new("next", words.next.as_str()).key("Tab").off(problems.is_empty())];
        if !own_rows.is_empty() {
            menu.push(MenuRow::Line);
            menu.extend(own_rows.iter().cloned());
        }
        let (_, picked) = tabs(ui, cx.slot.with("compatibility.tabs"), &[words.title.as_str()], 0, (words.menu.as_str(), &menu));

        let calls = self.calls(problems);
        let left = vec![HeadIcon::new("check", Icon::Refresh, words.check.as_str()).off(!ready)];
        let right = vec![
            HeadIcon::new("grid", Icon::Grid, words.grid.as_str()).off(problems.is_empty()),
            HeadIcon::new("all", Icon::Fix, words.fix_all.as_str()).off(!ready || calls.is_empty()),
        ];

        let past = self.past(cx);
        let reveal = std::mem::take(&mut self.reveal);
        let redraw = shared.repair_again.as_str();
        let redraw_several = shared.repair_several.as_str();
        // The row over the others takes the first place where only some glyphs are shown.
        let part_only = self.only.is_some() && !problems.is_empty();
        // Why it cannot be drawn again.
        let why = match &mend {
            Some(Mend::Again(how)) => match &**how {
                Again::Not(why) => reason(why, &words, |id| named(&shared, &doc, id)),
                _ => String::new(),
            },
            _ => String::new(),
        };
        // The icon of a row; a drawing that is lost by its repair has the repair in a menu, which says what comes instead.
        let icons = |nth: usize, fault: &Fault| -> Vec<HeadIcon<'_>> {
            let fix = || HeadIcon::new("fix", Icon::Fix, words.fix.as_str());
            match (&mend, &mends) {
                _ if selected != Some(nth) => fault.repair(&english).map(|_| fix().off(!ready)).into_iter().collect(),
                (Some(Mend::Now(_)), _) => vec![fix().off(!ready)],
                // Several are redrawn in Batch Edit, which says of each what it cannot do.
                (Some(Mend::Again(_)), _) if several => vec![HeadIcon::new("redraw", Icon::Fix, redraw_several).off(!ready)],
                (Some(Mend::Again(how)), row) => match (&**how, row) {
                    // It says why instead of what it would do.
                    (Again::Not(_), _) => vec![HeadIcon::new("redraw", Icon::Fix, &why).off(true)],
                    _ if fault.what == What::Undrawn => vec![HeadIcon::new("redraw", Icon::Fix, redraw).off(!ready)],
                    (_, Some(row)) => vec![fix().rows(vec![row.clone()])],
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            }
        };
        let here: &PlaceCx<'_> = cx;
        let look = Look::of(ui);
        let mut turn = None;
        let mut row = |ui: &mut Ui, nth: usize| {
            let Some(problem) = problems.get(nth) else { return };
            let (name, value) = (label(&telling.t, &problem.fault, &words), value(&problem.fault, |id| named(&shared, &doc, id)));
            // The glyph as it stands in the master that the wrong one differs from.
            let stands = |id: &str| listing.masters.iter().find(|m| m.weight.drawn.as_deref() == Some(id));
            let master = stands(&problem.fault.against).or(listing.masters.first());
            let letter = |ui: &Ui, rect: Rect| {
                if let Some(master) = master {
                    paint(ui, here, &master.weight, &problem.name, rect, LETTER_SIZE);
                }
            };
            let mut row = Row::new(("compatibility", &*problem.name), &name).paint(LETTER, &letter).quiet(&value);
            row = row.on(selected == Some(nth)).icons(icons(nth, &problem.fault));
            let distorted =
                if problem.fault.breaks.is_empty() { words.distorts.as_str().to_string() } else { telling.missing.distorted(&problem.fault.breaks) };
            if problem.stops {
                row = row.sign(Icon::Warning, look.warn, words.stops.as_str());
            } else if problem.fault.distorts() {
                row = row.sign(Icon::Warning, look.warn, &distorted);
            }
            let (response, did) = row.show(ui);
            // The whole name: the glyph, what is wrong with it, and in which master.
            let response =
                response.on_hover_text(words.told.fill(&[("glyph", &doc.show(&problem.name)), ("problem", &tell(&telling, &doc, &problem.fault))]));
            if reveal && selected == Some(nth) {
                ui.scroll_to_rect(response.rect, None);
            }
            // A right click selects the row first; its menu has the rows of the selected one from the next pass on.
            let rows = if selected == Some(nth) { own_rows.as_slice() } else { &[] };
            if let Some(id) = context_menu(ui, &response, words.menu.as_str(), rows) {
                turn = Some(Turn::Do(id, nth));
            } else if response.secondary_clicked() && selected != Some(nth) {
                turn = Some(Turn::Row(nth));
            }
            match did {
                Some(RowTurn::Icon(id)) => turn = Some(Turn::Do(id, nth)),
                Some(RowTurn::Open) => turn = Some(Turn::Do("edit", nth)),
                Some(RowTurn::Press(_)) => turn = Some(Turn::Row(nth)),
                _ => {}
            }
        };
        let mut picture = None;
        let mut every = false;
        let mut did = None;
        let rows = |ui: &mut Ui| {
            for one in past.iter() {
                did = ends::row(ui, here, one, &telling, &words).or(did.take());
            }
            if part_only {
                every = Row::new("compatibility.all", words.show_all.as_str()).show(ui).1.is_some();
            }
            let Some((nth, problem, fault)) = open.and_then(|i| Some((i, problems.get(i)?, fault.as_ref()?))) else {
                if problems.is_empty() && past.is_empty() {
                    empty(ui, if looked { words.none.as_str() } else { words.looking.as_str() });
                }
                rows_in_view(ui, "all", problems.len(), &mut row);
                return;
            };
            rows_in_view(ui, "before", nth + 1, &mut row);
            picture = pictures(ui, here, &listing, problem, fault, &words);
            rows_in_view(ui, "after", problems.len().saturating_sub(nth + 1), |ui, i| row(ui, nth + 1 + i));
        };
        let (_, pressed) =
            body_and_foot(ui, "compatibility", |ui| Section::bare(ui, "compatibility.rows", |ui| list(ui, rows)), |ui| foot(ui, left, right));
        if every {
            self.only = None;
        }
        match did {
            Some(Did::Show(one)) => self.show_past(cx, &one, &listing),
            Some(Did::Run(command)) => {
                self.finish(cx);
                cx.edit(command);
            }
            None => {}
        }
        let turn = picture.map(|(id, opens)| Turn::Picture(id, opens)).or(turn);

        let at = selected.unwrap_or_default();
        let turn = turn.or(picked.map(|id| Turn::Do(id, at))).or(pressed.map(|id| Turn::Do(id, at)));
        match turn {
            Some(Turn::Row(nth)) if selected == Some(nth) => self.shut = !self.shut,
            Some(Turn::Row(nth)) => {
                if let Some(problem) = problems.get(nth) {
                    self.hold_fault(cx, &problem.name);
                }
            }
            Some(Turn::Picture(id, opens)) => {
                self.finish(cx);
                if opens {
                    self.open_drawing(cx, &id);
                } else {
                    self.select_master(&id, cx);
                }
            }
            Some(Turn::Do("check", _)) => {
                self.faults = faults::Faults::default();
                ui.ctx().request_repaint();
            }
            Some(Turn::Do("grid", _)) => {
                let names: Vec<&str> = problems.iter().map(|p| &*p.name).collect();
                cx.go(crate::places::glyphs::DEF.id, json!({ "show": { "title": CompatWords::english().title.as_str(), "names": names } }));
            }
            Some(Turn::Do("all", _)) => {
                self.finish(cx);
                blending::repair(cx, CompatWords::english().fix_all.as_str(), calls);
            }
            Some(Turn::Do("next", _)) => self.next_fault(cx),
            Some(Turn::Do(id, nth)) => {
                let Some(problem) = problems.get(nth) else { return };
                // A row that is not selected has only what repairs it at once.
                let fault = if selected == Some(nth) { fault.unwrap_or_else(|| Rc::clone(&problem.fault)) } else { Rc::clone(&problem.fault) };
                match (id, mend) {
                    ("edit", _) => {
                        self.finish(cx);
                        cx.hold(&problem.name);
                        self.open_drawing(cx, drawing(&fault));
                    }
                    ("between", _) => {
                        self.finish(cx);
                        self.mode = Mode::Letter;
                        self.show_fault(cx, &problem.name);
                    }
                    ("redraw", Some(Mend::Again(_))) if several => self.redraw_several(cx, &fault),
                    ("redraw", Some(Mend::Again(how))) => self.redraw(cx, &fault, &how, held.as_deref(), &shared),
                    ("fix", Some(Mend::Now(command))) if selected == Some(nth) => {
                        self.finish(cx);
                        cx.edit(command);
                    }
                    ("fix", _) if selected != Some(nth) => {
                        if let Some(command) = fault.repair(&english) {
                            self.finish(cx);
                            cx.edit(command);
                        }
                    }
                    _ => {}
                }
            }
            None => {}
        }
    }

    /// Opens the held glyph in Edit, at the drawing `layer`.
    fn open_drawing(&mut self, cx: &mut PlaceCx<'_>, layer: &str) {
        let place = Stand::at_master(&cx.view.doc.font, layer);
        let seen = Seen { layer: Some(layer.to_string()).filter(|id| !id.is_empty()), place, ..self.as_seen(cx) };
        cx.open_in_edit(seen);
    }

    /// Holds the glyph of the row after the held one's.
    pub(super) fn next_fault(&mut self, cx: &mut PlaceCx<'_>) {
        let problems = self.problems(&cx.view.doc.font);
        let bad: Vec<Arc<str>> = problems.iter().filter(|p| p.stops).map(|p| Arc::clone(&p.name)).collect();
        let list: Vec<Arc<str>> = problems.into_iter().map(|p| p.name).collect();
        let after = list.iter().position(|name| *name == cx.glyph).map(|i| list.get(i + 1).or(list.first()).cloned());
        let next = after.unwrap_or_else(|| faults::next(&bad, &cx.view.doc.font, &cx.glyph).or_else(|| list.first().cloned()));
        if let Some(name) = next {
            self.hold_fault(cx, &name);
            self.reveal = true;
        }
    }

    /// Holds `name` and stands its row open; a view of the glyphs shows what is wrong.
    fn hold_fault(&mut self, cx: &mut PlaceCx<'_>, name: &Arc<str>) {
        self.finish(cx);
        cx.hold(name);
        self.shut = false;
        if self.mode != Mode::Masters {
            self.mode = Mode::Letter;
            self.show_fault(cx, name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_masters_stand_in_lines_of_about_the_same_length() {
        let lines = |count: usize| (across(count), count.div_ceil(across(count)));
        assert_eq!([1, 3, 5, 6, 8, 12].map(lines), [(1, 1), (3, 1), (5, 1), (3, 2), (4, 2), (4, 3)]);
        assert_eq!(across(0), 1);
    }
}
