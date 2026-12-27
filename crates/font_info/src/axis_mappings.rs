//! 23.4.1 Axis Mappings: for each axis the numbers of the font beside those users see, in a graph and as pairs.
//!
//! What is changed stays in the dialog until Done, which writes all axes in one step of Undo.

use craft::keymap::{Chord, Key, Mods};
use craft::ui::runtime::keys::{capture, take_first_claimed};
use egui::{Align, Align2, FontId, Id, Layout, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, pos2, vec2};
use glyphcraft_interp::{mapping::check_points, params};
use glyphcraft_kit::controls::{fresh, icon_button, pick, words, words_in};
use glyphcraft_kit::engine::model::{Font, axes};
use glyphcraft_kit::{Cx, Look, Part, Value, gap, json, size};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::form::row;

const MAPPINGS: &str = "Axis Mappings";
const FIELD: f32 = 72.0;
/// The room of the pairs: two fields and a minus.
const PAIRS: f32 = FIELD * 2.0 + size::CONTROL + gap::S * 2.0;
/// How near to a point or the line a click counts for it.
const REACH: f32 = 8.0;
const DOT: f32 = 4.0;

/// A point: the number users see, and the one inside the font.
type Point = (f64, f64);

/// The points of an axis while the dialog is open.
struct Draft {
    tag: String,
    points: Vec<Point>,
    /// They follow from the masters and exports; the font has no mapping of its own for this axis.
    follows: bool,
    changed: bool,
}

#[derive(Default)]
pub struct AxisMappings {
    axis: usize,
    drafts: Vec<Draft>,
    point: Option<usize>,
    /// The point that is dragged, and the graph as it was when the drag began: it keeps its scale.
    drag: Option<(usize, Span, Span)>,
    said: String,
}

impl Part for AxisMappings {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        self.axis = self.axis.min(font.axes.len().saturating_sub(1));
        let Some(axis) = font.axes.get(self.axis) else {
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
            words(ui, place, "The font has no axes.", Look::of(ui).quiet);
            return;
        };
        row(ui, "Axis", |ui| {
            let names: Vec<String> = font.axes.iter().map(|axis| axis.name.clone()).collect();
            if let Some(chosen) = pick(ui, "Axis", self.axis, &names, 160.0).filter(|chosen| *chosen != self.axis) {
                (self.axis, self.point, self.drag) = (chosen, None, None);
                self.said.clear();
            }
        });
        ui.add_space(gap::S);
        if !self.drafts.iter().any(|draft| draft.tag == axis.tag) {
            self.drafts.push(Draft::of(font, self.axis, &axis.tag));
        }
        let masters: Vec<f64> = font.masters.iter().map(|master| master.location.design(&font.axes, self.axis)).collect();
        let Some(at) = self.drafts.iter().position(|draft| draft.tag == axis.tag) else { return };
        ui.push_id(self.axis, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap::M;
                let width = (ui.available_width() - PAIRS - gap::M).max(140.0);
                let height = (width * 0.95).max(200.0);
                self.graph(ui, at, &masters, vec2(width, height));
                ui.allocate_ui_with_layout(vec2(PAIRS, height), Layout::top_down(Align::Min), |ui| {
                    ui.set_max_height(height);
                    self.pairs(ui, font, at);
                });
            });
        });
        let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        words(ui, place, &self.said, Look::of(ui).bad);
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(font) = cx.font().filter(|_| button == "Done" && self.drafts.iter().any(|draft| draft.changed)) else { return true };
        let mut all = match params::axis_mappings(font) {
            Ok(all) => all,
            Err(e) => {
                self.said = e.to_string();
                return false;
            }
        };
        for draft in self.drafts.iter().filter(|draft| draft.changed) {
            all.retain(|(tag, _)| *tag != draft.tag);
            if !draft.follows {
                all.push((draft.tag.clone(), draft.points.clone()));
            }
        }
        let points = |points: &[Point]| Value::Object(points.iter().map(|(seen, inside)| (seen.to_string(), json!(inside))).collect());
        let value = Value::Object(all.iter().map(|(tag, list)| (tag.clone(), points(list))).collect());
        let had = font.info.params.get(MAPPINGS).is_some();
        let edit = if all.is_empty() { json!({"kind": "remove"}) } else { json!({"kind": "value", "value": value}) };
        if had || !all.is_empty() {
            cx.run("font.info.editRow", json!({"scope": "font", "row": {"kind": "param", "key": MAPPINGS}, "edit": edit}));
        }
        true
    }
}

