//! The page Axes: the map of what lies on the axes of the font, and the axes with their names, tags and order.
//!
//! On the map a filled dot is a drawing and a small one a calculated style; a ring is around the place one holds. A
//! press holds a place. A drag, or Alt with an arrow, moves the style or the drawing there, as one undo step. Its ends
//! on both axes stay as they were when the drag began, so the dots do not slide away under the pointer.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::{ColumnKey, ColumnWidth, DisplayOrder, EditEvent, GesturePhase, ItemSource, Selection, SelectionChange};
use craft::ui::contract::{
    Bind, CollectionEvent, ColumnSpec, Entry, Props as _, ReorderMove, ReorderRule, ShowCollection as _, ToggleColumn, Trigger,
};
use craft::ui::list::{List, ListRow, RowInk, ToggleCell};
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::text::TextField;
use egui::{
    Align, Align2, EventFilter, Id, Key, Layout, Modifiers, PointerButton, Pos2, Rect, Role, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use glyphcraft_engine::cmd::variation_tools::usual_places;
use glyphcraft_model::{Axis, Font, axes};
use serde_json::{Value, json};

use crate::icons;
use crate::places::kit::text::lay_line;
use crate::places::kit::{self, lay, number, say};
use crate::places::shared::doc::Doc;
use crate::places::tokens::{Look, font, gap, size};
use crate::places::weights::WeightsWords;
use crate::places::weights::axis::APART;
use crate::places::weights::family::{self, Family, Style};
use crate::places::{PlaceCx, inset};

craft::ui::words! {
    /// The words of the page Axes.
    pub struct AxesWords {
        map: "glyphcraftStylesAxes.map" = "Map of styles";
        /// A dot of the map.
        on_map: "glyphcraftStylesAxes.onMap" = "{name} on map";
        /// Beside the drawing the font starts from.
        start: "glyphcraftStylesAxes.start" = "Start";
        across: "glyphcraftStylesAxes.across" = "Across";
        up: "glyphcraftStylesAxes.up" = "Up";
        /// The undo step of a drag on the map.
        move_step: "glyphcraftStylesAxes.moveStep" = "Move {name}";
        list: "glyphcraftStylesAxes.list" = "Axes of the font";
        tag: "glyphcraftStylesAxes.tag" = "Tag {axis}";
        row_menu: "glyphcraftStylesAxes.rowMenu" = "Axis";
        take_out: "glyphcraftStylesAxes.takeOut" = "Take out";
        take_out_one: "glyphcraftStylesAxes.takeOutOne" = "Take out with 1 drawing";
        take_out_many: "glyphcraftStylesAxes.takeOutMany" = "Take out with {count} drawings";
        add: "glyphcraftStylesAxes.add" = "Add axis";
        weight: "glyphcraftStylesAxes.weight" = "Weight";
        width: "glyphcraftStylesAxes.width" = "Width";
        slant: "glyphcraftStylesAxes.slant" = "Slant";
        italic: "glyphcraftStylesAxes.italic" = "Italic";
        optical: "glyphcraftStylesAxes.optical" = "Optical size";
        other: "glyphcraftStylesAxes.other" = "Other\u{2026}";
        numbers: "glyphcraftStylesAxes.numbers" = "Numbers\u{2026}";
        tag_length: "glyphcraftStylesAxes.tagLength" = "A tag has 4 characters";
        tag_used: "glyphcraftStylesAxes.tagUsed" = "Tag in use: {tag}";
        name_used: "glyphcraftStylesAxes.nameUsed" = "Name in use: {name}";
        stays: "glyphcraftStylesAxes.stays" = "Cannot be taken out";
    }
}

/// The height of the map with two axes, and with one in Compact.
const TALL: std::ops::RangeInclusive<f32> = 136.0..=240.0;
const FLAT: f32 = 64.0;
/// Room between the edge of the map and what lies outermost.
const MARGIN: f32 = 12.0;
/// The radius of a drawing's dot, of a calculated style's, and of the ring around what one holds.
const DRAWN: f32 = 5.0;
const CALCULATED: f32 = 3.0;
const RING: f32 = 8.0;
/// How far from a dot a press takes it, and how near to the place of another one a drag goes there.
const REACH: f32 = 10.0;
const NEAR: f32 = 4.0;
/// How far the map goes on beyond what lies outermost, as a part of the axis: a drawing can be dragged there.
const BEYOND: f64 = 0.12;
/// Most dots whose names are tried, most lines of drawings, and most names in a tooltip.
const MAX_NAMES: usize = 40;
const MAX_LINES: usize = 40;
const MAX_TOLD: usize = 3;
/// Most characters the field of a tag takes. More than a tag has, so that too long a one is told and not cut.
const TAG_LIMIT: usize = 16;

const EYE: ColumnKey = ColumnKey::new("eye");
const NAME: ColumnKey = ColumnKey::new("name");
const TAG: ColumnKey = ColumnKey::new("tag");
/// Stands for the dialog in the menu that adds an axis.
const OTHER: &str = "";

/// `text` with `{name}` filled in.
fn fill(text: &str, name: &str, value: &str) -> String {
    text.replace(&format!("{{{name}}}"), value)
}

/// Where an axis on which everything lies at one place goes from and to, in the numbers it usually has.
fn usual(tag: &str, v: f64) -> (f64, f64) {
    match tag {
        "wght" => (100.0, 900.0),
        "wdth" => (50.0, 200.0),
        "slnt" => (-20.0, 0.0),
        "ital" => (0.0, 1.0),
        "opsz" => (6.0, 144.0),
        _ => (v - 100.0, v + 100.0),
    }
}

/// An axis of the map.
#[derive(Clone, Debug)]
struct Side {
    /// Its place among the font's axes.
    axis: usize,
    /// The ends of the map, in design units like all values here.
    from: f64,
    to: f64,
    /// Where something is drawn, and where anything lies, lowest first.
    stops: Vec<f64>,
    places: Vec<f64>,
    map: axes::Mapping,
}

impl Side {
    fn of(font: &Font, family: &Family, axis: usize) -> Side {
        let sorted = |mut list: Vec<f64>| {
            list.sort_by(f64::total_cmp);
            list.dedup_by(|a, b| (*a - *b).abs() < APART);
            list
        };
        let stops = sorted(font.masters.iter().map(|m| axes::design_value(&m.location, axis)).collect());
        let places = sorted(family.styles.iter().map(|s| axes::design_value(&s.weight.location, axis)).collect());
        let (mut low, mut high) = (places.first().copied().unwrap_or_default(), places.last().copied().unwrap_or_default());
        if high - low < APART {
            let (from, to) = usual(font.axes.get(axis).map_or("", |a| a.tag.as_str()), low);
            (low, high) = (low.min(from), high.max(to));
        }
        let more = (high - low) * BEYOND;
        Side { axis, from: low - more, to: high + more, stops, places, map: axes::mapping(font, axis) }
    }

    /// Where `v` lies between the ends, 0 to 1.
    fn part(&self, v: f64) -> f32 {
        let part = (v - self.from) / (self.to - self.from);
        if part.is_finite() { part.clamp(0.0, 1.0) as f32 } else { 0.5 }
    }

    /// The place at `part` of `long` points: that of another dot when it is near one, else a whole number of those a user
    /// of the font sees.
    fn at(&self, part: f32, long: f32) -> f64 {
        let v = self.from + (self.to - self.from) * f64::from(part.clamp(0.0, 1.0));
        let near = self.places.iter().copied().min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs()));
        near.filter(|near| (self.part(*near) - part).abs() * long <= NEAR).unwrap_or_else(|| self.whole(v, 0.0))
    }

    /// `v` at a whole number of those a user sees, `by` further.
    fn whole(&self, v: f64, by: f64) -> f64 {
        let whole = self.map.to_design(self.map.to_user(v).round() + by);
        if whole.is_finite() { whole } else { v }
    }

    /// `v` between the drawings, where a style can be calculated; one that lies beyond them at `was` can stay there.
    fn between(&self, was: f64, v: f64) -> f64 {
        match (self.stops.first(), self.stops.last()) {
            (Some(low), Some(high)) if high - low >= APART => v.max(low.min(was)).min(high.max(was)),
            _ => was,
        }
    }

    /// Whether `v` lies beyond the drawings.
    fn beyond(&self, v: f64) -> bool {
        let (low, high) = (self.stops.first(), self.stops.last());
        low.is_some_and(|low| v < low - APART) || high.is_some_and(|high| v > high + APART)
    }

    fn shown(&self, location: &[f64]) -> String {
        number(self.map.to_user(axes::design_value(location, self.axis)))
    }
}

