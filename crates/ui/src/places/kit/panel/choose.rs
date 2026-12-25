//! What one chooses with: list, text with choices, segments, switch, check, chips, color labels, swatch, reference point.

use craft::ui::contract::{Entry, Props as _, Show as _, ShowContainer as _, Trigger};
use craft::ui::menu::{Menu, MenuItem};
use craft::ui::runtime::env::Env;
use craft_ext::ui::runtime::shown::passes;
use egui::{Align2, Color32, CursorIcon, Id, Key, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};

use super::super::controls::{focus_ring, shortcut};
use super::super::field::{Shape, Typed, picked, typed_in, typed_live};
use super::super::icon::{self, Icon};
use super::super::text::{lay, lay_in, lay_lines, say};
use super::super::way::Way;
use super::super::{KitWords, key, named, press, press_check, press_on};
use super::popover::{find_height, find_list_at};
use super::{FindPick, MIXED, PATIENCE, Row, bare_field, faded, field_frame, tip};
use crate::app::appearance::in_window;
use crate::places::tokens::{AS_IT_IS, Look, bold, font, part, size};

/// One of the values of a [`List`].
#[derive(Clone, Debug)]
pub struct Choice<T> {
    value: T,
    words: String,
    note: String,
    key: &'static str,
    icon: Option<Icon>,
    off: bool,
    why: String,
}

impl<T> Choice<T> {
    pub fn new(value: T, words: impl Into<String>) -> Choice<T> {
        Choice { value, words: words.into(), note: String::new(), key: "", icon: None, off: false, why: String::new() }
    }

    /// Off for the reason `why`, which its tooltip in the menu gives. A list with a search shows it off without the reason.
    #[must_use]
    pub fn off_for(self, why: impl Into<String>) -> Self {
        Choice { off: true, why: why.into(), ..self }
    }

    /// Quiet words after it in the open list.
    #[must_use]
    pub fn note(self, note: impl Into<String>) -> Self {
        Choice { note: note.into(), ..self }
    }

    #[must_use]
    pub fn key(self, key: &'static str) -> Self {
        Choice { key, ..self }
    }

    #[must_use]
    pub fn icon(self, icon: Icon) -> Self {
        Choice { icon: Some(icon), ..self }
    }

    #[must_use]
    pub fn off(self, off: bool) -> Self {
        Choice { off, ..self }
    }
}

/// One of several fixed values, behind a chevron.
#[derive(Clone, Debug)]
pub struct List<'a, T> {
    name: &'a str,
    key: &'a str,
    now: Option<&'a T>,
    choices: &'a [Choice<T>],
    icon: Option<Icon>,
    find: &'a str,
    off: bool,
    bad: bool,
}

