//! The field for a number, and the slider with its field.
//!
//! At rest a field is a face one drags to change the number, everywhere the same way. A click or Tab opens it for typing:
//! then it is craft's own field, with its caret, selection, input method and edit menu. Enter, Tab, a press
//! elsewhere with either button and going on in another window of the app enter what is typed, Escape gives it up.

use std::ops::RangeInclusive;

use craft::ui::contract::{Entry, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::env::Env;
use craft_ext::ui::runtime::shown::passes;
use egui::{Align2, Color32, CursorIcon, EventFilter, Id, Key, Rect, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};

use super::super::controls::shortcut;
use super::super::field::{Shape, picked, taken_since, typed_number_in};
use super::super::icon::{self, Icon};
use super::super::text::{lay_in, say};
use super::super::way::Way;
use super::super::{KitWords, key, press, take_keys};
use super::{IconButton, MIXED, PATIENCE, Turn, bare_field, faded, field_frame, salted};
use crate::app::appearance::in_window;
use crate::control::known_as;
use crate::places::tokens::{Look, font, part};

/// How many steps one arrow goes with Shift.
const FAR: f64 = 10.0;
/// The most decimals a field shows.
const DECIMALS: usize = 4;
/// How near to a dot of a slider the thumb snaps to it, as a part of the track.
const SNAP: f64 = 0.015;

/// What is known of a field from pass to pass.
#[derive(Clone, Copy, Debug)]
enum Phase {
    /// Open for typing: since this pass, and whether it had the keyboard.
    Types { since: u64, held: bool },
    /// Dragged: from this value and place, and the value it is at.
    Drags { from: f64, x: f32, at: f64 },
}

/// Where the number stands in its field.
#[derive(Clone, Copy, Debug)]
struct Seat {
    /// The sign or letter shows.
    sign: bool,
    /// It has all the room around it that a field has.
    loose: bool,
    left: f32,
    right: f32,
}

/// A field for a number.
#[derive(Clone, Debug)]
pub struct Number<'a> {
    name: &'a str,
    key: &'a str,
    letter: &'a str,
    icon: Option<Icon>,
    value: Option<f64>,
    unit: &'a str,
    common: &'a [f64],
    range: (f64, f64),
    step: f64,
    decimals: usize,
    from: &'a str,
    note: &'a str,
    off: bool,
    bad: bool,
    quiet: Option<Color32>,
    relative: bool,
    how: &'a str,
    still: bool,
    usual: bool,
    passed_over: bool,
    more: &'a [&'a str],
}

impl<'a> Number<'a> {
    /// A field called `name` that holds `value`; `None` while the things selected differ.
    pub fn new(name: &'a str, value: Option<f64>) -> Number<'a> {
        Number {
            name,
            key: "",
            letter: "",
            icon: None,
            value: value.filter(|v| v.is_finite()),
            unit: "",
            common: &[],
            range: (f64::NEG_INFINITY, f64::INFINITY),
            step: 1.0,
            decimals: 1,
            from: "",
            note: "",
            off: false,
            bad: false,
            quiet: None,
            relative: false,
            how: "",
            still: false,
            usual: false,
            passed_over: false,
            more: &[],
        }
    }

    #[must_use]
    pub fn key(self, key: &'a str) -> Self {
        Number { key, ..self }
    }

    /// The letter before it: X, Y, W, H.
    #[must_use]
    pub fn letter(self, letter: &'a str) -> Self {
        Number { letter, ..self }
    }

    /// The sign before it, where a letter would not say it.
    #[must_use]
    pub fn icon(self, icon: Icon) -> Self {
        Number { icon: Some(icon), ..self }
    }

    /// What follows the number: `%`, `°`, `pt`.
    #[must_use]
    pub fn unit(self, unit: &'a str) -> Self {
        Number { unit, ..self }
    }

    /// The values behind its chevron.
    #[must_use]
    pub fn common(self, common: &'a [f64]) -> Self {
        Number { common, ..self }
    }

    #[must_use]
    pub fn range(self, range: RangeInclusive<f64>) -> Self {
        Number { range: (*range.start(), *range.end()), ..self }
    }

    /// How far an arrow and a drag over one point move it.
    #[must_use]
    pub fn step(self, step: f64) -> Self {
        Number { step, ..self }
    }

    /// The most decimals it shows and a drag leaves; 1 without this.
    #[must_use]
    pub fn decimals(self, decimals: usize) -> Self {
        Number { decimals: decimals.min(DECIMALS), ..self }
    }

    /// What its value comes from, at its end in the accent.
    #[must_use]
    pub fn from(self, from: &'a str) -> Self {
        Number { from, ..self }
    }

    /// What one should know of its value: a line under its name in the tooltip, and a dot at the corner of the field.
    #[must_use]
    pub fn note(self, note: &'a str) -> Self {
        Number { note, ..self }
    }

    /// The first words of the tooltip.
    fn told(&self) -> std::borrow::Cow<'a, str> {
        if self.note.is_empty() { self.name.into() } else { format!("{}\n{}", self.name, self.note).into() }
    }

