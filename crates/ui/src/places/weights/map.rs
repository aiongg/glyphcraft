//! The map (card W5): two axes, the masters as squares, the styles as rings, and a cross at the place one looks at. A press
//! on a master or a style selects it; a drag leads the cross to any place, and to a master or style that is near.

use egui::{Align2, Key, PointerButton, Pos2, Rect, Role, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use glyphcraft_model::Font;
use glyphcraft_model::axes::{self, Mapping};

use super::axis::APART;
use super::fill;
use super::lists::{Listed, Listing, MastersWords, Pick};
use crate::places::PlaceCx;
use crate::places::kit::panel::{Choice, List};
use crate::places::kit::text::{number, say};
use crate::places::shared::axis_names;
use crate::places::shared::stand::Stand;
use crate::places::tokens::{Look, bold, font, part, size};

/// The map as wide as it gets, and its height.
pub const WIDE: f32 = 430.0;
pub const HIGH: f32 = 236.0;
/// The room beside the places: for the numbers of the axis that goes up, at the right, for the name over the map, and for
/// the numbers and the name under it.
const LEFT: f32 = 52.0;
const RIGHT: f32 = 28.0;
const OVER: f32 = 30.0;
const UNDER: f32 = 40.0;
/// How far a line goes on beyond the outermost places.
const ON: f32 = 14.0;
/// Axes the map has room to name; with more of them each name is a list to choose from.
const NAMED: usize = 2;
/// Half a master's square, a style's ring and the ring of the place one looks at.
const SQUARE: f32 = 5.0;
const RING: f32 = 4.5;
const EYE: f32 = 7.0;
/// How near to a master or a style a press takes it.
const NEAR: f32 = 12.0;
/// The room a number under the map needs.
const NUMBER: f32 = 30.0;
/// Most lines and numbers of an axis.
const MAX_STOPS: usize = 40;
/// What is left of something that lies elsewhere on an axis the map does not show.
const BEHIND: f32 = 0.4;
/// The list that chooses an axis.
const LIST: f32 = 132.0;

/// Which axes the map shows, by their tags, once the person chose them.
#[derive(Clone, Debug, Default)]
pub struct Map {
    across: Option<String>,
    up: Option<String>,
}

/// An axis of the map, in design units.
struct Side {
    axis: usize,
    low: f64,
    high: f64,
    /// The places of the masters and the styles, lowest first.
    stops: Vec<f64>,
    /// The same distance is the same factor: sizes.
    log: bool,
    unit: &'static str,
    /// From the places to the values the numbers show.
    map: Mapping,
}

impl Side {
    fn of(font: &Font, listing: &Listing, axis: usize) -> Side {
        let rows = listing.masters.iter().chain(&listing.styles);
        let mut stops: Vec<f64> = rows.map(|row| axes::design_value(&row.weight.location, axis)).filter(|v| v.is_finite()).collect();
        stops.sort_by(f64::total_cmp);
        stops.dedup_by(|a, b| (*a - *b).abs() < APART);
        let (low, high) = (stops.first().copied().unwrap_or_default(), stops.last().copied().unwrap_or_default());
        let sizes = font.axes.get(axis).is_some_and(|a| a.tag == "opsz");
        Side { axis, low, high, stops, log: sizes && low > 0.0, unit: if sizes { " pt" } else { "" }, map: axes::mapping(font, axis) }
    }

    fn has_room(&self) -> bool {
        self.high - self.low >= APART
    }

    /// Where `v` lies between the ends, 0 to 1; in the middle where everything lies at one place.
    fn share(&self, v: f64) -> f32 {
        let share = if self.log { (v / self.low).ln() / (self.high / self.low).ln() } else { (v - self.low) / (self.high - self.low) };
        if self.has_room() && share.is_finite() { share.clamp(0.0, 1.0) as f32 } else { 0.5 }
    }

    /// The place at `share` whose value is a whole number.
    fn at(&self, share: f32) -> f64 {
        let share = f64::from(share.clamp(0.0, 1.0));
        let v = if self.log { self.low * (self.high / self.low).powf(share) } else { self.low + (self.high - self.low) * share };
        let whole = self.map.to_design(self.map.to_user(v).round());
        if self.has_room() && whole.is_finite() { whole.max(self.low).min(self.high) } else { self.low }
    }
}

/// The map as it stands on the screen.
struct Frame {
    inner: Rect,
    across: Side,
    /// `None` for a font with one axis, whose map is a line.
    up: Option<Side>,
}

impl Frame {
    fn at(&self, location: &[f64]) -> Pos2 {
        let share = |side: &Side| side.share(axes::design_value(location, side.axis));
        let y = self.up.as_ref().map_or(self.inner.center().y, |up| self.inner.bottom() - share(up) * self.inner.height());
        pos2(self.inner.left() + share(&self.across) * self.inner.width(), y)
    }

    fn shows(&self, axis: usize) -> bool {
        self.across.axis == axis || self.up.as_ref().is_some_and(|up| up.axis == axis)
    }

    /// The place under `p`: `held` on the axes the map does not show.
    fn place(&self, p: Pos2, held: &[f64]) -> Vec<f64> {
        let mut to = held.to_vec();
        let mut put = |side: &Side, share: f32| {
            if let Some(slot) = to.get_mut(side.axis) {
                *slot = side.at(share);
            }
        };
        put(&self.across, (p.x - self.inner.left()) / self.inner.width().max(1.0));
        if let Some(up) = &self.up {
            put(up, (self.inner.bottom() - p.y) / self.inner.height().max(1.0));
        }
        to
    }
}

impl Map {
    /// The two axes that show: those the person chose, else that of the weights and the first other one with several places.
    fn sides(&self, cx: &PlaceCx<'_>, listing: &Listing) -> Option<(Side, Option<Side>)> {
        let doc = &cx.view.doc;
        let count = doc.font.axes.len();
        let chosen = |tag: &Option<String>| tag.as_ref().and_then(|tag| doc.font.axes.iter().position(|a| a.tag == *tag));
        let across = chosen(&self.across).or(doc.along).unwrap_or(0);
        if across >= count {
            return None;
        }
        let side = |axis: usize| Side::of(&doc.font, listing, axis);
        let others = || (0..count).filter(|i| *i != across);
        let up = chosen(&self.up).filter(|i| *i != across).or_else(|| others().find(|i| side(*i).has_room())).or_else(|| others().next());
        Some((side(across), up.map(side)))
    }

    /// Draws the map into `rect`. Gives what was pressed.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, rect: Rect, listing: &Listing, words: &MastersWords) -> Option<Pick> {
        let (across, up) = self.sides(cx, listing)?;
        let held = cx.view.weight().map(|w| w.location.clone()).unwrap_or_default();
        // The lists stand over the lines and under the numbers.
        let lists = cx.view.doc.font.axes.len() > NAMED;
        let (over, under) = if lists { (part::field() + ON + part::XS, part::field() + ON + part::M) } else { (OVER, UNDER) };
        let inner = Rect::from_min_max(pos2(rect.left() + LEFT, rect.top() + over), pos2(rect.right() - RIGHT, rect.bottom() - under));
        let frame = Frame { inner, across, up };

        let id = cx.slot.with("masters.map");
        let response = ui.interact(rect, id, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, words.map.as_str()));
        self.lines(ui, &frame, rect);
        cross(ui, &frame, rect, &held);
        // The styles first, so that a master lies over the style at its place.
        for row in listing.styles.iter().chain(&listing.masters) {
            dot(ui, &frame, row, &held, id, words);
        }
        let eye = frame.at(&held);
        ui.painter().circle_stroke(eye, EYE, Stroke::new(2.0, Look::of(ui).hold));
        self.names(ui, cx, &frame, rect, words);

        let p = response.interact_pointer_pos().filter(|_| response.clicked() || response.dragged_by(PointerButton::Primary))?;
        let near = nearest(&frame, listing, &held, p);
        if response.clicked()
            && let Some(row) = near
        {
            return Some(row.pick.clone());
        }
        // Of two masters at one spot it is the one whose row that is.
        let to = near.map_or_else(|| Stand::new(frame.place(p, &held), None), |row| Stand::of(&row.weight));
        if response.clicked() {
            // A press where one stands already counts as going there too.
            cx.move_to(to);
        } else if ui.input(|i| i.key_pressed(Key::Escape)) {
            // Edit puts its line back.
            ui.ctx().stop_dragging();
        } else if to.clone().settled(&cx.view.doc.font) != cx.stand() {
            cx.drag_to(to);
        }
        None
    }

    /// The lines at the places of the masters and styles, with their numbers.
    fn lines(&self, ui: &Ui, frame: &Frame, rect: Rect) {
        let look = &Look::of(ui);
        let (inner, face, hair) = (frame.inner, font(size::CAPTION), Stroke::new(1.0, look.hair));
        let across = &frame.across;
        let mut free = f32::NEG_INFINITY;
        for v in across.stops.iter().take(MAX_STOPS) {
            let x = inner.left() + across.share(*v) * inner.width();
            ui.painter().vline(x, inner.top() - ON..=inner.bottom() + part::XS, hair);
            if x >= free {
                free = x + NUMBER;
                say(
                    ui,
                    pos2(x, inner.bottom() + ON),
                    Align2::CENTER_CENTER,
                    &format!("{}{}", number(across.map.to_user(*v)), across.unit),
                    face.clone(),
                    look.quiet,
                );
            }
        }
        let Some(up) = &frame.up else { return };
        let mut free = f32::INFINITY;
        for v in up.stops.iter().take(MAX_STOPS) {
            let y = inner.bottom() - up.share(*v) * inner.height();
            ui.painter().hline(rect.left() + part::M..=inner.right() + ON, y, hair);
            if y <= free {
                free = y - ON;
                say(
                    ui,
                    pos2(rect.left() + part::XS, y - part::S),
                    Align2::LEFT_CENTER,
                    &format!("{}{}", number(up.map.to_user(*v)), up.unit),
                    face.clone(),
                    look.quiet,
                );
            }
        }
    }

    /// The names of the axes; in a font with more than [`NAMED`] lists to choose others from.
    fn names(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, frame: &Frame, rect: Rect, words: &MastersWords) {
        let look = &Look::of(ui);
        let all = &cx.view.doc.font.axes;
        let names: Vec<String> = all.iter().map(|axis| axis_names::called(ui, &axis.tag, &axis.name)).collect();
        if all.len() <= NAMED {
            let name = |i: usize| names.get(i).map_or("", String::as_str);
            let face = bold(size::CAPTION);
            say(ui, pos2(rect.right() - part::L, rect.bottom() - part::M), Align2::RIGHT_CENTER, name(frame.across.axis), face.clone(), look.quiet);
            if let Some(up) = &frame.up {
                say(ui, pos2(rect.left() + 2.0 * part::L, rect.top() + part::M), Align2::LEFT_CENTER, name(up.axis), face, look.quiet);
            }
            return;
        }
        let Some(up) = frame.up.as_ref().map(|up| up.axis) else { return };
        let across = frame.across.axis;
        let choices: Vec<Choice<usize>> = names.into_iter().enumerate().map(|(i, name)| Choice::new(i, name)).collect();
        let small = vec2(LIST.min(rect.width() / 2.0), part::field());
        let under = Rect::from_min_size(pos2(rect.right() - part::XS - small.x, rect.bottom() - small.y), small);
        let over = Rect::from_min_size(rect.min + vec2(part::XS, 0.0), small);
        let mut now = (across, up);
        if let Some(to) = List::new(words.across.as_str(), Some(&across), &choices).show(ui, under) {
            now = if to == up { (up, across) } else { (to, up) };
        }
        if let Some(to) = List::new(words.up.as_str(), Some(&up), &choices).show(ui, over) {
            now = if to == across { (up, across) } else { (across, to) };
        }
        if now != (across, up) {
            let tag = |i: usize| all.get(i).map(|a| a.tag.clone());
            (self.across, self.up) = (tag(now.0), tag(now.1));
        }
    }
}