impl<'a, T: Clone + PartialEq> List<'a, T> {
    /// A list called `name` that stands at `now`; `None` while the things selected differ.
    pub fn new(name: &'a str, now: Option<&'a T>, choices: &'a [Choice<T>]) -> List<'a, T> {
        List { name, key: "", now, choices, icon: None, find: "", off: false, bad: false }
    }

    #[must_use]
    pub fn key(self, key: &'a str) -> Self {
        List { key, ..self }
    }

    /// A sign before it.
    #[must_use]
    pub fn icon(self, icon: Icon) -> Self {
        List { icon: Some(icon), ..self }
    }

    /// It opens with a search called `find`, for a list with more than one sees at once. It finds the words, also in English, and the notes.
    #[must_use]
    pub fn find(self, find: &'a str) -> Self {
        List { find, ..self }
    }

    #[must_use]
    pub fn off(self, off: bool) -> Self {
        List { off, ..self }
    }

    #[must_use]
    pub fn bad(self, bad: bool) -> Self {
        List { bad, ..self }
    }

    /// The values under `opener`, a button that opens them: a list that adds to something and stands at nothing.
    pub fn under(&self, ui: &mut Ui, opener: &Response) -> Option<T> {
        let nth = if self.find.is_empty() { self.menu(ui, opener, None) } else { self.found(ui, opener, None) };
        nth.and_then(|nth| self.choices.get(nth)).map(|choice| choice.value.clone())
    }

    /// Shows it in `rect`. Gives the value that was picked, when it is another one.
    pub fn show(self, ui: &mut Ui, rect: Rect) -> Option<T> {
        let look = Look::of(ui);
        let chosen = self.now.and_then(|now| self.choices.iter().position(|choice| choice.value == *now));
        let words = chosen.and_then(|nth| self.choices.get(nth)).map_or(MIXED, |choice| choice.words.as_str());
        let id = ui.scope_id().with(("panel.list", key(ui, self.name)));
        let response = press(ui, rect, id, self.name, !self.off);
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::ComboBox, !self.off, self.name);
            info.current_text_value = Some(words.to_string());
            info
        });
        field_frame(ui, rect, (response.hovered(), response.has_focus(), self.bad, self.off));
        let mut left = rect.left() + part::INSET;
        if let Some(icon) = self.icon {
            sign(ui, rect, icon, faded(look.quiet, self.off));
            left += part::SIGN + part::S;
        }
        let ink = faded(if chosen.is_some() { look.text } else { look.quiet }, self.off);
        let laid = lay_in(ui.painter(), words, font(part::TEXT), ink, rect.right() - part::CHEVRON_ROOM - left);
        let cut = laid.elided;
        ui.painter().galley(Way::of(rect).rect(Align2::LEFT_CENTER.anchor_size(pos2(left, rect.center().y), laid.size())).min, laid, ink);
        chevron(ui, rect, faded(look.quiet, self.off));
        if self.off {
            tip(ui, response, self.name, self.key);
            return None;
        }
        // A value the list has no room for is told by the tooltip, after the name.
        let told = if cut { named(ui, self.name, words) } else { self.name.to_string() };
        let nth = if self.find.is_empty() { self.menu(ui, &response, chosen) } else { self.found(ui, &response, chosen) };
        tip(ui, response, &told, self.key);
        nth.filter(|nth| Some(*nth) != chosen).and_then(|nth| self.choices.get(nth)).map(|choice| choice.value.clone())
    }

    /// The values in a menu.
    fn menu(&self, ui: &mut Ui, opener: &Response, chosen: Option<usize>) -> Option<usize> {
        let entry = |(nth, choice): (usize, &Choice<T>)| {
            let mut entry = Entry::new(nth, choice.words.clone()).enabled(!choice.off).checked(chosen == Some(nth));
            if let Some(icon) = choice.icon {
                entry = entry.icon(icon.spec());
            }
            if !choice.why.is_empty() {
                entry = entry.disabled_reason(choice.why.clone());
            }
            match (choice.key, choice.note.as_str()) {
                ("", "") => entry,
                ("", note) => entry.shortcut(note.to_string()),
                (key, _) => entry.shortcut(shortcut(ui.ctx(), key)),
            }
        };
        let entries: Vec<Entry<usize>> = self.choices.iter().enumerate().map(entry).collect();
        let menu = Menu::new(self.name.to_string()).opened_by(opener, Trigger::Click);
        in_window(ui, opener.id.with("menu"), |ui| picked(menu.pick(ui, &entries).picked, ui))
    }

    /// The values under a search, in the order of [`nearness`], and Enter takes the first one. It opens at the value the list
    /// stands at.
    fn found(&self, ui: &mut Ui, opener: &Response, chosen: Option<usize>) -> Option<usize> {
        if ui.is_sizing_pass() {
            return None;
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        // The passes in which it opened and showed last.
        let (key, pass) = (opener.id.with("panel.list.open"), passes(ui.ctx()));
        let (first, last) = ui.data(|d| d.get_temp::<(u64, u64)>(key)).unwrap_or((pass, pass));
        let first = if pass.saturating_sub(last) > 1 { pass } else { first };
        // Its value stands in the middle of the list as it opens.
        let half = find_height(ui, false) / 2.0;
        let middle = |nth: usize| ((nth as f32 + 0.5) * part::row() - half).max(0.0);
        let from = chosen.filter(|_| pass.saturating_sub(first) < OPENS).map(middle);
        let mut open = false;
        let rows = |ui: &mut Ui, find: &str| {
            open = true;
            let typed = find.trim();
            let find = typed.to_lowercase();
            let rank = |choice: &Choice<T>| {
                let words = choice.words.to_lowercase();
                let english = || super::super::key(ui, &choice.words).to_lowercase().contains(&find);
                (words.contains(&find) || choice.note.to_lowercase().contains(&find) || english()).then(|| nearness(&choice.words, typed))
            };
            let mut some: Vec<(u8, usize, &Choice<T>)> =
                self.choices.iter().enumerate().filter_map(|(nth, choice)| Some((rank(choice)?, nth, choice))).collect();
            some.sort_by_key(|(rank, nth, _)| (*rank, *nth));
            let mut pick = if enter && !find.is_empty() { some.iter().find(|(.., choice)| !choice.off).map(|(_, nth, _)| *nth) } else { None };
            for (_, nth, choice) in some {
                let on = chosen == Some(nth);
                let room = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), part::row()));
                if !ui.is_rect_visible(room) {
                    ui.allocate_space(room.size());
                    continue;
                }
                let mut row = Row::new(("panel.list.row", nth), &choice.words).quiet(&choice.note).on(on).off(choice.off).plain();
                if let Some(icon) = choice.icon {
                    row = row.icon(icon);
                }
                if row.show(ui).1.is_some() {
                    pick = Some(nth);
                }
            }
            pick
        };
        let pick = find_list_at(ui, opener, self.name, self.find, rows, None, from);
        ui.data_mut(|d| {
            if open {
                d.insert_temp(key, (first, pass));
            } else {
                d.remove::<(u64, u64)>(key);
            }
        });
        match pick? {
            FindPick::Row(nth) => Some(nth),
            FindPick::Foot(_) => None,
        }
    }
}

/// How far `words` are from what was typed, the nearest first: the same, the same but for capitals, words that begin with it, and
/// all others. So "a" finds the glyph a before A and AE.
fn nearness(words: &str, typed: &str) -> u8 {
    if words == typed {
        return 0;
    }
    let (words, typed) = (words.to_lowercase(), typed.to_lowercase());
    if words == typed {
        1
    } else if words.starts_with(&typed) {
        2
    } else {
        3
    }
}