    #[must_use]
    pub fn off(self, off: bool) -> Self {
        Number { off, ..self }
    }

    /// Something is wrong with the value: a red edge. Show the thing in conflict beside it.
    #[must_use]
    pub fn bad(self, bad: bool) -> Self {
        Number { bad, ..self }
    }

    /// For a field on the canvas: no frame until the pointer is on it, and its words in `colour`.
    #[must_use]
    pub fn quiet(self, colour: Color32) -> Self {
        Number { quiet: Some(colour), ..self }
    }

    /// One can also type how the number changes: `+10`, `+-10`, `+5%`, `105%`, and `-10` where no number is below zero.
    /// `how` says so under the name when the pointer rests on the field.
    #[must_use]
    pub fn relative(self, how: &'a str) -> Self {
        Number { relative: true, how, ..self }
    }

    /// The number that `text` stands for.
    fn read(&self, text: &str) -> Option<f64> {
        let plain = |text: &str| text.trim().replace('\u{2212}', "-").replace(',', ".");
        let number = |text: &str| plain(text).parse::<f64>().ok().filter(|v| v.is_finite());
        if self.relative {
            let (by, part) = text.trim().strip_suffix('%').map_or((text, false), |by| (by, true));
            let by = plain(by);
            let more = by.strip_prefix('+');
            let change = more.is_some() || (by.starts_with('-') && (part || self.range.0 >= 0.0));
            if part || change {
                let (by, now) = (number(more.unwrap_or(&by))?, self.value?);
                let to = match (part, change) {
                    (true, true) => now * (1.0 + by / 100.0),
                    (true, false) => now * by / 100.0,
                    (false, _) => now + by,
                };
                return Some(to).filter(|to| to.is_finite());
            }
        }
        number(text.trim().strip_suffix(self.unit).unwrap_or(text).trim().trim_end_matches(['%', '°']))
    }

    /// For a field that lies over something one drags on: a drag does not change the number.
    #[must_use]
    pub fn still(self) -> Self {
        Number { still: true, ..self }
    }

    /// The value is the default, which nobody set: it shows in gray.
    #[must_use]
    pub fn usual(self, usual: bool) -> Self {
        Number { usual, ..self }
    }

    /// For a field that lies over something the pointer is on: it looks as it does at rest and leaves the press to that. One that is
    /// typed in goes on.
    #[must_use]
    pub fn passed_over(self, passed_over: bool) -> Self {
        Number { passed_over, ..self }
    }