/// The map as it stands on the screen.
struct Frame {
    rect: Rect,
    across: Side,
    /// `None` for a font with one axis, whose map is a line.
    up: Option<Side>,
}

impl Frame {
    fn at(&self, location: &[f64]) -> Pos2 {
        let part = |side: &Side| side.part(axes::design_value(location, side.axis));
        let x = self.rect.left() + part(&self.across) * self.rect.width();
        let y = self.up.as_ref().map_or(self.rect.center().y, |up| self.rect.bottom() - part(up) * self.rect.height());
        pos2(x, y)
    }

    fn sides(&self) -> impl Iterator<Item = &Side> {
        std::iter::once(&self.across).chain(self.up.as_ref())
    }

    /// The numbers of a place on the axes the map shows.
    fn numbers(&self, location: &[f64]) -> String {
        self.sides().map(|side| side.shown(location)).collect::<Vec<_>>().join(", ")
    }
}

/// A style on the map.
struct Dot {
    /// Its place in the family.
    style: usize,
    at: Pos2,
    drawn: bool,
    held: bool,
    /// It lies elsewhere than what one holds on an axis the map does not show.
    behind: bool,
    /// It lies beyond the drawings.
    beyond: bool,
}

/// The dots, what one holds and what is drawn first.
fn dots(frame: &Frame, family: &Family, held: &[f64]) -> Vec<Dot> {
    let shows = |axis: usize| frame.sides().any(|side| side.axis == axis);
    let one = |(style, s): (usize, &Style)| {
        let location = &s.weight.location;
        let apart = |(axis, (a, b)): (usize, (&f64, &f64))| !shows(axis) && (a - b).abs() >= APART;
        Dot {
            style,
            at: frame.at(location),
            drawn: s.weight.drawn.is_some(),
            held: family::same(location, held),
            behind: location.iter().zip(held).enumerate().any(apart),
            beyond: frame.sides().any(|side| side.beyond(axes::design_value(location, side.axis))),
        }
    };
    let mut dots: Vec<Dot> = family.styles.iter().enumerate().map(one).collect();
    dots.sort_by_key(|d| (!d.held, d.behind, !d.drawn));
    dots
}

