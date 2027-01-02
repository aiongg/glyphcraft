//! An axis as a line with a dot for each instance, and the line between the numbers inside a font and those users see: its points
//! are added, dragged and removed in a graph and beside it as pairs of numbers.
//!
//! Keys in the graph: the arrows move the point in hand by 1, with ⇧ by 10; with ⌥ ← and → take the one before or after it. Space
//! adds a point after it, Delete removes it.

use egui::{
    Align, Align2, CursorIcon, FontId, Key, Layout, Pos2, Rect, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use glyphcraft_kit::controls::{Face, fresh, icon_button, words, words_in};
use glyphcraft_kit::{Look, Way, gap, own, size, t, way};

use super::{edge, onward, stop, wide};
use crate::fields::Num;

/// The line of an axis, and a dot on it.
const LINE: f32 = 2.0;
const STOP: f32 = 5.0;
/// The least room for the number at an end, so that the lines of several axes begin and end at one place.
const END: f32 = 34.0;
/// The space around the line in the graph, and how far a point can be dragged into it, as a part of the line's room.
const INSET: f32 = 18.0;
const BEYOND: f64 = 0.08;
const DOT: f32 = 4.0;
/// How near to a point or the line a click counts for it.
const REACH: f32 = 8.0;
/// The room of the arrow between two numbers, and before the minus.
const ARROW: f32 = 32.0;
const BEFORE_MINUS: f32 = 28.0;

/// The width of [`MapRows`].
pub fn map_rows_wide() -> f32 {
    2.0 * size::FIELD + ARROW + BEFORE_MINUS + size::control()
}

/// A line with a dot at each of `stops`, from 0 at its left end to 1 at the right one, and the numbers at its `ends`.
/// It runs from the left in every language, as the graph does.
pub fn axis_line(ui: &mut Ui, ends: [&str; 2], stops: &[f32]) {
    let look = Look::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    let [from, to] = ends;
    let end = ends.iter().map(|words| wide(ui, words, Face::Plain, size::WORDS)).fold(END, f32::max);
    let said = |rect: Rect, text: &str| words_in(ui, rect, own(text), FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
    said(rect.with_max_x(rect.left() + end), from);
    if from != to {
        said(rect.with_min_x(rect.right() - end), to);
    }
    let line = rect.shrink2(vec2(end + gap::xs() + STOP, 0.0)).x_range();
    ui.painter().hline(line, rect.center().y, Stroke::new(LINE, look.track));
    for stop in stops.iter().filter(|stop| stop.is_finite()) {
        let at = line.min + line.span().max(0.0) * stop.clamp(0.0, 1.0);
        ui.painter().circle_filled(pos2(at, rect.center().y), STOP, look.hold);
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, format!("{}: {from} – {to}", stops.len())));
}

/// A point of the line: the number users see, and the one inside the font.
pub type MapPoint = (f64, f64);

/// Which point is in hand, for the graph and the numbers beside it.
#[derive(Default)]
pub struct MapHand {
    pub chosen: Option<usize>,
    /// The point that is dragged, and the graph as it was when the drag began: it keeps its scale.
    drag: Option<(usize, Span, Span)>,
    /// The point that was last brought into view among the numbers.
    revealed: Option<usize>,
}

impl MapHand {
    pub fn drags(&self) -> bool {
        self.drag.is_some()
    }
}

/// What a person did to the line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mapped {
    /// A point at this number inside the font.
    Added(f64),
    Moved(usize, MapPoint),
    Removed(usize),
}

/// The line in a graph: across the numbers inside the font, up those users see. `stops` are upright lines, such as the masters.
pub struct AxisMap<'a> {
    points: &'a [MapPoint],
    stops: &'a [f64],
}

impl<'a> AxisMap<'a> {
    pub fn new(points: &'a [MapPoint], stops: &'a [f64]) -> AxisMap<'a> {
        AxisMap { points, stops }
    }

    pub fn show(self, ui: &mut Ui, hand: &mut MapHand, room: egui::Vec2) -> Option<Mapped> {
        let points = self.points;
        let (place, _) = ui.allocate_exact_size(room, Sense::hover());
        let keys = stop(ui, ui.scope_id().with("axis map"), place);
        let response = ui.interact(place, keys.id.with("line"), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, format!("{} → {}", t("Internal"), t("External"))));
        let (across, up) = match hand.drag {
            Some((_, across, up)) => (across, up),
            None => (Span::of(points.iter().map(|point| point.1)), Span::of(points.iter().map(|point| point.0))),
        };
        let graph = Graph { place: place.shrink(INSET), across, up };
        let near = |at: Pos2| {
            let far = points.iter().map(|point| graph.at(*point).distance(at)).enumerate();
            far.filter(|(_, far)| *far <= REACH).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(at, _)| at)
        };
        let mut did = None;
        if fresh(ui) {
            if response.drag_started() || response.clicked() {
                keys.take(ui, false);
            }
            if response.drag_started()
                && let Some(at) = ui.input(|input| input.pointer.press_origin()).and_then(near)
            {
                (hand.chosen, hand.drag) = (Some(at), Some((at, across, up)));
            }
            if let (Some((at, ..)), Some(pointer)) = (hand.drag, response.interact_pointer_pos()) {
                let (seen, inside) = graph.numbers(pointer);
                let new = (up.rounded(seen), across.rounded(inside));
                did = points.get(at).is_some_and(|old| *old != new).then_some(Mapped::Moved(at, new));
            }
            if hand.drag.is_some() && !response.dragged() {
                hand.drag = None;
            }
            if let Some(at) = response.interact_pointer_pos().filter(|_| response.clicked()) {
                match near(at) {
                    Some(point) => hand.chosen = Some(point),
                    None if graph.on_line(at, points) => did = Some(Mapped::Added(across.rounded(graph.numbers(at).1))),
                    None => hand.chosen = None,
                }
            }
            if keys.has {
                did = pressed(ui, points, hand).or(did);
            }
        }
        let over = response.hover_pos();
        if hand.drag.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if over.is_some_and(|at| near(at).is_some()) {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        } else if over.is_some_and(|at| graph.on_line(at, points)) {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        graph.paint(ui, place, points, hand.chosen, self.stops);
        edge(ui, place, keys.ring);
        did
    }
}