impl Draft {
    fn of(font: &Font, axis: usize, tag: &str) -> Draft {
        let stored = params::axis_mappings(font).ok().and_then(|all| all.into_iter().find(|(known, _)| known == tag));
        match stored.filter(|(_, points)| !points.is_empty()) {
            Some((_, points)) => Draft { tag: tag.to_owned(), points, follows: false, changed: false },
            None => Draft { tag: tag.to_owned(), points: axes::mapping(font, axis).into_pairs(), follows: true, changed: false },
        }
    }
}

impl AxisMappings {
    /// Takes new points for an axis; `false` when the line would turn back.
    fn take(&mut self, draft: usize, points: Vec<Point>) -> bool {
        let Some(draft) = self.drafts.get_mut(draft) else { return false };
        let fits = check_points(&draft.tag, &points).is_ok();
        if fits {
            *draft = Draft { tag: std::mem::take(&mut draft.tag), points, follows: false, changed: true };
            self.said.clear();
        } else {
            "The line has to go up all the way, or down all the way.".clone_into(&mut self.said);
        }
        fits
    }

    /// Gives a point new numbers.
    fn set(&mut self, draft: usize, at: usize, point: Point) -> bool {
        let mut points = self.points(draft);
        match points.get_mut(at) {
            Some(old) => *old = point,
            None => return false,
        }
        self.take(draft, points)
    }

    /// Adds a point on the line, so that nothing changes until it is moved.
    fn add(&mut self, draft: usize, inside: f64) {
        let mut points = self.points(draft);
        if points.iter().any(|point| point.1 == inside) {
            return;
        }
        let mut backwards: Vec<Point> = points.iter().map(|(seen, inside)| (*inside, *seen)).collect();
        backwards.sort_by(|a, b| a.0.total_cmp(&b.0));
        let seen = axes::piecewise_linear_map(inside, &backwards);
        points.push(((seen * 1000.0).round() / 1000.0, inside));
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        if self.take(draft, points) {
            self.point = self.points(draft).iter().position(|point| point.1 == inside);
        }
    }

    /// Takes a point away. After the last one the numbers follow from the masters and exports again.
    fn remove(&mut self, font: &Font, draft: usize, at: usize) {
        let mut points = self.points(draft);
        if at < points.len() {
            points.remove(at);
        }
        self.point = None;
        if !points.is_empty() {
            self.take(draft, points);
            return;
        }
        let Some(old) = self.drafts.get_mut(draft) else { return };
        let Some(axis) = font.axes.iter().position(|axis| axis.tag == old.tag) else { return };
        let mut without = font.clone();
        if let Ok(rest) = params::set_axis_mappings(&font.info.params, &old.tag, &[]) {
            std::sync::Arc::make_mut(&mut without.info).params = rest;
        }
        *old = Draft { changed: true, ..Draft::of(&without, axis, &old.tag) };
    }

    fn points(&self, draft: usize) -> Vec<Point> {
        self.drafts.get(draft).map(|draft| draft.points.clone()).unwrap_or_default()
    }

    /// The pairs of numbers, with a minus at each and a plus under them.
    fn pairs(&mut self, ui: &mut Ui, font: &Font, draft: usize) {
        let points = self.points(draft);
        let follows = self.drafts.get(draft).is_some_and(|draft| draft.follows);
        let look = Look::of(ui);
        ui.spacing_mut().item_spacing = vec2(gap::S, gap::XS);
        ui.horizontal(|ui| {
            for name in ["Internal", "External"] {
                let (place, _) = ui.allocate_exact_size(vec2(FIELD, size::CONTROL), Sense::hover());
                words(ui, place, name, look.quiet);
            }
        });
        let height = (ui.available_height() - size::CONTROL - gap::S).max(size::CONTROL);
        ScrollArea::vertical().auto_shrink([false, true]).max_height(height).show(ui, |ui| {
            for (at, (seen, inside)) in points.iter().copied().enumerate() {
                ui.push_id(at, |ui| {
                    ui.horizontal(|ui| {
                        if self.point == Some(at) {
                            let behind = Rect::from_min_size(ui.cursor().min, vec2(PAIRS, size::CONTROL)).expand(2.0);
                            ui.painter().rect_filled(behind, 4.0, look.soft);
                        }
                        if let Some(number) = Num::new("Internal", inside).follows(follows).show(ui, FIELD) {
                            self.set(draft, at, (seen, number));
                        }
                        if let Some(number) = Num::new("External", seen).follows(follows).show(ui, FIELD) {
                            self.set(draft, at, (number, inside));
                        }
                        if icon_button(ui, "minus", "Remove the point", !follows) {
                            self.remove(font, draft, at);
                        }
                    });
                });
            }
        });
        if icon_button(ui, "plus", "Add a point", !points.is_empty()) && fresh(ui) {
            self.add(draft, between(&points, self.point));
        }
    }