/// The dot a press at `p` takes: the nearest, and of several at one place the first of [`dots`].
fn hit(dots: &[Dot], p: Pos2) -> Option<&Dot> {
    dots.iter().filter(|d| d.at.distance(p) <= REACH).min_by_key(|d| d.at.distance(p).round() as i32)
}

/// A style or a drawing on its way to another place. Everything is worked out from the font as it was at the beginning.
struct Drag {
    font: Arc<Font>,
    family: Rc<Family>,
    /// Its place in the family.
    style: usize,
    across: Side,
    up: Option<Side>,
    /// From the pointer to the middle of the dot.
    grab: Vec2,
    /// Where it is now, on every axis.
    at: Vec<f64>,
    label: String,
    /// The change is open.
    begun: bool,
}

impl Drag {
    fn new(font: &Arc<Font>, family: &Rc<Family>, style: usize, frame: &Frame, grab: Vec2, words: &AxesWords) -> Option<Drag> {
        let moving = family.styles.get(style)?;
        Some(Drag {
            font: Arc::clone(font),
            family: Rc::clone(family),
            style,
            across: frame.across.clone(),
            up: frame.up.clone(),
            grab,
            at: moving.weight.location.clone(),
            label: fill(words.move_step.as_str(), "name", &moving.weight.name),
            begun: false,
        })
    }

    fn style(&self) -> Option<&Style> {
        self.family.styles.get(self.style)
    }

    /// Whether `other` goes along: the styles made of a drawing go with it.
    fn takes(&self, at: usize, other: &Style) -> bool {
        at == self.style || (other.weight.drawn.is_some() && self.style().is_some_and(|s| s.weight.drawn == other.weight.drawn))
    }

    /// Goes to `x` and `y`. `false` when that is where it is, or where another style lies.
    fn put(&mut self, x: f64, y: Option<f64>) -> bool {
        let Some(style) = self.style() else { return false };
        let was = &style.weight.location;
        let mut at = was.clone();
        for (side, v) in std::iter::once((&self.across, x)).chain(self.up.as_ref().zip(y)) {
            let v = if style.weight.drawn.is_some() { v } else { side.between(axes::design_value(was, side.axis), v) };
            if let Some(slot) = at.get_mut(side.axis) {
                *slot = v;
            }
        }
        let taken = |(i, other): (usize, &Style)| !self.takes(i, other) && family::same(&other.weight.location, &at);
        let free = family::same(&at, was) || !self.family.styles.iter().enumerate().any(taken);
        if !free || family::same(&at, &self.at) || !at.iter().all(|v| v.is_finite()) {
            return false;
        }
        self.at = at;
        true
    }

    /// Follows the pointer at `p`; `straight` keeps to one axis. Returns whether it moved.
    fn lead(&mut self, frame: &Frame, p: Pos2, straight: bool) -> bool {
        let Some(style) = self.style() else { return false };
        let was = &style.weight.location;
        let (from, to, rect) = (frame.at(was), p + self.grab, frame.rect);
        let (wide, high) = (rect.width().max(1.0), rect.height().max(1.0));
        let mut x = self.across.at((to.x - rect.left()) / wide, wide);
        let mut y = self.up.as_ref().map(|up| up.at((rect.bottom() - to.y) / high, high));
        if straight && let Some(up) = &self.up {
            if (to.x - from.x).abs() >= (to.y - from.y).abs() {
                y = Some(axes::design_value(was, up.axis));
            } else {
                x = axes::design_value(was, self.across.axis);
            }
        }
        self.put(x, y)
    }

    /// Whether the style has to move by itself from `from` to `to`, and cannot take the point of the axis's numbers
    /// along: a drawing lies on that point, or the way leads past another place.
    fn alone(&self, axis: usize, from: f64, to: f64) -> bool {
        let drawings = || self.font.masters.iter().map(|m| axes::design_value(&m.location, axis));
        let styles = self.font.instances.iter().filter(|i| i.kind.is_none()).map(|i| axes::design_value(&i.location, axis));
        let (low, high) = (from.min(to) - APART, from.max(to) + APART);
        drawings().any(|v| (v - from).abs() < APART) || drawings().chain(styles).any(|v| (v - from).abs() >= APART && v > low && v < high)
    }