/// For how many passes after it opened a list with a search goes to its value: the first of them only measure it.
const OPENS: u64 = 3;

/// The sign at the start of the field in `rect`.
fn sign(ui: &Ui, rect: Rect, icon: Icon, colour: Color32) {
    let at = Rect::from_center_size(pos2(rect.left() + part::INSET + part::SIGN / 2.0, rect.center().y), Vec2::splat(part::SIGN));
    icon::paint(ui.painter(), Way::of(rect).rect(at), icon, part::SIGN, colour);
}

/// The chevron at the end of the field in `rect`; gives its room.
pub(super) fn chevron(ui: &Ui, rect: Rect, colour: Color32) -> Rect {
    let at = Way::of(rect).rect(Rect::from_min_max(pos2(rect.right() - part::CHEVRON_ROOM, rect.top()), rect.max));
    icon::paint(ui.painter(), at, Icon::Down, part::CHEVRON, colour);
    at
}

/// A field for text, with common values behind a chevron when it has any.
#[derive(Clone, Copy, Debug)]
pub struct Text<'a> {
    name: &'a str,
    key: &'a str,
    text: Option<&'a str>,
    placeholder: &'a str,
    choices: &'a [&'a str],
    choices_note: &'a str,
    icon: Option<Icon>,
    off: bool,
    bad: bool,
    take: bool,
    shape: Shape,
}