    fn graph(&mut self, ui: &mut Ui, draft: usize, masters: &[f64], room: egui::Vec2) {
        let points = self.points(draft);
        let (place, response) = ui.allocate_exact_size(room, Sense::click_and_drag());
        let (across, up) = match self.drag {
            Some((_, across, up)) => (across, up),
            None => (Span::of(points.iter().map(|point| point.1)), Span::of(points.iter().map(|point| point.0))),
        };
        let graph = Graph { place: place.shrink(1.0), across, up };
        let near = |at: Pos2| {
            let far = points.iter().map(|point| graph.at(*point).distance(at)).enumerate();
            far.filter(|(_, far)| *far <= REACH).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(at, _)| at)
        };
        if fresh(ui) {
            if response.drag_started() || response.clicked() {
                // The arrow keys are for the point now, and no longer for a field.
                ui.memory_mut(|memory| memory.focused().into_iter().for_each(|field| memory.surrender_focus(field)));
            }
            if response.drag_started()
                && let Some(at) = ui.input(|input| input.pointer.press_origin()).and_then(near)
            {
                (self.point, self.drag) = (Some(at), Some((at, across, up)));
            }
            if let (Some((at, ..)), Some(pointer)) = (self.drag, response.interact_pointer_pos()) {
                let (seen, inside) = graph.numbers(pointer);
                let new = (seen.round(), inside.round());
                if points.get(at).is_some_and(|old| *old != new) {
                    // Where the line would turn back, the point stays at the last place that fits.
                    self.set(draft, at, new);
                }
            }
            if self.drag.is_some() && !response.dragged() {
                self.drag = None;
                self.said.clear();
            }
            if let Some(at) = response.interact_pointer_pos().filter(|_| response.clicked()) {
                match near(at) {
                    Some(point) => self.point = Some(point),
                    None if graph.on_line(at, &points) => self.add(draft, graph.numbers(at).1.round()),
                    None => self.point = None,
                }
            }
            self.keys(ui, draft);
        }
        if response.hover_pos().is_some_and(|at| near(at).is_some()) || self.drag.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        graph.paint(ui, &self.points(draft), self.point, masters);
    }

    /// The arrow keys move the chosen point by 1, with Shift by 10.
    fn keys(&mut self, ui: &Ui, draft: usize) {
        let Some(at) = self.point else { return };
        const ARROWS: [(Key, f64, f64); 4] = [(Key::Up, 1.0, 0.0), (Key::Down, -1.0, 0.0), (Key::Right, 0.0, 1.0), (Key::Left, 0.0, -1.0)];
        let steps = [(Mods::NONE, 1.0), (Mods { shift: true, ..Mods::NONE }, 10.0)];
        let moves: Vec<(Chord, Point)> =
            ARROWS.iter().flat_map(|(key, seen, inside)| steps.map(|(held, step)| (Chord::new(held, *key), (seen * step, inside * step)))).collect();
        let chords: Vec<Chord> = moves.iter().map(|(chord, _)| *chord).collect();
        let (ctx, owner) = (ui.ctx(), Id::unique("glyphcraft axis mappings arrows"));
        let pressed: Vec<Chord> = std::iter::from_fn(|| take_first_claimed(ctx, owner, &chords)).take(chords.len()).collect();
        // A field keeps its arrows.
        if !ctx.egui_wants_keyboard_input() {
            chords.iter().for_each(|chord| capture(ctx, owner, *chord));
        }
        for pressed in pressed {
            let by = moves.iter().find(|(chord, _)| *chord == pressed).map(|(_, by)| *by);
            if let (Some(by), Some(now)) = (by, self.points(draft).get(at)) {
                self.set(draft, at, (now.0 + by.0, now.1 + by.1));
            }
        }
    }
}