/// What the keys do to the point in hand. An arrow without one takes the first point or the last.
fn pressed(ui: &Ui, points: &[MapPoint], hand: &mut MapHand) -> Option<Mapped> {
    let last = points.len().checked_sub(1)?;
    let (right, up, held, space, gone) = ui.input(|input| {
        let by = |more: Key, less: Key| input.num_presses(more) as f64 - input.num_presses(less) as f64;
        let gone = input.key_pressed(Key::Delete) || input.key_pressed(Key::Backspace);
        (by(Key::ArrowRight, Key::ArrowLeft), by(Key::ArrowUp, Key::ArrowDown), input.modifiers, input.key_pressed(Key::Space), gone)
    });
    if space {
        return Some(Mapped::Added(between(points, hand.chosen)));
    }
    let moves = right != 0.0 || up != 0.0;
    let Some(at) = hand.chosen.filter(|at| *at <= last) else {
        if moves {
            hand.chosen = Some(if right < 0.0 || up < 0.0 { last } else { 0 });
        }
        return None;
    };
    if gone {
        return Some(Mapped::Removed(at));
    }
    if held.alt {
        hand.chosen = Some(if right > 0.0 {
            at.saturating_add(1).min(last)
        } else if right < 0.0 {
            at.saturating_sub(1)
        } else {
            at
        });
        return None;
    }
    let step = if held.shift { 10.0 } else { 1.0 };
    let (seen, inside) = points.get(at)?;
    moves.then_some(Mapped::Moved(at, (seen + up * step, inside + right * step)))
}

/// Halfway from the point in hand to the next one, or from the first; after the last one, halfway back.
fn between(points: &[MapPoint], chosen: Option<usize>) -> f64 {
    let at = chosen.unwrap_or(0).min(points.len().saturating_sub(1));
    let inside = |at: usize| points.get(at).map(|point| point.1);
    let Some(from) = inside(at) else { return 0.0 };
    let Some(to) = inside(at.saturating_add(1)).or_else(|| inside(at.checked_sub(1)?)) else { return from + 1.0 };
    let middle = (from + to) / 2.0;
    let whole = middle.round();
    if whole != from && whole != to { whole } else { middle }
}

/// The points of the line as pairs of numbers under *Internal* and *External*, a minus at each. More than there is room for scroll.
pub struct MapRows<'a> {
    points: &'a [MapPoint],
    follows: bool,
}

impl<'a> MapRows<'a> {
    pub fn new(points: &'a [MapPoint]) -> MapRows<'a> {
        MapRows { points, follows: false }
    }

    /// The numbers come from elsewhere: they stand in parentheses, and none can be removed.
    pub fn follows(self, follows: bool) -> MapRows<'a> {
        MapRows { follows, ..self }
    }

    pub fn show(self, ui: &mut Ui, hand: &mut MapHand, height: f32) -> Option<Mapped> {
        let mut did = None;
        ui.allocate_ui_with_layout(vec2(map_rows_wide(), height), way::layout(Layout::top_down(Align::Min)), |ui| {
            ui.set_max_height(height);
            let look = Look::of(ui);
            ui.spacing_mut().item_spacing = vec2(0.0, gap::s());
            let (heads, _) = ui.allocate_exact_size(vec2(map_rows_wide(), size::control() - gap::xs()), Sense::hover());
            let way = Way::of(heads);
            words(ui, way.rect(heads.with_max_x(heads.left() + size::FIELD + ARROW - gap::xs())), "Internal", look.quiet);
            words(ui, way.rect(heads.with_min_x(heads.left() + size::FIELD + ARROW)), "External", look.quiet);
            let reveal = hand.chosen.filter(|_| hand.revealed != hand.chosen && !hand.drags());
            ScrollArea::vertical().auto_shrink([false, true]).max_height(ui.available_height()).show(ui, |ui| {
                for (at, (seen, inside)) in self.points.iter().copied().enumerate() {
                    let row = ui.push_id(at, |ui| ui.horizontal(|ui| did = self.row(ui, at, seen, inside, hand.chosen == Some(at)).or(did)).response);
                    if reveal == Some(at) {
                        ui.scroll_to_rect(row.inner.rect, None);
                    }
                }
            });
            if fresh(ui) && !hand.drags() {
                hand.revealed = hand.chosen;
            }
        });
        did
    }