impl<'a> Text<'a> {
    /// A field called `name` that holds `text`; `None` while the things selected differ.
    pub fn new(name: &'a str, text: Option<&'a str>) -> Text<'a> {
        Text {
            name,
            key: "",
            text,
            placeholder: "",
            choices: &[],
            choices_note: "",
            icon: None,
            off: false,
            bad: false,
            take: false,
            shape: Shape::PANEL,
        }
    }

    #[must_use]
    pub fn key(self, key: &'a str) -> Self {
        Text { key, ..self }
    }

    /// What stands in it, quiet, while it is empty.
    #[must_use]
    pub fn placeholder(self, placeholder: &'a str) -> Self {
        Text { placeholder, ..self }
    }

    #[must_use]
    pub fn choices(self, choices: &'a [&'a str]) -> Self {
        Text { choices, ..self }
    }

    /// What the tooltip of each of the choices says.
    #[must_use]
    pub fn choices_note(self, choices_note: &'a str) -> Self {
        Text { choices_note, ..self }
    }

    #[must_use]
    pub fn icon(self, icon: Icon) -> Self {
        Text { icon: Some(icon), ..self }
    }

    #[must_use]
    pub fn off(self, off: bool) -> Self {
        Text { off, ..self }
    }

    #[must_use]
    pub fn bad(self, bad: bool) -> Self {
        Text { bad, ..self }
    }

    /// It has `lines` lines, for a rect of [`super::long`] or [`super::long_row`]: Enter breaks the line, and the text is entered
    /// by leaving the field.
    #[must_use]
    pub fn lines(self, lines: usize) -> Self {
        Text { shape: Shape { lines, ..self.shape }, ..self }
    }

    /// The most characters it takes; 4,000 without.
    #[must_use]
    pub fn limit(self, limit: usize) -> Self {
        Text { shape: Shape { limit, ..self.shape }, ..self }
    }

    /// Its characters are equally wide, as in code.
    #[must_use]
    pub fn mono(self) -> Self {
        Text { shape: Shape { mono: true, ..self.shape }, ..self }
    }

    /// It asks for the keyboard, as the first field of a dialog that opens. Pass `true` until [`Typed::has_focus`] says that
    /// the keyboard is there.
    #[must_use]
    pub fn take(self, take: bool) -> Self {
        Text { take, ..self }
    }

    /// Shows it in `rect`. Gives the text once it is entered or picked, when it is another one.
    pub fn show(self, ui: &mut Ui, rect: Rect) -> Option<String> {
        let dash = if self.text.is_none() { MIXED } else { self.placeholder };
        let field = |ui: &mut Ui, at: Rect, id: Id, take: bool| {
            typed_in(ui, at, id, (self.name, self.text.unwrap_or_default(), dash), self.take || take, self.shape)
        };
        let (out, chosen) = self.framed(ui, rect, dash, field);
        chosen.or(out.entered).filter(|text| Some(text.as_str()) != self.text)
    }

    /// Shows it in `rect` for what follows the typing, such as a sample or the rows a dialog shows: `text` changes with every
    /// key, and [`Typed::entered`] has it whenever it changed. `text` takes the place of what [`Text::new`] was given.
    pub fn live(self, ui: &mut Ui, rect: Rect, text: &mut String) -> Typed {
        let before = text.clone();
        let now = Text { text: Some(&before), ..self };
        let field =
            |ui: &mut Ui, at: Rect, id: Id, take: bool| typed_live(ui, at, id, (self.name, self.placeholder), text, self.take || take, self.shape);
        let (mut out, chosen) = now.framed(ui, rect, self.placeholder, field);
        if let Some(chosen) = chosen.filter(|chosen| *chosen != before) {
            text.clone_from(&chosen);
            out.entered = Some(chosen);
        }
        out
    }

    /// The frame, the sign and the chevron around the room that `field` fills, and what was picked behind the chevron. `field` is told
    /// when a press beside the text asks for the keyboard.
    fn framed(self, ui: &mut Ui, rect: Rect, dash: &str, field: impl FnOnce(&mut Ui, Rect, Id, bool) -> Typed) -> (Typed, Option<String>) {
        let look = Look::of(ui);
        let id = ui.scope_id().with(("panel.text", key(ui, self.name)));
        let quiet = faded(look.quiet, self.off);
        let held = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let over = ui.rect_contains_pointer(rect);
        field_frame(ui, rect, (over, held && !self.off, self.bad, self.off));
        let way = Way::of(rect);
        let mut inner = rect;
        if let Some(icon) = self.icon {
            sign(ui, rect, icon, quiet);
            inner.min.x += part::INSET + part::SIGN;
        }
        if !self.choices.is_empty() {
            inner.max.x = way.rect(chevron(ui, rect, quiet)).left().max(inner.left());
        }
        let left = inner.left() + if self.icon.is_some() { part::S } else { part::INSET };
        if self.off {
            let response = ui.interact(rect, id, Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::TextInput, false, self.name));
            let (words, ink) = match self.text.filter(|text| !text.is_empty()) {
                Some(text) => (text, faded(look.text, true)),
                None => (dash, quiet),
            };
            let cut = if self.shape.lines > 1 {
                let laid = lay_lines(ui.painter(), words, font(part::TEXT), ink, inner.right() - part::INSET - left);
                let at = way.rect(Rect::from_min_size(pos2(left, rect.top() + part::S), laid.size())).min;
                ui.painter().with_clip_rect(ui.clip_rect().intersect(rect.shrink(1.0))).galley(at, laid, ink);
                false
            } else {
                let line = way.rect(Rect::from_min_max(pos2(left, rect.top()), pos2(inner.right().max(left), rect.bottom())));
                super::super::write_line(ui, line.left_center(), words, font(part::TEXT), ink, line.width())
            };
            ui.data_mut(|d| d.remove::<bool>(id));
            let told = if cut { named(ui, self.name, words) } else { self.name.to_string() };
            tip(ui, response, &told, self.key);
            return (Typed::default(), None);
        }
        // The sign and the room before the text belong to the field: a press there opens it too.
        let (asks, pass) = (id.with("asks"), passes(ui.ctx()));
        if ui.interact(rect, id.with("edge"), Sense::CLICK).on_hover_cursor(CursorIcon::Text).clicked() {
            ui.data_mut(|d| d.insert_temp(asks, pass));
        }
        let take = !held && ui.data(|d| d.get_temp::<u64>(asks)).is_some_and(|asked| pass.saturating_sub(asked) <= PATIENCE);
        let out = bare_field(ui, way, inner, left, id.with("clip"), |ui, at| field(ui, at, id.with("typed"), take));
        if out.has_focus {
            ui.data_mut(|d| d.remove::<u64>(asks));
        }
        if out.has_focus != held {
            ui.data_mut(|d| d.insert_temp(id, out.has_focus));
            ui.ctx().request_repaint();
        }
        let chosen = self.common(ui, rect, id);
        (out, chosen)
    }

    /// The menu behind the chevron.
    fn common(&self, ui: &mut Ui, rect: Rect, id: Id) -> Option<String> {
        if self.choices.is_empty() {
            return None;
        }
        let at = Way::of(rect).rect(Rect::from_min_max(pos2(rect.right() - part::CHEVRON_ROOM, rect.top()), rect.max)).shrink(1.0);
        let response = press(ui, at, id.with("common"), self.name, true);
        if response.hovered() {
            let look = Look::of(ui);
            ui.painter().rect_filled(at, look.radius_chip, look.hover);
            icon::paint(ui.painter(), at, Icon::Down, part::CHEVRON, look.quiet);
        }
        let entry = |(nth, words): (usize, &&str)| Entry::new(nth, (*words).to_string()).checked(self.text == Some(*words));
        let entries: Vec<Entry<usize>> = self.choices.iter().enumerate().map(entry).collect();
        let menu = Menu::new(self.name.to_string()).opened_by(&response, Trigger::Click);
        let nth = in_window(ui, response.id.with("menu"), |ui| {
            let nth = if self.choices_note.is_empty() {
                menu.pick(ui, &entries).picked
            } else {
                let noted = |ui: &mut Ui| {
                    let mut ran = None;
                    for (nth, words) in self.choices.iter().enumerate() {
                        let row = MenuItem::new((*words).to_string()).check(self.text == Some(*words)).tooltip(self.choices_note.to_string());
                        if row.show(ui).ran {
                            ran = Some(nth);
                        }
                    }
                    ran
                };
                menu.show(ui, |ui, _| noted(ui)).inner.flatten()
            };
            picked(nth, ui)
        })?;
        self.choices.get(nth).map(|words| (*words).to_string())
    }
}