/// Halfway from the chosen point to the next one, or from the first; after the last one, halfway back.
fn between(points: &[Point], chosen: Option<usize>) -> f64 {
    let at = chosen.unwrap_or(0).min(points.len().saturating_sub(1));
    let inside = |at: usize| points.get(at).map(|point| point.1);
    let Some(from) = inside(at) else { return 0.0 };
    let Some(to) = inside(at.saturating_add(1)).or_else(|| inside(at.checked_sub(1)?)) else { return from + 1.0 };
    let middle = (from + to) / 2.0;
    let whole = middle.round();
    if whole != from && whole != to { whole } else { middle }
}

/// The numbers an edge of the graph goes over.
#[derive(Clone, Copy)]
struct Span {
    from: f64,
    to: f64,
}

impl Span {
    /// All of `values`, with some room at both ends.
    fn of(values: impl Iterator<Item = f64>) -> Span {
        let (from, to) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(from, to), value| (from.min(value), to.max(value)));
        let (from, to) = if from.is_finite() && to.is_finite() { (from, to) } else { (0.0, 1000.0) };
        let room = ((to - from) * 0.1).max(0.5);
        Span { from: from - room, to: to + room }
    }

    /// How far along `value` lies, from 0 to 1.
    fn share(self, value: f64) -> f32 {
        ((value - self.from) / (self.to - self.from).max(f64::MIN_POSITIVE)) as f32
    }

    fn at(self, share: f32) -> f64 {
        self.from + (self.to - self.from) * f64::from(share.clamp(0.0, 1.0))
    }
}

/// Internal goes across, External up.
struct Graph {
    place: Rect,
    across: Span,
    up: Span,
}

impl Graph {
    fn at(&self, (seen, inside): Point) -> Pos2 {
        let (width, height) = (self.place.width(), self.place.height());
        pos2(self.place.left() + width * self.across.share(inside), self.place.bottom() - height * self.up.share(seen))
    }

    fn numbers(&self, at: Pos2) -> Point {
        let (width, height) = (self.place.width().max(1.0), self.place.height().max(1.0));
        (self.up.at((self.place.bottom() - at.y) / height), self.across.at((at.x - self.place.left()) / width))
    }

    fn on_line(&self, at: Pos2, points: &[Point]) -> bool {
        points.windows(2).any(|pair| {
            let [a, b] = pair else { return false };
            let (a, b) = (self.at(*a), self.at(*b));
            let way = b - a;
            let along = if way.length_sq() > 0.0 { ((at - a).dot(way) / way.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
            (a + way * along).distance(at) <= REACH
        })
    }

    fn paint(&self, ui: &Ui, points: &[Point], chosen: Option<usize>, masters: &[f64]) {
        let look = Look::of(ui);
        let painter = ui.painter().with_clip_rect(self.place.expand(1.0).intersect(ui.clip_rect()));
        painter.rect(self.place, 4.0, look.paper, Stroke::new(1.0, look.edge), egui::StrokeKind::Inside);
        for master in masters {
            let x = self.at((0.0, *master)).x;
            painter.vline(x, self.place.y_range(), Stroke::new(1.0, look.line));
        }
        let places: Vec<Pos2> = points.iter().map(|point| self.at(*point)).collect();
        painter.add(egui::Shape::line(places.clone(), Stroke::new(1.5, look.text)));
        for (at, place) in places.iter().enumerate() {
            let on = chosen == Some(at);
            let (radius, fill) = if on { (DOT + 1.0, look.hold) } else { (DOT, look.paper) };
            painter.circle(*place, radius, fill, Stroke::new(1.5, if on { look.hold } else { look.text }));
        }
        let small = FontId::proportional(size::SMALL);
        let name = |align: Align2, text: &str| {
            words_in(ui, self.place.shrink(gap::S), text, small.clone(), look.quiet, align);
        };
        name(Align2::RIGHT_BOTTOM, "Internal");
        name(Align2::LEFT_TOP, "External");
    }
}