    fn row(&self, ui: &mut Ui, at: usize, seen: f64, inside: f64, chosen: bool) -> Option<Mapped> {
        let look = Look::of(ui);
        if chosen {
            let room = ui.available_rect_before_wrap();
            let behind = Rect::from_min_size(pos2(room.left(), ui.cursor().top()), vec2(map_rows_wide(), size::control()));
            ui.painter().rect_filled(Way::of(room).rect(behind), size::RADIUS, look.chosen);
        }
        let mut did = None;
        if let Some(number) = Num::new("Internal", inside).follows(self.follows).show(ui, size::FIELD) {
            did = Some(Mapped::Moved(at, (seen, number)));
        }
        let (arrow, _) = ui.allocate_exact_size(vec2(ARROW, size::control()), Sense::hover());
        words_in(ui, arrow, onward(), FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
        if let Some(number) = Num::new("External", seen).follows(self.follows).show(ui, size::FIELD) {
            did = Some(Mapped::Moved(at, (number, inside)));
        }
        ui.add_space(BEFORE_MINUS);
        if icon_button(ui, "minus", "Remove Point", !self.follows) {
            did = Some(Mapped::Removed(at));
        }
        did
    }
}

/// The numbers an edge of the graph goes over.
#[derive(Clone, Copy)]
struct Span {
    from: f64,
    to: f64,
}

impl Span {
    /// All of `values`; some room around a single one.
    fn of(values: impl Iterator<Item = f64>) -> Span {
        let (from, to) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(from, to), value| (from.min(value), to.max(value)));
        if !from.is_finite() || !to.is_finite() {
            return Span { from: 0.0, to: 1000.0 };
        }
        let room = if to > from { 0.0 } else { (from.abs() * 0.1).max(1.0) };
        Span { from: from - room, to: to + room }
    }

    /// How far along `value` lies, from 0 to 1.
    fn share(self, value: f64) -> f32 {
        ((value - self.from) / (self.to - self.from).max(f64::MIN_POSITIVE)) as f32
    }

    fn at(self, share: f32) -> f64 {
        self.from + (self.to - self.from) * f64::from(share).clamp(-BEYOND, 1.0 + BEYOND)
    }

    /// A number as one drags to it: a whole one, on a short axis one with decimals.
    fn rounded(self, value: f64) -> f64 {
        let long = self.to - self.from;
        let parts = if long >= 20.0 {
            1.0
        } else if long >= 2.0 {
            10.0
        } else {
            100.0
        };
        (value * parts).round() / parts
    }
}

struct Graph {
    /// The room of the line.
    place: Rect,
    across: Span,
    up: Span,
}

impl Graph {
    fn at(&self, (seen, inside): MapPoint) -> Pos2 {
        let (width, height) = (self.place.width(), self.place.height());
        pos2(self.place.left() + width * self.across.share(inside), self.place.bottom() - height * self.up.share(seen))
    }

    fn numbers(&self, at: Pos2) -> MapPoint {
        let (width, height) = (self.place.width().max(1.0), self.place.height().max(1.0));
        (self.up.at((self.place.bottom() - at.y) / height), self.across.at((at.x - self.place.left()) / width))
    }

    /// Whether `at` is on the line; with a single point there is none yet, and every place counts.
    fn on_line(&self, at: Pos2, points: &[MapPoint]) -> bool {
        points.len() == 1
            || points.windows(2).any(|pair| {
                let [a, b] = pair else { return false };
                let (a, b) = (self.at(*a), self.at(*b));
                let way = b - a;
                let along = if way.length_sq() > 0.0 { ((at - a).dot(way) / way.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
                (a + way * along).distance(at) <= REACH
            })
    }

    fn paint(&self, ui: &Ui, paper: Rect, points: &[MapPoint], chosen: Option<usize>, stops: &[f64]) {
        let look = Look::of(ui);
        let painter = ui.painter().with_clip_rect(paper.intersect(ui.clip_rect()));
        painter.rect(paper, size::RADIUS, look.paper, Stroke::NONE, StrokeKind::Inside);
        for stop in stops {
            painter.vline(self.at((0.0, *stop)).x, paper.shrink(size::RADIUS).y_range(), Stroke::new(1.0, look.line));
        }
        let places: Vec<Pos2> = points.iter().map(|point| self.at(*point)).collect();
        painter.add(Shape::line(places.clone(), Stroke::new(1.5, look.text)));
        for (at, place) in places.iter().enumerate() {
            let on = chosen == Some(at);
            let (radius, fill) = if on { (DOT + 1.0, look.hold) } else { (DOT, look.paper) };
            painter.circle(*place, radius, fill, Stroke::new(1.5, if on { look.hold } else { look.text }));
        }
    }
}