/// One of the choices of [`segments`].
#[derive(Clone, Copy, Debug)]
pub struct Segment<'a, T> {
    value: T,
    icon: Option<Icon>,
    name: &'a str,
    key: &'a str,
    off: bool,
}

impl<'a, T> Segment<'a, T> {
    /// It shows an icon, and `name` is its tooltip.
    pub fn icon(value: T, icon: Icon, name: &'a str) -> Segment<'a, T> {
        Segment { value, icon: Some(icon), name, key: "", off: false }
    }

    pub fn words(value: T, words: &'a str) -> Segment<'a, T> {
        Segment { value, icon: None, name: words, key: "", off: false }
    }

    #[must_use]
    pub fn key(self, key: &'a str) -> Self {
        Segment { key, ..self }
    }

    #[must_use]
    pub fn off(self, off: bool) -> Self {
        Segment { off, ..self }
    }
}

/// How far the segments stand inside their ground, and from each other.
const SEGMENT_IN: f32 = 2.0;
const SEGMENT_GAP: f32 = 1.0;

/// How `room` is shared among segments whose words or signs take `needs`: equally, unless that would cut one. Then each
/// has what it takes and an equal part of what is left, and where all of them take more than there is, its part of that.
fn shares(needs: &[f32], room: f32) -> Vec<f32> {
    let count = needs.len().max(1) as f32;
    if needs.iter().all(|need| *need <= room / count) {
        return vec![room / count; needs.len()];
    }
    let all: f32 = needs.iter().sum();
    needs.iter().map(|need| if all <= room { need + (room - all) / count } else { need * room / all }).collect()
}

/// Two to five choices beside each other, one of them on; none while the things selected differ. Gives the one that was
/// pressed.
pub fn segments<T: Copy + PartialEq>(ui: &mut Ui, rect: Rect, now: Option<T>, all: &[Segment<'_, T>]) -> Option<T> {
    let look = Look::of(ui);
    ui.painter().rect_filled(rect, look.radius, look.hover);
    let inner = rect.shrink(SEGMENT_IN);
    let room = (inner.width() - SEGMENT_GAP * (all.len().max(1) as f32 - 1.0)).max(0.0);
    let needs: Vec<f32> = all
        .iter()
        .map(|one| match one.icon {
            Some(_) => size::icon(),
            None => lay(ui.painter(), one.name, bold(part::TEXT), look.text).size().x.ceil(),
        } + part::XS)
        .collect();
    let mut left = inner.left();
    let mut pressed = None;
    for ((nth, one), wide) in all.iter().enumerate().zip(shares(&needs, room)) {
        let at = Way::of(rect).rect(Rect::from_min_size(pos2(left, inner.top()), vec2(wide, inner.height())));
        left += wide + SEGMENT_GAP;
        let on = now == Some(one.value);
        // The first segment tells the group from another one with the same words in the panel.
        let id = ui.scope_id().with(("panel.segment", all.first().map(|first| key(ui, first.name)), nth, key(ui, one.name)));
        let response = press_on(ui, at, id, one.name, !one.off, on);
        if on {
            ui.painter().rect(at, part::SWATCH_CORNER, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Outside);
        }
        focus_ring(ui, &response, at, look);
        let lit = !one.off && response.hovered();
        let mut cut = false;
        if let Some(icon) = one.icon {
            icon::paint(ui.painter(), at, icon, size::icon(), faded(if on { look.hold } else { look.icon }, one.off));
        } else {
            let ink = faded(if on || lit { look.text } else { look.quiet }, one.off);
            let laid = lay_in(ui.painter(), one.name, bold(part::TEXT), ink, at.width() - part::XS);
            cut = laid.elided;
            ui.painter().galley(Align2::CENTER_CENTER.anchor_size(at.center(), laid.size()).min, laid, ink);
        }
        let clicked = response.clicked();
        if one.icon.is_some() || cut || !one.key.is_empty() {
            tip(ui, response, one.name, one.key);
        }
        if clicked && !on {
            pressed = Some(one.value);
        }
    }
    pressed
}

/// A row that turns something on or off at once: `name` where one begins to read, the switch at the end. Gives what it is to be.
pub fn switch(ui: &mut Ui, name: &str, on: Option<bool>, off: bool) -> Option<bool> {
    switch_noted(ui, name, "", on, off)
}

/// [`switch`], off for the reason `why`, which its tooltip gives; no reason leaves it as it is.
pub fn switch_off_for(ui: &mut Ui, name: &str, why: Option<&str>, on: Option<bool>, off: bool) -> Option<bool> {
    turned(ui, name, ("", why.unwrap_or_default()), on, off || why.is_some())
}

/// [`switch`] with `note` quiet before the track.
pub fn switch_noted(ui: &mut Ui, name: &str, note: &str, on: Option<bool>, off: bool) -> Option<bool> {
    turned(ui, name, (note, ""), on, off)
}

fn turned(ui: &mut Ui, name: &str, (note, why): (&str, &str), on: Option<bool>, off: bool) -> Option<bool> {
    let look = Look::of(ui);
    let rect = super::one(ui);
    let lit = on == Some(true);
    let response = press_on(ui, rect, ui.scope_id().with(("panel.switch", key(ui, name))), name, !off, lit);
    let [wide, high] = part::SWITCH;
    let way = Way::of(rect);
    let track = Rect::from_center_size(pos2(rect.right() - wide / 2.0, rect.center().y), vec2(wide, high));
    ui.painter().rect_filled(way.rect(track), high / 2.0, faded(if lit { look.hold } else { look.track }, off));
    focus_ring(ui, &response, way.rect(track), look);
    let x = match on {
        Some(true) => track.right() - high / 2.0,
        Some(false) => track.left() + high / 2.0,
        None => track.center().x,
    };
    let knob = if lit { look.on_hold } else { AS_IT_IS };
    ui.painter().circle_filled(way.pos(pos2(x, track.center().y)), part::KNOB, faded(knob, off));
    let mut words = Rect::from_min_max(rect.min, pos2(track.left() - part::M, rect.bottom()));
    if !note.is_empty() {
        // It takes half of the room at most, so that the name keeps the rest.
        let quiet = faded(look.quiet, off);
        let laid = lay_in(ui.painter(), note, font(part::TEXT), quiet, words.width() / 2.0);
        let at = Rect::from_min_size(pos2(words.right() - laid.size().x, rect.center().y - laid.size().y / 2.0), laid.size());
        ui.painter().galley(way.rect(at).min, laid, quiet);
        let said = ui.interact(way.rect(at), response.id.with("note"), Sense::hover());
        said.widget_info(|| WidgetInfo::labeled(Role::Label, true, note));
        words.max.x = at.left() - part::M;
    }
    let response = if why.is_empty() { response } else { tip(ui, response, &format!("{name}: {why}"), "") };
    beside(ui, way.rect(words), name, response, off).clicked().then_some(!lit)
}

/// `name` in `rect`, with a tooltip where it is cut.
fn beside(ui: &Ui, rect: Rect, name: &str, response: Response, off: bool) -> Response {
    let ink = faded(Look::of(ui).text, off);
    let cut = super::super::write_line(ui, rect.left_center(), name, font(part::TEXT), ink, rect.width());
    if cut { tip(ui, response, name, "") } else { response }
}

/// The box of a check in `rect`, which is the room to press. Gives what it is to be.
pub fn check_at(ui: &mut Ui, rect: Rect, name: &str, on: Option<bool>, off: bool) -> Option<bool> {
    let response = press_check(ui, rect, ui.scope_id().with(("panel.check", key(ui, name))), name, !off, on);
    check_box(ui, rect.center(), &response, on, off, Look::of(ui).track);
    let clicked = response.clicked();
    tip(ui, response, name, "");
    clicked.then_some(on != Some(true))
}

/// As [`check_at`] for a box that stands in every row of a long list, with the thin edge of a field.
pub fn check_in_row(ui: &mut Ui, rect: Rect, name: &str, on: bool) -> Option<bool> {
    let response = press_on(ui, rect, ui.scope_id().with("panel.check"), name, true, on);
    check_box(ui, rect.center(), &response, Some(on), false, Look::of(ui).edge);
    let clicked = response.clicked();
    tip(ui, response, name, "");
    clicked.then_some(!on)
}

/// Draws the box of a check that `response` switches, for one that stands in something larger one presses. `edge` is the color
/// of the frame while the box is empty.
pub fn check_box(ui: &Ui, middle: egui::Pos2, response: &Response, on: Option<bool>, off: bool, edge: Color32) {
    let look = Look::of(ui);
    let at = Rect::from_center_size(middle, Vec2::splat(part::BOX));
    let lit = on == Some(true);
    let (ground, edge) = if lit { (look.hold, look.hold) } else { (look.paper, edge) };
    let edge = Stroke::new(1.0, faded(edge, off));
    ui.painter().rect(at, part::BOX_CORNER, faded(ground, off), edge, StrokeKind::Inside);
    focus_ring(ui, response, at, look);
    if lit {
        icon::paint(ui.painter(), at, Icon::Check, part::L, faded(look.on_hold, off));
    } else if on.is_none() {
        say(ui, at.center(), Align2::CENTER_CENTER, MIXED, font(part::TEXT), faded(look.quiet, off));
    }
}

/// A row with a check before `name`: whether it takes part. Gives what it is to be.
pub fn check(ui: &mut Ui, name: &str, on: Option<bool>, off: bool) -> Option<bool> {
    let rect = ui.allocate_space(vec2(ui.available_width(), part::check())).1;
    let response = press_check(ui, rect, ui.scope_id().with(("panel.check", key(ui, name))), name, !off, on);
    let way = Way::of(rect);
    check_box(ui, way.pos(pos2(rect.left() + part::BOX / 2.0, rect.center().y)), &response, on, off, Look::of(ui).track);
    let words = Rect::from_min_max(pos2(rect.left() + part::BOX + part::INSET, rect.top()), rect.max);
    beside(ui, way.rect(words), name, response, off).clicked().then_some(on != Some(true))
}

/// Where the next chip `wide` points wide goes when chips stand in rows over the width of `area`. `at` counts from the left.
pub(super) fn wrapped(at: &mut egui::Pos2, area: Rect, wide: f32) -> Rect {
    let (left, right) = (area.left(), area.right());
    if at.x > left && at.x + wide > right {
        *at = pos2(left, at.y + part::chip() + part::XS);
    }
    let rect = Rect::from_min_size(*at, vec2(wide, part::chip()));
    at.x = rect.right() + part::XS;
    Way::of(area).rect(rect)
}

/// Takes the room of the rows of chips that end at `at`.
pub(super) fn chips_end(ui: &mut Ui, at: egui::Pos2) {
    let area = ui.available_rect_before_wrap();
    ui.allocate_space(vec2(area.width(), at.y + part::chip() - area.top()));
}

/// Chips that are on or off, such as languages, in as many rows as they need. Features have [`super::feature_chips`]. Gives the place of the one that
/// was pressed.
pub fn chips(ui: &mut Ui, all: &[(&str, bool)]) -> Option<usize> {
    let look = Look::of(ui);
    if all.is_empty() {
        return None;
    }
    let area = ui.available_rect_before_wrap();
    let (mut at, mut pressed) = (area.min, None);
    for (nth, (words, on)) in all.iter().enumerate() {
        let ink = if *on { look.hold } else { look.quiet };
        // The weight is the same in every state, so that a chip keeps its width.
        let laid = lay_in(ui.painter(), words, bold(part::TEXT), ink, area.width() - 2.0 * part::M);
        let rect = wrapped(&mut at, area, laid.size().x.ceil() + 2.0 * part::M);
        let response = press_on(ui, rect, ui.scope_id().with(("panel.chip", nth, key(ui, words))), words, true, *on);
        let ground = match (*on, response.hovered()) {
            (true, _) => look.soft,
            (_, true) => look.hover,
            _ => Color32::TRANSPARENT,
        };
        let edge = if *on { Stroke::NONE } else { Stroke::new(1.0, look.edge) };
        ui.painter().rect(rect, look.radius_chip, ground, edge, StrokeKind::Inside);
        focus_ring(ui, &response, rect, look);
        ui.painter().galley(Align2::CENTER_CENTER.anchor_size(rect.center(), laid.size()).min, laid, ink);
        if response.clicked() {
            pressed = Some(nth);
        }
    }
    chips_end(ui, at);
    pressed
}

/// What was done with [`tags`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tag {
    /// The cross of the tag at this place was pressed.
    Remove(usize),
    /// This was typed in the field at the end.
    Add(String),
}

/// The side of the cross on a tag, and of its room.
const CROSS: f32 = 9.0;
const CROSS_ROOM: f32 = 16.0;
/// The field after the last tag.
const TAG_FIELD: f32 = 92.0;

/// Chips with a cross, and a field at the end for one more, called `add`; `remove` is the name of the cross. An empty `add`
/// leaves the field out.
pub fn tags(ui: &mut Ui, all: &[String], add: &str, remove: &str) -> Option<Tag> {
    let look = Look::of(ui);
    if all.is_empty() && add.is_empty() {
        return None;
    }
    let area = ui.available_rect_before_wrap();
    let (mut at, mut done) = (area.min, None);
    for (nth, words) in all.iter().enumerate() {
        let laid = lay_in(ui.painter(), words, font(part::TEXT), look.text, area.width() - 2.0 * part::M - CROSS_ROOM);
        let rect = wrapped(&mut at, area, laid.size().x.ceil() + part::M + part::XS + CROSS_ROOM + 3.0);
        ui.painter().rect_filled(rect, look.radius_chip, look.hover);
        let way = Way::of(rect);
        let at = way.rect(Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + part::M, rect.center().y), laid.size())).min;
        ui.painter().galley(at, laid, look.text);
        let cross = way.rect(Rect::from_center_size(pos2(rect.right() - 3.0 - CROSS_ROOM / 2.0, rect.center().y), Vec2::splat(CROSS_ROOM)));
        let response = press(ui, cross, ui.scope_id().with(("panel.tag", nth, words)), &named(ui, remove, words), true);
        if response.hovered() {
            ui.painter().rect_filled(cross, part::SWATCH_CORNER, look.track);
        }
        focus_ring(ui, &response, cross, look);
        icon::paint(ui.painter(), cross, Icon::Close, CROSS, look.icon);
        if tip(ui, response, remove, "").clicked() {
            done = Some(Tag::Remove(nth));
        }
    }
    if !add.is_empty() {
        let rect = wrapped(&mut at, area, TAG_FIELD.min(area.width()));
        let typed = Text::new(add, Some("")).placeholder(add).show(ui, rect);
        if let Some(words) = typed.map(|words| words.trim().to_string()).filter(|words| !words.is_empty()) {
            done = Some(Tag::Add(words));
        }
    }
    chips_end(ui, at);
    done
}