    /// Rows at the end of the list of common values ([`Number::show_more`]).
    #[must_use]
    pub fn more(self, more: &'a [&'a str]) -> Self {
        Number { more, ..self }
    }

    fn checked(&self, value: f64) -> f64 {
        let (low, high) = self.range;
        let power = 10_f64.powi(i32::try_from(self.decimals).unwrap_or(0));
        // `max` and `min` one after the other: `clamp` panics on a range that is upside down.
        ((value * power).round() / power).max(low).min(high) + 0.0
    }

    /// The number as the window writes it.
    fn written(&self, value: f64) -> String {
        let text = format!("{:.*}", self.decimals, self.checked(value));
        let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
        text.replace('-', "\u{2212}")
    }

    /// How wide the field must be to show its value, for one that stands in a row of the canvas.
    pub fn width(&self, ui: &Ui) -> f32 {
        let wide = |text: &str| super::super::text::lay(ui.painter(), text, font(part::TEXT), Color32::PLACEHOLDER).size().x;
        let sign = if self.icon.is_some() { part::SIGN + part::S } else { 0.0 };
        let letter = if self.letter.is_empty() { 0.0 } else { wide(self.letter) + part::S };
        let unit = if self.unit.is_empty() { 0.0 } else { wide(self.unit) + part::XS };
        let chevron = if self.common.is_empty() { part::INSET } else { part::CHEVRON_ROOM };
        (part::INSET + sign + letter + wide(&self.value.map_or(MIXED.into(), |v| self.written(v))) + unit + chevron).ceil()
    }

    /// Whether somebody types in the field that `ui` shows under this name.
    pub fn types(&self, ui: &Ui) -> bool {
        let id = ui.scope_id().with(("panel.number", key(ui, self.name)));
        matches!(ui.data(|d| d.get_temp::<Phase>(id)), Some(Phase::Types { .. }))
    }

    /// Shows it in `rect`.
    pub fn show(self, ui: &mut Ui, rect: Rect) -> Option<Turn<f64>> {
        self.show_text(ui, rect).0
    }

    /// [`Number::show`], and which row of [`Number::more`] was picked.
    pub fn show_more(self, ui: &mut Ui, rect: Rect) -> (Option<Turn<f64>>, Option<usize>) {
        let id = ui.scope_id().with(("panel.number", key(ui, self.name))).with("more");
        let turn = self.show(ui, rect);
        (turn, ui.data_mut(|d| d.remove_temp::<usize>(id)))
    }

    /// [`Number::show`], and what was entered when it is not a number: a formula such as `= n + 10`.
    pub fn show_text(self, ui: &mut Ui, rect: Rect) -> (Option<Turn<f64>>, Option<String>) {
        let id = ui.scope_id().with(("panel.number", key(ui, self.name)));
        let phase = ui.data(|d| d.get_temp::<Phase>(id));
        let phase = phase.filter(|phase| match phase {
            Phase::Types { since, held: false } => !taken_since(ui.ctx(), id.with("typed"), since + 1),
            _ => true,
        });
        if self.off {
            ui.data_mut(|d| d.remove::<Phase>(id));
            let response = ui.interact(rect, id, Sense::hover());
            self.face(ui, rect, &response, self.value, (false, None));
            super::tip(ui, response, &self.told(), self.key);
            return (None, None);
        }
        if let Some(Phase::Types { since, held }) = phase {
            return self.typing(ui, rect, id, (since, held));
        }
        if self.passed_over && phase.is_none() {
            let response = ui.interact(rect, id, Sense::hover());
            self.face(ui, rect, &response, self.value, (false, None));
            return (None, None);
        }
        let out = self.resting(ui, rect, id, phase);
        (out, None)
    }

    fn signed(&self) -> bool {
        self.icon.is_some() || !self.letter.is_empty()
    }

    /// The way the field reads. One on the canvas stays as it is in every language, as what it measures does.
    fn way(&self, rect: Rect) -> Way {
        if self.quiet.is_some() { Way::STILL } else { Way::of(rect) }
    }

    /// Where the number, written as `text`, stands in `rect`, counted from the left. Where it does not fit, the field gives up the room around it
    /// first and then its sign: a number is never cut for them.
    fn seat(&self, ui: &Ui, rect: Rect, text: &str) -> Seat {
        let wide = |text: &str| super::super::text::lay(ui.painter(), text, font(part::TEXT), Color32::PLACEHOLDER).size().x;
        let after = |text: &str, gap: f32| if text.is_empty() { 0.0 } else { wide(text) + gap };
        let need = wide(text) + after(self.unit, 2.0) + after(self.from, part::XS);
        let of = |sign: bool, loose: bool| {
            let inner = self.inside(rect, sign);
            let gap = |usual: f32| if loose { usual } else { part::XS };
            let left = inner.left() + gap(if sign { part::S } else { part::INSET });
            let right = inner.right() - if self.common.is_empty() { gap(part::INSET) } else { 0.0 };
            Seat { sign, loose, left, right }
        };
        let fits = |seat: &Seat| seat.right - seat.left >= need;
        let signed = self.signed();
        [of(signed, true), of(signed, false)].into_iter().find(fits).unwrap_or_else(|| of(false, false))
    }

    /// The room of the number: after the sign where it shows, before the chevron.
    fn inside(&self, rect: Rect, sign: bool) -> Rect {
        let left = if sign { part::INSET + part::SIGN } else { 0.0 };
        let right = if self.common.is_empty() { 0.0 } else { part::CHEVRON_ROOM };
        Rect::from_min_max(pos2(rect.left() + left, rect.top()), pos2((rect.right() - right).max(rect.left() + left), rect.bottom()))
    }

    fn typing(&self, ui: &mut Ui, rect: Rect, id: Id, (since, held): (u64, bool)) -> (Option<Turn<f64>>, Option<String>) {
        field_frame(ui, rect, (true, true, self.bad, false));
        let text = self.value.map(|v| self.written(v)).unwrap_or_default();
        let dash = if self.value.is_none() { MIXED } else { "" };
        let seat = self.seat(ui, rect, &text);
        // Where the number has little room, the sign gives way while one types.
        let (signed, left) = if seat.loose { (seat.sign, seat.left) } else { (false, rect.left() + part::XS) };
        if signed {
            self.sign(ui, rect);
        }
        let typed = bare_field(ui, self.way(rect), self.inside(rect, signed), left, id.with("clip"), |ui, at| {
            typed_number_in(ui, at, id.with("typed"), (self.name, &text, dash), !held, Shape { relative: self.relative, ..Shape::PANEL })
        });
        if let Some(element) = typed.element {
            known_as(ui.ctx(), element, id);
        }
        let pass = passes(ui.ctx());
        let next = match (typed.has_focus, held) {
            (true, _) => Some(Phase::Types { since, held: true }),
            (false, false) if pass.saturating_sub(since) <= PATIENCE => Some(Phase::Types { since, held: false }),
            _ => None,
        };
        ui.data_mut(|d| match next {
            Some(next) => {
                d.insert_temp(id, next);
            }
            None => {
                d.remove::<Phase>(id);
            }
        });
        if next.is_none() {
            ui.ctx().request_repaint();
        }
        let Some(entered) = typed.entered else { return (None, None) };
        let text = entered.trim();
        match self.read(text) {
            Some(value) => (Some(self.checked(value)).filter(|v| Some(*v) != self.value).map(Turn::Put), None),
            None if text.is_empty() => (None, None),
            None => (None, Some(entered)),
        }
    }

    fn resting(&self, ui: &mut Ui, rect: Rect, id: Id, phase: Option<Phase>) -> Option<Turn<f64>> {
        let response = ui.interact(rect, id, if self.still { Sense::click() } else { Sense::click_and_drag() });
        let mut shown = self.value;
        let mut turn = None;
        let mut next = phase;
        let x = response.interact_pointer_pos().map(|at| at.x);
        match (phase, self.value) {
            (Some(Phase::Drags { at, .. }), _) if ui.input(|i| i.key_pressed(Key::Escape)) => {
                (turn, next, shown) = (Some(Turn::Back), None, Some(at));
                ui.ctx().stop_dragging();
            }
            (Some(Phase::Drags { from, x: begun, at }), _) => {
                let by = f64::from(x.map_or(0.0, |x| x - begun)) * self.step;
                let to = if x.is_some() { self.checked(from + by) } else { at };
                shown = Some(to);
                if response.dragged() && !response.drag_stopped() {
                    turn = (to != at).then_some(Turn::To(to));
                    next = Some(Phase::Drags { from, x: begun, at: to });
                } else {
                    (turn, next) = (Some(Turn::Done(to)), None);
                }
            }
            (_, Some(value)) if response.drag_started() => {
                let begun = ui.input(|i| i.pointer.press_origin()).map(|at| at.x).or(x).unwrap_or(rect.center().x);
                (turn, next) = (Some(Turn::Begin), Some(Phase::Drags { from: value, x: begun, at: value }));
            }
            _ if response.clicked() || (response.has_focus() && !taken_since(ui.ctx(), id.with("typed"), passes(ui.ctx()))) => {
                next = Some(Phase::Types { since: passes(ui.ctx()), held: false });
                ui.ctx().request_repaint();
            }
            _ => {}
        }
        ui.data_mut(|d| match next {
            Some(next) => {
                d.insert_temp(id, next);
            }
            None => {
                d.remove::<Phase>(id);
            }
        });
        let dragging = matches!(next, Some(Phase::Drags { .. }));
        let over = response.hovered() || dragging || response.contains_pointer();
        let arrows = if over && !dragging { self.arrows_at(ui, rect) } else { None };
        self.face(ui, rect, &response, shown, (over, arrows));
        if over {
            ui.ctx().set_cursor_icon(if self.still { CursorIcon::Text } else { CursorIcon::ResizeHorizontal });
        }
        if let Some(at) = arrows {
            turn = self.arrows(ui, self.way(rect).rect(at), id).map(Turn::Put).or(turn);
        }
        if !self.common.is_empty() {
            turn = self.common_values(ui, rect, id).map(Turn::Put).or(turn);
        }
        if !dragging {
            let response = super::tip(ui, response, &self.told(), self.key);
            if !self.how.is_empty() {
                let _ = response.on_hover_text(self.how);
            }
        }
        turn
    }

    /// The field while nobody types in it. Under the pointer (`over`) what follows the number gives way to its arrows, which
    /// stand at `arrows`.
    fn face(&self, ui: &Ui, rect: Rect, response: &Response, value: Option<f64>, (over, arrows): (bool, Option<Rect>)) {
        let text = value.map(|v| self.written(v));
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::SpinButton, !self.off, self.name);
            info.value = value;
            info.current_text_value = Some(text.clone().unwrap_or_default());
            info
        });
        let (look, way) = (Look::of(ui), self.way(rect));
        if self.quiet.is_none() || over || self.bad {
            field_frame(ui, rect, (over, response.has_focus(), self.bad, self.off));
        }
        let ink = faded(self.quiet.unwrap_or(look.text), self.off);
        let quiet = faded(self.quiet.unwrap_or(look.quiet), self.off);
        let Seat { sign, left, mut right, .. } = self.seat(ui, rect, text.as_deref().unwrap_or(MIXED));
        if sign {
            self.sign(ui, rect);
        }
        if !self.note.is_empty() {
            ui.painter().circle_filled(way.pos(pos2(rect.right() - part::XS, rect.top() + part::XS)), part::DOT, faded(look.hold, self.off));
        }
        if !self.from.is_empty() && arrows.is_none() {
            let at = way.pos(pos2(right, rect.center().y));
            let from = say(ui, at, way.anchor(Align2::RIGHT_CENTER), self.from, font(part::TEXT), faded(look.hold, self.off));
            right = way.rect(from).left() - part::XS;
        }
        let show_unit = !self.unit.is_empty();
        let unit = super::super::text::lay(ui.painter(), self.unit, font(part::TEXT), quiet);
        let room = right - left - if show_unit { unit.size().x + 2.0 } else { 0.0 };
        let words =
            lay_in(ui.painter(), text.as_deref().unwrap_or(MIXED), font(part::TEXT), if text.is_some() && !self.usual { ink } else { quiet }, room);
        let wide = words.size().x;
        ui.painter().galley(way.rect(Align2::LEFT_CENTER.anchor_size(pos2(left, rect.center().y), words.size())).min, words, ink);
        if show_unit {
            // On the canvas the unit follows the number; in a panel it stands at the end of the field.
            let at = if self.quiet.is_some() { left + wide + part::XS } else { right - unit.size().x };
            if arrows.is_none_or(|arrows| at + unit.size().x <= arrows.left()) {
                ui.painter().galley(way.rect(Align2::LEFT_CENTER.anchor_size(pos2(at, rect.center().y), unit.size())).min, unit, quiet);
            }
        }
        if !self.common.is_empty() {
            let at = Rect::from_min_max(pos2(rect.right() - part::CHEVRON_ROOM, rect.top()), rect.max);
            icon::paint(ui.painter(), way.rect(at), Icon::Down, part::CHEVRON, quiet);
        }
    }

    fn sign(&self, ui: &Ui, rect: Rect) {
        let look = Look::of(ui);
        let quiet = faded(self.quiet.unwrap_or(look.quiet), self.off);
        let way = self.way(rect);
        let at = way.rect(Rect::from_center_size(pos2(rect.left() + part::INSET + part::SIGN / 2.0, rect.center().y), vec2(part::SIGN, part::SIGN)));
        if let Some(icon) = self.icon {
            icon::paint(ui.painter(), at, icon, part::SIGN, quiet);
        } else if !self.letter.is_empty() {
            let start = if way.turns() { at.right_center() } else { at.left_center() };
            say(ui, start, way.anchor(Align2::LEFT_CENTER), self.letter, font(part::TEXT), quiet);
        }
    }

    /// Where the two arrows stand that show while the pointer is on the field, counted from the left; `None` where they would
    /// cover its number.
    fn arrows_at(&self, ui: &Ui, rect: Rect) -> Option<Rect> {
        let end = rect.right() - 1.0 - if self.common.is_empty() { 0.0 } else { part::CHEVRON_ROOM };
        let all = Rect::from_min_max(pos2(end - part::ARROWS, rect.top() + 1.0), pos2(end, rect.bottom() - 1.0));
        let written = self.written(self.value?);
        let seat = self.seat(ui, rect, &written);
        let wide = super::super::text::lay(ui.painter(), &written, font(part::TEXT), Color32::PLACEHOLDER).size().x;
        (all.left() >= (rect.left() + rect.width() / 2.0).max(seat.left + wide)).then_some(all)
    }

    /// The two arrows at `all`. Gives the value a press leads to.
    fn arrows(&self, ui: &Ui, all: Rect, id: Id) -> Option<f64> {
        let value = self.value?;
        let look = Look::of(ui);
        ui.painter().rect_filled(all, 0.0, look.paper);
        let by = if ui.input(|i| i.modifiers.shift) { FAR } else { 1.0 } * self.step;
        let mut to = None;
        let halves = [(true, Rect::from_min_max(all.min, all.right_center())), (false, Rect::from_min_max(all.left_center(), all.max))];
        for (up, half) in halves {
            // No stops for the keyboard: Up and Down do the same in the field.
            let response = ui.interact(half, id.with(("arrow", up)), Sense::CLICK);
            if response.hovered() {
                ui.painter().rect_filled(half, 0.0, look.hover);
            }
            icon::paint(ui.painter(), half, if up { Icon::ChevronUp } else { Icon::Down }, part::ARROW, look.quiet);
            if response.on_hover_cursor(CursorIcon::Default).clicked() {
                to = Some(self.checked(value + if up { by } else { -by })).filter(|to| *to != value);
            }
        }
        to
    }

    /// The chevron with the common values. Gives the one that was picked.
    fn common_values(&self, ui: &mut Ui, rect: Rect, id: Id) -> Option<f64> {
        let at = self.way(rect).rect(Rect::from_min_max(pos2(rect.right() - part::CHEVRON_ROOM, rect.top()), rect.max));
        let response = press(ui, at.shrink(1.0), id.with("common"), self.name, true);
        if response.hovered() {
            let look = Look::of(ui);
            ui.painter().rect_filled(at.shrink(1.0), look.radius_chip, look.hover);
            icon::paint(ui.painter(), at, Icon::Down, part::CHEVRON, look.quiet);
        }
        let kit = Env::of(ui).words::<KitWords>();
        let entry = |(nth, v): (usize, &f64)| {
            let words =
                if self.unit.is_empty() { self.written(*v) } else { kit.measured.fill(&[("value", self.written(*v).as_str()), ("unit", self.unit)]) };
            Entry::new(nth, words).checked(self.value == Some(*v))
        };
        let mut entries: Vec<Entry<usize>> = self.common.iter().enumerate().map(entry).collect();
        entries.extend(self.more.iter().enumerate().map(|(nth, words)| Entry::new(self.common.len() + nth, words.to_string())));
        let menu = Menu::new(self.name.to_string()).opened_by(&response, Trigger::Click);
        let nth = in_window(ui, response.id.with("menu"), |ui| picked(menu.pick(ui, &entries).picked, ui))?;
        if let Some(more) = nth.checked_sub(self.common.len()) {
            ui.data_mut(|d| d.insert_temp(id.with("more"), more));
        }
        self.common.get(nth).copied().filter(|v| Some(*v) != self.value)
    }
}