/// The master or the style a press at `p` takes: the nearest, a master before a style, and what lies where one looks on
/// the axes the map does not show before what lies behind.
fn nearest<'l>(frame: &Frame, listing: &'l Listing, held: &[f64], p: Pos2) -> Option<&'l Listed> {
    let rows = listing.masters.iter().chain(&listing.styles);
    let near = rows.filter(|row| frame.at(&row.weight.location).distance(p) < NEAR);
    near.min_by_key(|row| (behind(frame, row, held), frame.at(&row.weight.location).distance(p).round() as i32))
}

/// Whether it lies elsewhere than `held` on an axis the map does not show.
fn behind(frame: &Frame, row: &Listed, held: &[f64]) -> bool {
    row.weight.location.iter().zip(held).enumerate().any(|(axis, (a, b))| !frame.shows(axis) && (a - b).abs() >= APART)
}

/// The dashed lines through the place one looks at.
fn cross(ui: &Ui, frame: &Frame, rect: Rect, held: &[f64]) {
    let stroke = Stroke::new(1.0, Look::of(ui).hold);
    let (eye, inner) = (frame.at(held), frame.inner);
    let line = |from: Pos2, to: Pos2| ui.painter().extend(Shape::dashed_line(&[from, to], stroke, 3.0, 3.0));
    line(pos2(eye.x, inner.top() - ON), pos2(eye.x, inner.bottom() + part::XS));
    if frame.up.is_some() {
        line(pos2(rect.left() + part::S, eye.y), pos2(inner.right() + ON, eye.y));
    }
}

fn dot(ui: &Ui, frame: &Frame, row: &Listed, held: &[f64], id: egui::Id, words: &MastersWords) {
    let look = &Look::of(ui);
    let at = frame.at(&row.weight.location);
    let faint = |colour: egui::Color32| if behind(frame, row, held) { colour.gamma_multiply(BEHIND) } else { colour };
    if let Pick::Master(_) = row.pick {
        ui.painter().rect_filled(Rect::from_center_size(at, Vec2::splat(2.0 * SQUARE)), 0.0, faint(look.icon));
    } else {
        ui.painter().circle(at, RING, look.paper, Stroke::new(1.5, faint(look.between)));
    }
    // What it is called, for assistive technology and the control channel; the map takes the presses.
    let area = Rect::from_center_size(at, Vec2::splat(2.0 * SQUARE));
    let name = fill(words.on_map.as_str(), "name", &row.weight.name);
    let named = ui.interact(area, id.with(("dot", &row.pick)), Sense::hover());
    named.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
}