/// Color labels, each with its name and its color, in as many rows as they need; no color is a ring. `now` is the place of the one that is set,
/// `None` while the things selected differ. Gives the place of the one that was pressed.
pub fn labels(ui: &mut Ui, dots: &[(&str, Option<Color32>)], now: Option<usize>) -> Option<usize> {
    let look = Look::of(ui);
    // The first dot stands on the margin, so its room to press stands out over it.
    let (over, step) = (part::LABEL / 2.0 - part::LABEL_DOT, part::LABEL + 2.0);
    let in_row = (((ui.available_width() + over + 2.0) / step).floor() as usize).max(1);
    let high = part::field();
    let rect = ui.allocate_space(vec2(ui.available_width(), dots.len().div_ceil(in_row) as f32 * high)).1;
    let mut pressed = None;
    for (nth, (name, fill)) in dots.iter().enumerate() {
        let left = rect.left() - over + (nth % in_row) as f32 * step;
        let middle = rect.top() + ((nth / in_row) as f32 + 0.5) * high;
        let at = Way::of(rect).rect(Rect::from_center_size(pos2(left + part::LABEL / 2.0, middle), Vec2::splat(part::LABEL)));
        let on = now == Some(nth);
        let response = press_on(ui, at, ui.scope_id().with(("panel.label", nth)), name, true, on);
        match fill {
            Some(fill) => ui.painter().circle_filled(at.center(), part::LABEL_DOT, *fill),
            None => ui.painter().circle_stroke(at.center(), part::LABEL_DOT - 0.75, Stroke::new(1.5, look.track)),
        };
        if on {
            ui.painter().circle_stroke(at.center(), part::LABEL / 2.0 - 1.0, Stroke::new(2.0, look.hold));
        }
        focus_ring(ui, &response, at, look);
        if tip(ui, response, name, "").clicked() && !on {
            pressed = Some(nth);
        }
    }
    pressed
}