    /// The whole change, from the font as it was.
    fn command(&self) -> Option<CommandRef> {
        let style = self.style()?;
        let mut steps: Vec<Value> = Vec::new();
        for side in std::iter::once(&self.across).chain(self.up.as_ref()) {
            let tag = self.font.axes.get(side.axis)?.tag.as_str();
            let (from, to) = (axes::design_value(&style.weight.location, side.axis), axes::design_value(&self.at, side.axis));
            let line = Family { styles: Vec::new(), along: Some(side.axis) };
            for (_, one) in self.family.styles.iter().enumerate().filter(|(i, other)| self.takes(*i, other)) {
                let alone = one.instance.filter(|_| one.weight.drawn.is_none() && self.alone(side.axis, from, to));
                if let Some(index) = alone {
                    steps.push(json!({ "command": "font.instance.set", "params": { "instances": [{ "index": index }], "axes": { tag: to } } }));
                } else if let Some(Value::Array(more)) =
                    family::move_to(&self.font, &line, one, (side.axis, tag), to, &self.label).params.get("steps")
                {
                    steps.extend(more.iter().cloned());
                }
            }
        }
        Some(CommandRef::with_params("command.batch", json!({ "label": self.label, "steps": steps })))
    }
}

/// What the page keeps.
#[derive(Default)]
pub struct Axes {
    /// The tags of the axes the map shows across and up, once the person chose them.
    across: Option<String>,
    up: Option<String>,
    /// The styles of the font they were read from.
    family: Option<(Arc<Font>, Rc<Family>)>,
    /// The drag under way.
    drag: Option<Drag>,
    /// A drag that goes on in the next pass: first its dot is held, which ends whatever change is open.
    waiting: Option<Drag>,
    /// Where a style was put, to be held there in the next pass.
    follow: Option<Vec<f64>>,
    /// The chosen row of the list.
    row: Option<usize>,
}