/// A slider with its number at the end and the way back to its usual value. Takes a row over the whole width.
#[derive(Clone, Debug)]
pub struct Slider<'a> {
    number: Number<'a>,
    dots: &'a [f64],
    still: bool,
    usual: Option<f64>,
    log: bool,
    reset: &'a str,
}

impl<'a> Slider<'a> {
    /// A slider over the range of `number`, which must have one.
    pub fn new(number: Number<'a>) -> Slider<'a> {
        Slider { number, dots: &[], still: false, usual: None, log: false, reset: "" }
    }

    /// Dots on the track, which the thumb snaps to: the drawings on an axis. The track of an axis runs to the right in every
    /// language, as the row of weights does.
    #[must_use]
    pub fn dots(self, dots: &'a [f64]) -> Self {
        Slider { dots, still: true, ..self }
    }

    /// The track runs to the right in every language: its value is a distance on the canvas.
    #[must_use]
    pub fn still(self) -> Self {
        Slider { still: true, ..self }
    }

    /// The value the button at the end goes back to, and the name of that button.
    #[must_use]
    pub fn usual(self, usual: f64, reset: &'a str) -> Self {
        Slider { usual: Some(usual), reset, ..self }
    }

    /// The same distance on the track is the same factor, for sizes.
    #[must_use]
    pub fn log(self) -> Self {
        Slider { log: true, ..self }
    }

    /// Where `value` stands on the track, 0 to 1.
    fn share(&self, value: f64) -> f64 {
        let (low, high) = self.number.range;
        let share = if self.log && low > 0.0 { (value / low).ln() / (high / low).ln() } else { (value - low) / (high - low) };
        if share.is_finite() { share.clamp(0.0, 1.0) } else { 0.0 }
    }

    /// The value at `share` of the track.
    fn at(&self, share: f64) -> f64 {
        let (low, high) = self.number.range;
        if let Some(dot) = self.dots.iter().find(|dot| (self.share(**dot) - share).abs() < SNAP) {
            return *dot;
        }
        let value = if self.log && low > 0.0 { low * (high / low).powf(share) } else { low + (high - low) * share };
        let step = self.number.step;
        let value = if step > 0.0 { (value / step).round() * step } else { value };
        self.number.checked(value)
    }

    pub fn show(self, ui: &mut Ui) -> Option<Turn<f64>> {
        let rect = super::one(ui);
        self.show_in(ui, rect)
    }

    /// [`Slider::show`] in `rect`. The button at the end stands out over the margin, as the slot of two fields does.
    pub fn show_in(self, ui: &mut Ui, rect: Rect) -> Option<Turn<f64>> {
        let slot = if self.usual.is_some() { part::slot() + part::XS - part::OUT } else { 0.0 };
        let field = Rect::from_min_max(pos2(rect.right() - slot - part::SLIDER_FIELD, rect.top()), pos2(rect.right() - slot, rect.bottom()));
        let track = Rect::from_min_max(rect.min, pos2((field.left() - part::M).max(rect.left()), rect.bottom()));
        let way = Way::of(rect);
        let mut turn = self.track(ui, way.rect(track));
        if let Some(usual) = self.usual {
            let at = Rect::from_center_size(pos2(rect.right() + part::OUT - part::slot() / 2.0, rect.center().y), vec2(part::slot(), part::slot()));
            let same = self.number.value == Some(usual);
            let reset = IconButton::new(Icon::Reset, self.reset).off(same || self.number.off);
            let name = key(ui, self.number.name);
            if salted(ui, ("reset", name), |ui| reset.show(ui, way.rect(at))).clicked() {
                turn = Some(Turn::Put(usual));
            }
        }
        self.number.show(ui, way.rect(field)).or(turn)
    }

    /// The track alone, for a slider without a field.
    pub fn track(&self, ui: &Ui, rect: Rect) -> Option<Turn<f64>> {
        let look = Look::of(ui);
        let number = &self.number;
        let id = ui.scope_id().with(("panel.slider", key(ui, number.name)));
        let response = ui.interact(rect, id, if number.off { Sense::hover() } else { Sense::click_and_drag() });
        let (from, to) = (rect.left() + part::THUMB, rect.right() - part::THUMB);
        let way = if self.still { Way::STILL } else { Way::of(rect) };
        let x = |share: f64| way.x(from + (to - from) * share as f32);
        let mut shown = number.value;
        let mut turn = None;
        let at = response.interact_pointer_pos().filter(|_| to > from);
        let there = at.map(|at| self.at(f64::from((way.x(at.x) - from) / (to - from)).clamp(0.0, 1.0)));
        if response.dragged() && ui.input(|i| i.key_pressed(Key::Escape)) {
            ui.ctx().stop_dragging();
            turn = Some(Turn::Back);
        } else if response.drag_started() {
            turn = Some(Turn::Begin);
        } else if let Some(there) = there {
            if response.drag_stopped() {
                (turn, shown) = (Some(Turn::Done(there)), Some(there));
            } else if response.clicked() {
                (turn, shown) = (Some(Turn::Put(there)), Some(there));
            } else if response.dragged() {
                (turn, shown) = (Some(Turn::To(there)), Some(there));
            }
        } else if response.has_focus() {
            let arrows = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..EventFilter::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, arrows));
            turn = self.keys(ui, way).map(Turn::Put);
        }
        response.widget_info(|| WidgetInfo::slider(!number.off, shown.unwrap_or(number.range.0), number.name));
        let line = |ends: std::ops::RangeInclusive<f32>, colour: Color32| {
            ui.painter().hline(ends, rect.center().y, egui::Stroke::new(part::TRACK, faded(colour, number.off)));
        };
        line(rect.x_range().into(), look.track);
        for dot in self.dots {
            ui.painter().circle_filled(pos2(x(self.share(*dot)), rect.center().y), part::DOT, faded(look.between, number.off));
        }
        if let Some(value) = shown {
            let knob = pos2(x(self.share(value)), rect.center().y);
            line(if way.turns() { knob.x..=rect.right() } else { rect.left()..=knob.x }, look.hold);
            let edge = egui::Stroke::new(part::THUMB_EDGE, faded(look.hold, number.off));
            ui.painter().circle(knob, part::THUMB - part::THUMB_EDGE / 2.0, look.paper, edge);
            if response.has_focus() {
                ui.painter().circle_stroke(knob, part::THUMB + 2.0, egui::Stroke::new(2.0, look.hold));
            }
        }
        let _ = response.on_hover_text(if number.key.is_empty() {
            number.name.to_string()
        } else {
            format!("{}  {}", number.name, shortcut(ui.ctx(), number.key))
        });
        turn
    }

    /// Where the arrows of the keyboard lead. They are the slider's own, at its ends and without a value too.
    fn keys(&self, ui: &Ui, way: Way) -> Option<f64> {
        let (more, less) = if way.turns() { (Key::ArrowLeft, Key::ArrowRight) } else { (Key::ArrowRight, Key::ArrowLeft) };
        let mut by = 0.0;
        take_keys(ui, |key, held| {
            let far = if held.shift { FAR } else { 1.0 };
            let step = match key {
                Key::ArrowUp => far,
                Key::ArrowDown => -far,
                _ if key == more => far,
                _ if key == less => -far,
                _ => return false,
            };
            by += step;
            true
        });
        let value = self.number.value?;
        Some(self.number.checked(value + by * self.number.step)).filter(|to| *to != value)
    }
}