/// A swatch of `colour` in the middle of `rect`; the response opens its popover or picks it.
pub fn swatch(ui: &mut Ui, rect: Rect, name: &str, colour: Color32, on: bool) -> Response {
    let look = Look::of(ui);
    let at = Rect::from_center_size(rect.center(), Vec2::splat(part::SWATCH));
    let response = press_on(ui, at, ui.scope_id().with(("panel.swatch", key(ui, name))), name, true, on);
    ui.painter().rect(at, part::SWATCH_CORNER, colour, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    if on {
        ui.painter().rect_stroke(at.expand(1.0), part::SWATCH_CORNER + 1.0, Stroke::new(2.0, look.hold), StrokeKind::Outside);
    }
    focus_ring(ui, &response, at, look);
    tip(ui, response, name, "")
}

/// Nine points of a box, 3 × 3 dots, `now` the marked one: 0 is at the top left, 8 at the bottom right, in every language. Gives the dot that was pressed.
pub fn reference(ui: &mut Ui, rect: Rect, name: &str, now: Option<usize>, off: bool) -> Option<usize> {
    let look = Look::of(ui);
    let side = rect.width().min(rect.height());
    let all = Rect::from_center_size(rect.center(), Vec2::splat(side));
    ui.painter().rect(all, look.radius_chip, faded(look.paper, off), Stroke::new(1.0, faded(look.edge, off)), StrokeKind::Inside);
    let inner = all.shrink(part::XS);
    let third = inner.width() / 3.0;
    let [small, large] = part::REFERENCE_DOTS;
    let words = Env::of(ui).words::<KitWords>();
    let mut pressed = None;
    for nth in 0..9_usize {
        let (row, column) = (nth / 3, nth % 3);
        let at = Rect::from_min_size(inner.min + vec2(column as f32 * third, row as f32 * third), Vec2::splat(third));
        let on = now == Some(nth);
        let response = press_on(
            ui,
            at,
            ui.scope_id().with(("panel.reference", key(ui, name), nth)),
            &words.numbered.fill(&[("name", name), ("n", (nth + 1).to_string().as_str())]),
            !off,
            on,
        );
        let lit = on || (!off && response.hovered());
        ui.painter().circle_filled(at.center(), if on { large } else { small }, faded(if lit { look.hold } else { look.between }, off));
        focus_ring(ui, &response, at, look);
        if tip(ui, response, name, "").clicked() && !on {
            pressed = Some(nth);
        }
    }
    pressed
}

#[cfg(test)]
mod tests {
    use super::{nearness, shares};

    #[test]
    fn segments_are_equal_until_one_would_be_cut() {
        assert_eq!(shares(&[20.0, 30.0], 100.0), [50.0, 50.0]);
        assert_eq!(shares(&[60.0, 20.0], 100.0), [70.0, 30.0]);
        assert_eq!(shares(&[150.0, 50.0], 100.0), [75.0, 25.0]);
    }

    #[test]
    fn a_search_finds_the_name_as_it_was_typed_first() {
        let sorted = |typed: &str| {
            let mut names = ["A", "AE", "Aacute", "a", "ae", "ordfeminine.a"];
            names.sort_by_key(|name| nearness(name, typed));
            names
        };
        assert_eq!(sorted("a"), ["a", "A", "AE", "Aacute", "ae", "ordfeminine.a"]);
        assert_eq!(sorted("ae"), ["ae", "AE", "A", "Aacute", "a", "ordfeminine.a"]);
        assert_eq!(sorted("AE")[0], "AE");
    }
}