impl Axes {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<AxesWords>();
        let doc = Rc::clone(&cx.view.doc);
        if doc.font.axes.is_empty() {
            (self.drag, self.waiting, self.follow) = (None, None, None);
        } else {
            inset(ui, gap::S, |ui| self.map(ui, cx, &doc, &words));
            ui.add_space(gap::S);
            inset(ui, gap::XS, |ui| self.list(ui, cx, &doc, &words));
            ui.add_space(gap::S);
        }
        inset(ui, gap::S, |ui| {
            add_axis(ui, cx, &doc, &words);
            if !doc.font.axes.is_empty() && kit::row(ui, None, words.numbers.as_str(), "", false).clicked() {
                cx.fire(CommandRef::new("axisMappings.showDialog"));
            }
        });
    }

    pub fn settle(&mut self) {
        self.drag = None;
    }

    fn family(&mut self, doc: &Doc) -> Rc<Family> {
        match &self.family {
            Some((seen, family)) if Arc::ptr_eq(seen, &doc.font) => Rc::clone(family),
            _ => {
                let family = Rc::new(Family::read(doc));
                self.family = Some((Arc::clone(&doc.font), Rc::clone(&family)));
                family
            }
        }
    }

    /// The axes the map shows: those the person chose, else that of the row of weights and the first other one there are
    /// drawings along.
    fn shown(&self, doc: &Doc) -> Option<(usize, Option<usize>)> {
        let count = doc.font.axes.len();
        let chosen = |tag: &Option<String>| tag.as_ref().and_then(|tag| doc.font.axes.iter().position(|a| a.tag == *tag));
        let across = chosen(&self.across).or(doc.along).or((count > 0).then_some(0)).filter(|i| *i < count)?;
        let drawn = || doc.scales.iter().map(|s| s.axis).find(|i| *i != across);
        let up = chosen(&self.up).filter(|i| *i != across).or_else(drawn).or_else(|| (0..count).find(|i| *i != across));
        Some((across, up))
    }

    fn map(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, doc: &Rc<Doc>, words: &AxesWords) {
        let Some((across, up)) = self.shown(doc) else { return };
        let family = self.family(doc);
        let held = cx.view.weight().map(|w| w.location.clone()).unwrap_or_default();
        if let Some(at) = self.follow.take()
            && !family::same(&at, &held)
            && family.styles.iter().any(|s| family::same(&s.weight.location, &at))
        {
            cx.hold_at(&at);
        }
        if let Some(drag) = self.waiting.take()
            && Arc::ptr_eq(&drag.font, &doc.font)
            && ui.input(|i| i.pointer.primary_down())
        {
            self.drag = Some(drag);
        }
        if self.drag.as_ref().is_some_and(|d| d.begun) && !cx.changing() {
            self.drag = None;
        }

        let mut chosen = (across, up);
        if let Some(now) = up
            && let Some(to) = axis_line(ui, doc, words.up.as_str(), now)
        {
            chosen = if to == across { (now, Some(to)) } else { (across, Some(to)) };
        }
        let high = if up.is_some() { ui.available_width().clamp(*TALL.start(), *TALL.end()) } else { size::line(FLAT) };
        let rect = ui.allocate_space(vec2(ui.available_width(), high)).1;
        if let Some(to) = axis_line(ui, doc, words.across.as_str(), across) {
            chosen = if Some(to) == up { (to, Some(across)) } else { (to, up) };
        }

        let id = cx.slot.with("styles map");
        let response = ui.interact(rect, id, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, words.map.as_str()));
        let (across, up) = match &self.drag {
            Some(drag) => (drag.across.clone(), drag.up.clone()),
            None => (Side::of(&doc.font, &family, across), up.map(|up| Side::of(&doc.font, &family, up))),
        };
        let frame = Frame { rect: rect.shrink(MARGIN), across, up };
        let dots = dots(&frame, &family, &held);
        self.paint(ui, id, rect, &frame, &dots, &family, words);
        kit::controls::focus_ring(ui, &response, rect, Look::of(ui));

        if self.drag.is_some() {
            self.go_on(ui, cx, &frame, response.interact_pointer_pos());
        } else if response.drag_started_by(PointerButton::Primary) {
            let press = ui.input(|i| i.pointer.press_origin());
            if let Some((press, dot)) = press.and_then(|p| Some((p, hit(&dots, p)?))) {
                self.waiting = Drag::new(&doc.font, &family, dot.style, &frame, dot.at - press, words);
                if let Some(style) = family.styles.get(dot.style).filter(|_| !dot.held) {
                    cx.hold_at(&style.weight.location);
                }
                ui.ctx().request_repaint();
            }
        } else if response.clicked() {
            let dot = response.interact_pointer_pos().and_then(|p| hit(&dots, p)).filter(|d| !d.held);
            if let Some(style) = dot.and_then(|d| family.styles.get(d.style)) {
                cx.hold_at(&style.weight.location);
            }
        } else if response.has_focus() {
            self.keys(ui, cx, id, doc, &family, &frame, &dots, &held, words);
        }
        if self.drag.is_none()
            && self.waiting.is_none()
            && let Some(text) = response.hover_pos().and_then(|p| hit(&dots, p)).and_then(|dot| told(doc, &family, &frame, &dots, dot, words))
        {
            let _ = response.on_hover_text_at_pointer(text);
        }

        if chosen != self.shown(doc).unwrap_or(chosen) {
            let tag = |i: usize| doc.font.axes.get(i).map(|a| a.tag.clone());
            (self.across, self.up) = (tag(chosen.0), chosen.1.and_then(tag));
        }
    }

    /// The drag follows the pointer until the button is let go or Escape puts everything back.
    fn go_on(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, frame: &Frame, pointer: Option<Pos2>) {
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.drag.take().is_some_and(|d| d.begun) {
                cx.cancel();
            }
            return;
        }
        let (straight, down) = ui.input(|i| (i.modifiers.shift, i.pointer.primary_down()));
        if let Some(drag) = &mut self.drag
            && let Some(p) = pointer
            && drag.lead(frame, p, straight)
        {
            if !drag.begun {
                cx.begin(&drag.label);
                drag.begun = true;
            }
            if let Some(command) = drag.command() {
                cx.preview(command);
            }
        }
        if down {
            return;
        }
        let Some(drag) = self.drag.take().filter(|d| d.begun) else { return };
        if drag.style().is_some_and(|s| family::same(&s.weight.location, &drag.at)) {
            cx.cancel();
        } else {
            cx.commit();
            self.follow = Some(drag.at);
        }
        ui.ctx().request_repaint();
    }

    /// The arrows go from dot to dot; with Alt they move the held one by a whole number.
    #[allow(clippy::too_many_arguments)]
    fn keys(
        &mut self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        id: Id,
        doc: &Rc<Doc>,
        family: &Rc<Family>,
        frame: &Frame,
        dots: &[Dot],
        held: &[f64],
        words: &AxesWords,
    ) {
        let arrows = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, arrows));
        let ways =
            [(Key::ArrowLeft, vec2(-1.0, 0.0)), (Key::ArrowRight, vec2(1.0, 0.0)), (Key::ArrowUp, vec2(0.0, -1.0)), (Key::ArrowDown, vec2(0.0, 1.0))];
        for (key, way) in ways {
            if ui.input_mut(|i| i.consume_key(Modifiers::ALT, key)) {
                let Some(dot) = dots.iter().find(|d| d.held) else { return };
                let Some(mut drag) = Drag::new(&doc.font, family, dot.style, frame, Vec2::ZERO, words) else { return };
                let now = |side: &Side| axes::design_value(held, side.axis);
                let (mut x, mut y) = (now(&frame.across), frame.up.as_ref().map(now));
                if way.x != 0.0 {
                    x = frame.across.whole(x, f64::from(way.x));
                } else if let (Some(up), Some(v)) = (&frame.up, y) {
                    y = Some(up.whole(v, f64::from(-way.y)));
                }
                if drag.put(x, y)
                    && let Some(command) = drag.command()
                {
                    cx.edit(command);
                    self.follow = Some(drag.at);
                    ui.ctx().request_repaint();
                }
                return;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                let from = frame.at(held);
                let far = |d: &Dot| {
                    let to = d.at - from;
                    let ahead = to.x * way.x + to.y * way.y;
                    (ahead > 1.0).then(|| ahead + 2.0 * (to.x * way.y - to.y * way.x).abs())
                };
                let next = dots.iter().filter_map(|d| Some((far(d)?, d.style))).min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some(style) = next.and_then(|(_, i)| family.styles.get(i)) {
                    cx.hold_at(&style.weight.location);
                }
                return;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(&self, ui: &Ui, id: Id, rect: Rect, frame: &Frame, dots: &[Dot], family: &Family, words: &AxesWords) {
        let look = Look::of(ui);
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        painter.rect_filled(rect, look.radius, look.paper);
        let inner = frame.rect;
        let x = |v: f64| inner.left() + frame.across.part(v) * inner.width();
        match &frame.up {
            Some(up) => {
                for v in frame.across.stops.iter().take(MAX_LINES) {
                    painter.vline(x(*v), rect.y_range(), Stroke::new(1.0, look.hair));
                }
                for v in up.stops.iter().take(MAX_LINES) {
                    painter.hline(rect.x_range(), inner.bottom() - up.part(*v) * inner.height(), Stroke::new(1.0, look.hair));
                }
            }
            None => {
                let y = inner.center().y;
                painter.line_segment([pos2(inner.left(), y), pos2(inner.right(), y)], Stroke::new(1.0, look.hair));
                if let (Some(low), Some(high)) = (frame.across.stops.first(), frame.across.stops.last()) {
                    painter.line_segment([pos2(x(*low), y), pos2(x(*high), y)], Stroke::new(3.0, look.track));
                }
            }
        }
        let moving = self.drag.as_ref().map(|d| d.at.as_slice());
        // What comes first in the list lies on top.
        for dot in dots.iter().rev() {
            let Some(style) = family.styles.get(dot.style) else { continue };
            let on = dot.held || moving.is_some_and(|at| family::same(&style.weight.location, at));
            let colour = match (on, dot.beyond, dot.drawn) {
                (true, _, _) => look.hold,
                (_, true, _) => look.warn,
                (_, _, true) => look.dot_drawn,
                _ => look.dot,
            };
            let colour = if dot.behind { colour.gamma_multiply(0.4) } else { colour };
            painter.circle_filled(dot.at, if dot.drawn { DRAWN } else { CALCULATED }, colour);
            if on {
                painter.circle_stroke(dot.at, RING, Stroke::new(1.5, look.hold));
            }
            // What a dot is called, for assistive technology and the control channel; the map takes the presses.
            let area = Rect::from_center_size(dot.at, Vec2::splat(2.0 * RING));
            let named = ui.interact(area, id.with(("dot", dot.style)), Sense::hover());
            named.widget_info(|| WidgetInfo::selected(Role::Button, true, on, fill(words.on_map.as_str(), "name", &style.weight.name)));
        }
        if let Some(at) = moving {
            say(ui, pos2(rect.right() - gap::XS, rect.top() + gap::S), Align2::RIGHT_CENTER, &frame.numbers(at), font(size::SMALL), look.hold);
        }
        let mut written: Vec<Rect> = Vec::new();
        for dot in dots.iter().filter(|d| !d.behind).take(MAX_NAMES) {
            let Some(style) = family.styles.get(dot.style).filter(|s| !s.weight.name.is_empty()) else { continue };
            let colour = if dot.held { look.hold } else { look.quiet };
            let galley = lay(&painter, &style.weight.name, font(size::CAPTION), colour);
            let half = galley.size().x / 2.0;
            let room = rect.shrink(2.0);
            if galley.size().x > room.width() {
                continue;
            }
            let middle = dot.at.x.max(room.left() + half).min(room.right() - half);
            let spots = [(Align2::CENTER_TOP, RING + 1.0), (Align2::CENTER_BOTTOM, -RING - 1.0)];
            let free = spots.into_iter().map(|(anchor, off)| anchor.anchor_size(pos2(middle, dot.at.y + off), galley.size())).find(|spot| {
                let clear = |d: &Dot| !spot.intersects(Rect::from_center_size(d.at, Vec2::splat(2.0 * DRAWN)));
                room.contains_rect(*spot) && !written.iter().any(|w| w.intersects(*spot)) && dots.iter().all(clear)
            });
            if let Some(spot) = free {
                painter.galley(spot.min, galley, colour);
                written.push(spot);
            }
        }
    }

    fn list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, doc: &Rc<Doc>, words: &AxesWords) {
        let list = doc.font.axes.as_slice();
        let ends: Vec<String> = (0..list.len()).map(|i| family::ends_of(&doc.font, i)).collect();
        let columns = vec![
            ColumnSpec::toggle(EYE, Label::Empty, ToggleColumn::sweepable()).icon(icons::id("eye")),
            ColumnSpec::new(NAME, Label::Empty, ColumnWidth::fill(1.0)),
            ColumnSpec::new(TAG, Label::Empty, ColumnWidth::Fixed(size::control() * 2.0)),
        ];
        let current = self.row.filter(|i| *i < list.len());
        let selection = Selection::new(current.iter().copied().collect(), current, current);
        let typed: RefCell<Option<(usize, String)>> = RefCell::new(None);
        let out = List::<usize>::new(Label::from(words.list.as_str().to_string()))
            .header(false)
            .natural_height(true)
            .id_salt("glyphcraftStylesAxes")
            .columns(columns)
            .rename(true)
            .rename_column(NAME)
            .can_rename(|_: &usize| true)
            .current(current)
            .selection(Bind::given(selection))
            .reorder(ReorderRule::new())
            .show_items(ui, &Rows(list), &mut |at, icx| {
                let at = *at;
                let Some(axis) = list.get(at) else { return ListRow::new(Label::Empty) };
                let mut item = ListRow::new(axis.name.clone()).cells(icx.cells()).state(icx.row.clone()).toggle(ToggleCell::eye(EYE, !axis.hidden));
                if axis.hidden {
                    item = item.ink(RowInk::Dimmed);
                }
                if let Some(ends) = ends.get(at).filter(|e| !e.is_empty()) {
                    item = item.optional(ends.clone());
                }
                let tag = axis.tag.clone();
                let field = TextField::new(fill(words.tag.as_str(), "axis", &axis.name), Bind::given(tag.clone()))
                    .select_on_focus()
                    .limit(TAG_LIMIT)
                    .id_salt(("glyphcraftStylesAxes.tag", at));
                let typed = &typed;
                item.cell_field(TAG, field, move |out| {
                    if let Some(text) = out.events.committed().filter(|text| **text != tag) {
                        *typed.borrow_mut() = Some((at, text.clone()));
                    }
                })
            });
        for event in &out.events {
            match event {
                CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } => self.row = keys.last().copied(),
                CollectionEvent::Toggle(edit) => {
                    if let Some(cell) = done(edit) {
                        cx.run("font.axes.set", json!({ "axis": cell.key, "hidden": !cell.on }));
                    }
                }
                CollectionEvent::Rename(edit) => {
                    if let Some(rename) = done(edit) {
                        set_name(cx, list, rename.key, rename.name.trim(), words);
                    }
                }
                CollectionEvent::Reorder(edit) => {
                    if let Some(order) = done(edit).map(|moved| ordered(list.len(), moved))
                        && !order.iter().enumerate().all(|(i, was)| i == *was)
                    {
                        self.row = self.row.and_then(|row| order.iter().position(|was| *was == row));
                        cx.run("font.axes.reorder", json!({ "order": order }));
                    }
                }
                _ => {}
            }
        }
        if let Some((axis, tag)) = typed.take() {
            set_tag(cx, list, axis, &tag, words);
        }
        if let Some(axis) = out.menu.as_ref().map(|request| request.key).filter(|i| *i < list.len()) {
            let text = match goes_with(&doc.font, axis) {
                0 => words.take_out.as_str().to_string(),
                1 => words.take_out_one.as_str().to_string(),
                count => fill(words.take_out_many.as_str(), "count", &count.to_string()),
            };
            let entries = [Entry::new(axis, text)];
            if Menu::context(words.row_menu.as_str().to_string(), &out.response).pick(ui, &entries).picked.is_some() {
                match family::take_axis_out(doc, axis, words.take_out.as_str()) {
                    Some(command) => {
                        self.row = None;
                        family::edit(cx, command, &Env::of(ui).words::<WeightsWords>());
                    }
                    None => cx.say(words.stays.as_str()),
                }
            }
        }
    }
}

/// The line of an axis of the map: its name and its ends. With more than two axes the name opens the choice of another
/// one, which is returned.
fn axis_line(ui: &mut Ui, doc: &Doc, label: &str, axis: usize) -> Option<usize> {
    let look = Look::of(ui);
    let many = doc.font.axes.len() > 2;
    let rect = ui.allocate_space(vec2(ui.available_width(), if many { size::control() } else { size::line(20.0) })).1;
    let ends = say(ui, rect.right_center(), Align2::RIGHT_CENTER, &family::ends_of(&doc.font, axis), font(size::SMALL), look.quiet);
    let room = Rect::from_min_max(rect.min, pos2((ends.left() - gap::S).max(rect.left()), rect.bottom()));
    if !many {
        let name = doc.font.axes.get(axis).map_or("", |a| a.name.as_str());
        lay_line(ui, rect.left_center(), name, font(size::SMALL), look.quiet, room.width());
        return None;
    }
    let choices: Vec<Entry<usize>> = doc.font.axes.iter().enumerate().map(|(i, a)| Entry::new(i, a.name.clone())).collect();
    let picked = kit::part(ui, room, ("styles map axis", label), Layout::left_to_right(Align::Center), |ui| {
        kit::pick(ui, label, &axis, &choices, room.width())
    });
    picked.filter(|to| *to != axis)
}

/// What the tooltip says of a dot: what lies there, and its numbers.
fn told(doc: &Doc, family: &Family, frame: &Frame, dots: &[Dot], dot: &Dot, words: &AxesWords) -> Option<String> {
    let style = family.styles.get(dot.style)?;
    let here = || dots.iter().filter(|d| d.at.distance(dot.at) < 1.0).filter_map(|d| family.styles.get(d.style));
    let mut text = here().take(MAX_TOLD).map(|s| s.weight.name.as_str()).collect::<Vec<_>>().join(", ");
    let more = here().count().saturating_sub(MAX_TOLD);
    if more > 0 {
        text.push_str(&format!(" +{more}"));
    }
    text.push_str("  ");
    text.push_str(&frame.numbers(&style.weight.location));
    if doc.is_origin(&style.weight) {
        text.push_str("  ");
        text.push_str(words.start.as_str());
    }
    Some(text)
}

/// The row that adds an axis: the usual ones the font lacks, and the dialog for any other.
fn add_axis(ui: &mut Ui, cx: &mut PlaceCx<'_>, doc: &Doc, words: &AxesWords) {
    let usual = [("wght", &words.weight), ("wdth", &words.width), ("slnt", &words.slant), ("ital", &words.italic), ("opsz", &words.optical)];
    let lacking = usual.into_iter().filter(|(tag, _)| doc.font.axes.iter().all(|a| a.tag != *tag));
    let mut choices: Vec<Entry<&'static str>> = lacking.map(|(tag, name)| Entry::new(tag, name.as_str().to_string())).collect();
    choices.push(Entry::new(OTHER, words.other.as_str().to_string()));
    let row = kit::row(ui, None, words.add.as_str(), "", false);
    match kit::picked(Menu::new(words.add.as_str().to_string()).opened_by(&row, Trigger::Click).pick(ui, &choices).picked, ui) {
        Some(OTHER) => cx.fire(CommandRef::new("font.addVariation")),
        Some(tag) => {
            // The drawings the font has stand at the usual place of the axis, not at 0.
            let mut steps = vec![json!({ "command": "font.axes.add", "params": { "tag": tag } })];
            let (start, _) = usual_places(tag);
            if start != 0.0 {
                steps.push(json!({ "command": "font.setMasterLocations", "params": { "axis": tag, "offset": start } }));
            }
            cx.run("command.batch", json!({ "label": words.add.as_str(), "steps": steps }));
        }
        None => {}
    }
}

/// Calls an axis `name`, unless another one is called that.
fn set_name(cx: &mut PlaceCx<'_>, list: &[Axis], axis: usize, name: &str, words: &AxesWords) {
    if name.is_empty() || list.get(axis).is_none_or(|a| a.name == name) {
        return;
    }
    if list.iter().any(|a| a.name == name) {
        cx.say(fill(words.name_used.as_str(), "name", name));
        return;
    }
    cx.run("font.axes.set", json!({ "axis": axis, "name": name }));
}

/// Gives an axis the tag `tag`, unless it is none or another axis has it.
fn set_tag(cx: &mut PlaceCx<'_>, list: &[Axis], axis: usize, tag: &str, words: &AxesWords) {
    let printable = tag.chars().all(|c| (' '..='~').contains(&c));
    if tag.chars().count() != 4 || !printable || tag.starts_with(' ') {
        cx.say(words.tag_length.as_str());
        return;
    }
    // A shorter tag is written with spaces after it.
    if list.iter().enumerate().any(|(i, a)| i != axis && a.tag.trim_end() == tag.trim_end()) {
        cx.say(fill(words.tag_used.as_str(), "tag", tag));
        return;
    }
    cx.run("font.axes.set", json!({ "axis": axis, "tag": tag }));
}

/// How many drawings go with an axis: those away from the place the font starts from.
fn goes_with(font: &Font, axis: usize) -> usize {
    let Some(origin) = axes::origin(font).or(font.masters.first()) else { return 0 };
    let home = axes::design_value(&origin.location, axis);
    font.masters.iter().filter(|m| (axes::design_value(&m.location, axis) - home).abs() >= APART).count()
}

/// The axes as rows of craft's list, by their place in the font.
struct Rows<'a>(&'a [Axis]);

impl DisplayOrder<usize> for Rows<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> usize {
        at
    }

    fn index_of(&self, key: &usize) -> Option<usize> {
        (*key < self.0.len()).then_some(*key)
    }

    fn text(&self, at: usize) -> Option<std::borrow::Cow<'_, str>> {
        self.0.get(at).map(|a| std::borrow::Cow::Borrowed(a.name.as_str()))
    }
}

impl ItemSource<usize> for Rows<'_> {
    fn toggled(&self, at: usize, _: &ColumnKey) -> bool {
        self.0.get(at).is_some_and(|a| !a.hidden)
    }
}

/// What an edit gave once it is over.
fn done<T>(event: &EditEvent<T>) -> Option<&T> {
    match event.phase() {
        Some(GesturePhase::Commit) | None => event.value(),
        _ => None,
    }
}

/// The places 0 to `count` in the order after `moved`.
fn ordered(count: usize, moved: &ReorderMove<usize>) -> Vec<usize> {
    let mut rest: Vec<usize> = (0..count).filter(|i| !moved.keys.contains(i)).collect();
    let tail = rest.split_off(moved.to.min(rest.len()));
    rest.extend(moved.keys.iter().copied().filter(|i| *i < count));
    rest.extend(tail);
    rest
}
