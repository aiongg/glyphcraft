//! Buttons, and the menu one of them opens.

use std::cell::Cell;
use std::rc::Rc;

use craft::ui::contract::{Entry, ShowContainer as _, Trigger};
use craft::ui::menu::{Menu, entry_rows};
use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Response, Shape, Ui, pos2, vec2};

use super::super::controls::focus_ring;
use super::super::field::picked;
use super::super::icon::{self, Icon};
use super::super::text::{lay, lay_in};
use super::super::way::Way;
use super::super::{KitWords, key, press, press_on};
use super::{faded, tip};
use crate::app::appearance::in_window;
use crate::places::tokens::{Look, bold, font, part, size};
use crate::places::used::{self, Thing};

/// A row of a menu: what it is called where it is picked, and its words.
#[derive(Clone, Debug)]
pub enum MenuRow {
    Row {
        id: &'static str,
        words: String,
        key: &'static str,
        /// `Some` for a row with a check mark.
        on: Option<bool>,
        off: bool,
        /// Why it is off, for its tooltip.
        why: Option<String>,
        icon: Option<Icon>,
    },
    Head(String),
    Line,
    /// A row with `rows` of its own in a menu beside it. A pick there gives `id`, and its place is put into `chosen`.
    Sub {
        id: &'static str,
        words: String,
        rows: Vec<String>,
        chosen: Rc<Cell<Option<usize>>>,
    },
}

impl MenuRow {
    pub fn new(id: &'static str, words: impl Into<String>) -> MenuRow {
        MenuRow::Row { id, words: words.into(), key: "", on: None, off: false, why: None, icon: None }
    }

    /// The key that does the same.
    #[must_use]
    pub fn key(mut self, new: &'static str) -> MenuRow {
        if let MenuRow::Row { key, .. } = &mut self {
            *key = new;
        }
        self
    }

    /// The row has a check mark while `on`.
    #[must_use]
    pub fn on(mut self, new: bool) -> MenuRow {
        if let MenuRow::Row { on, .. } = &mut self {
            *on = Some(new);
        }
        self
    }

    #[must_use]
    pub fn off(mut self, new: bool) -> MenuRow {
        if let MenuRow::Row { off, .. } = &mut self {
            *off = new;
        }
        self
    }

    /// Off for the reason `new`, which its tooltip gives; no reason leaves it as it is.
    #[must_use]
    pub fn off_for(mut self, new: Option<String>) -> MenuRow {
        if let MenuRow::Row { off, why, .. } = &mut self
            && new.is_some()
        {
            (*off, *why) = (true, new);
        }
        self
    }

    #[must_use]
    pub fn icon(mut self, new: Icon) -> MenuRow {
        if let MenuRow::Row { icon, .. } = &mut self {
            *icon = Some(new);
        }
        self
    }

    fn entry(&self, ctx: &egui::Context) -> Entry<&'static str> {
        match self {
            MenuRow::Row { id, words, key, on, off, why, icon } => {
                let mut entry = Entry::new(*id, words.clone()).enabled(!off);
                if let Some(why) = why {
                    entry = entry.disabled_reason(why.clone());
                }
                if let Some(on) = on {
                    entry = entry.checked(*on);
                }
                if let Some(icon) = icon {
                    entry = entry.icon(icon.spec());
                }
                if key.is_empty() { entry } else { entry.shortcut(super::super::controls::shortcut(ctx, key)) }
            }
            MenuRow::Head(words) => Entry::heading(words.clone()),
            MenuRow::Line => Entry::separator(),
            MenuRow::Sub { id, words, .. } => Entry::new(*id, words.clone()),
        }
    }
}

/// The menu a press on `opener` opens. Call it in every pass the button shows. Gives the id of the row that was picked.
pub fn menu(ui: &mut Ui, opener: &Response, name: &str, rows: &[MenuRow]) -> Option<&'static str> {
    let entries: Vec<Entry<&'static str>> = rows.iter().map(|row| row.entry(ui.ctx())).collect();
    let menu = Menu::new(name.to_string()).opened_by(opener, Trigger::Click);
    in_window(ui, opener.id.with("menu"), |ui| {
        let chosen = if rows.iter().any(|row| matches!(row, MenuRow::Sub { .. })) {
            menu.show(ui, |ui, _| with_submenus(ui, rows, &entries)).inner.flatten()
        } else {
            menu.pick(ui, &entries).picked
        };
        picked(chosen, ui)
    })
}

/// The rows of a menu in which some have rows of their own. Gives the id of the one that ran.
fn with_submenus(ui: &mut Ui, rows: &[MenuRow], entries: &[Entry<&'static str>]) -> Option<&'static str> {
    let mut ran = None;
    for (row, entry) in rows.iter().zip(entries) {
        if let MenuRow::Sub { id, words, rows, chosen } = row {
            let _ = Menu::submenu_row(ui, words.clone(), |ui, _| {
                let inner: Vec<Entry<usize>> = rows.iter().enumerate().map(|(nth, words)| Entry::new(nth, words.clone())).collect();
                if let Some(nth) = entry_rows(ui, &inner) {
                    chosen.set(Some(nth));
                    ran = Some(*id);
                }
            });
        } else if entry_rows(ui, std::slice::from_ref(entry)).is_some() {
            ran = entry.value().copied();
        }
    }
    ran
}

/// The menu of a right click on `on`.
pub fn context_menu(ui: &mut Ui, on: &Response, name: &str, rows: &[MenuRow]) -> Option<&'static str> {
    let entries: Vec<Entry<&'static str>> = rows.iter().map(|row| row.entry(ui.ctx())).collect();
    let menu = Menu::context(name.to_string(), on);
    in_window(ui, on.id.with("context menu"), |ui| picked(menu.pick(ui, &entries).picked, ui))
}

/// Which masters a button was pressed for that changes how a glyph is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// All that match.
    Every,
    /// The one in use: with Alt, or by the second row of its right click.
    Only,
}

/// A button that is only an icon.
#[derive(Clone, Copy, Debug)]
pub struct IconButton<'a> {
    icon: Icon,
    name: &'a str,
    key: &'a str,
    on: Option<bool>,
    off: bool,
    flies: bool,
    quiet: bool,
    words: &'a str,
    why: &'a str,
}

impl<'a> IconButton<'a> {
    pub fn new(icon: Icon, name: &'a str) -> IconButton<'a> {
        IconButton { icon, name, key: "", on: None, off: false, flies: false, quiet: false, words: "", why: "" }
    }

    /// Off for the reason `why`, which its tooltip gives; no reason leaves it as it is.
    #[must_use]
    pub fn off_for(self, why: Option<&'a str>) -> Self {
        why.map_or(self, |why| IconButton { off: true, why, ..self })
    }

    #[must_use]
    pub fn key(self, key: &'a str) -> Self {
        IconButton { key, ..self }
    }

    /// It is on or off, instead of doing something.
    #[must_use]
    pub fn on(self, on: bool) -> Self {
        IconButton { on: Some(on), ..self }
    }

    #[must_use]
    pub fn off(self, off: bool) -> Self {
        IconButton { off, ..self }
    }

    /// It opens a menu, which a small corner says.
    #[must_use]
    pub fn flies(self) -> Self {
        IconButton { flies: true, ..self }
    }

    /// The icon has the color of quiet words.
    #[must_use]
    pub fn quiet(self) -> Self {
        IconButton { quiet: true, ..self }
    }

    /// These words stand beside the icon, where there is room.
    #[must_use]
    pub fn words(self, words: &'a str) -> Self {
        IconButton { words, ..self }
    }

    /// How wide it is, `side` points high.
    pub fn width(&self, ui: &Ui, side: f32) -> f32 {
        if self.words.is_empty() {
            return side;
        }
        let words = lay(ui.painter(), self.words, bold(part::TEXT), Look::of(ui).text).size().x;
        (side + words + part::M).ceil()
    }

    /// Shows it in `rect`.
    pub fn show(self, ui: &mut Ui, rect: Rect) -> Response {
        let look = Look::of(ui);
        let id = ui.scope_id().with(("panel.icon", key(ui, self.name)));
        let lit = self.on == Some(true);
        let response = match self.on {
            Some(on) => press_on(ui, rect, id, self.name, !self.off, on),
            None => press(ui, rect, id, self.name, !self.off),
        };
        if lit || (!self.off && response.hovered()) {
            ui.painter().rect_filled(rect, look.radius_chip, faded(if lit { look.soft } else { look.hover }, self.off));
        }
        focus_ring(ui, &response, rect, look);
        let colour = match (lit, self.quiet) {
            (true, _) => look.hold,
            (_, true) => look.quiet,
            _ => look.icon,
        };
        let way = Way::of(rect);
        let mut sign = rect;
        if !self.words.is_empty() {
            sign.set_width(rect.height());
            let words = lay(ui.painter(), self.words, bold(part::TEXT), faded(if lit { look.hold } else { look.text }, self.off));
            let at = Rect::from_min_size(pos2(sign.right(), rect.center().y - words.size().y / 2.0), words.size());
            ui.painter().galley(way.rect(at).min, words, look.text);
        }
        icon::paint(ui.painter(), way.rect(sign), self.icon, size::icon(), faded(colour, self.off));
        if self.flies {
            let at = rect.max - vec2(3.0, 3.0);
            let corner = [at, at - vec2(part::XS, 0.0), at - vec2(0.0, part::XS)].map(|at| way.pos(at)).to_vec();
            ui.painter().add(Shape::convex_polygon(corner, faded(look.quiet, self.off), egui::Stroke::NONE));
        }
        if self.why.is_empty() {
            tip(ui, response, self.name, self.key)
        } else {
            tip(ui, response, &format!("{}: {}", self.name, self.why), self.key)
        }
    }

    /// Shows it in `rect` as the trash can of `thing`, which is what is selected in this part of the window: Delete and
    /// Backspace press it too while the part is the one used last and `thing` was picked in it ([`used::picks`]). Whether it
    /// was pressed.
    pub fn deletes(self, ui: &mut Ui, rect: Rect, thing: impl FnOnce() -> Thing) -> bool {
        let clicked = self.show(ui, rect).clicked();
        clicked || (!self.off && used::takes(ui, thing))
    }

    /// Shows it in `rect` as a button that changes how a glyph is built: pressed, it does so in every master, and with Alt in
    /// the one in use. A right click on it shows both; `only` is what the second row adds to its name, "in Regular Only".
    /// Without `only` there is one way.
    pub fn reach(self, ui: &mut Ui, rect: Rect, only: Option<&str>) -> Option<Reach> {
        let response = self.show(ui, rect);
        let clicked = response.clicked();
        let Some(only) = only else { return clicked.then_some(Reach::Every) };
        let rows = [
            MenuRow::new("every", self.name).off(self.off),
            MenuRow::new("only", Env::of(ui).words::<KitWords>().limited.fill(&[("what", self.name), ("only", only)])).off(self.off),
        ];
        match context_menu(ui, &response, self.name, &rows) {
            Some("only") => Some(Reach::Only),
            Some(_) => Some(Reach::Every),
            None if clicked && ui.input(|i| i.modifiers.alt) => Some(Reach::Only),
            None => clicked.then_some(Reach::Every),
        }
    }

    /// Shows it as the next thing of a row, `side` points wide and high.
    pub fn next(self, ui: &mut Ui, side: f32) -> Response {
        let rect = ui.allocate_space(vec2(side, side)).1;
        self.show(ui, rect)
    }
}

/// The room before the words of a [`Button::list`] with `lead` points for a picture.
fn before(lead: f32) -> f32 {
    part::INSET + if lead > 0.0 { lead + part::S } else { 0.0 }
}

/// A button with words.
#[derive(Clone, Copy, Debug)]
pub struct Button<'a> {
    words: &'a str,
    key: &'a str,
    icon: Option<Icon>,
    main: bool,
    off: bool,
    list: Option<f32>,
}

impl<'a> Button<'a> {
    pub fn new(words: &'a str) -> Button<'a> {
        Button { words, key: "", icon: None, main: false, off: false, list: None }
    }

    #[must_use]
    pub fn key(self, key: &'a str) -> Self {
        Button { key, ..self }
    }

    #[must_use]
    pub fn icon(self, icon: Icon) -> Self {
        Button { icon: Some(icon), ..self }
    }

    /// It opens a list and shows its value, as a [`super::List`] does: the words begin at the left, `lead` points further in for a
    /// picture of your own (0 for none), and a chevron stands at the right.
    #[must_use]
    pub fn list(self, lead: f32) -> Self {
        Button { list: Some(lead), ..self }
    }

    /// The one that does what the panel or dialog is for: it stands on the accent. One of them at most.
    #[must_use]
    pub fn main(self) -> Self {
        Button { main: true, ..self }
    }

    #[must_use]
    pub fn off(self, off: bool) -> Self {
        Button { off, ..self }
    }

    /// How wide it is with all its words.
    pub fn width(&self, ui: &Ui) -> f32 {
        if let Some(lead) = self.list {
            let words = lay(ui.painter(), self.words, font(part::TEXT), Look::of(ui).text).size().x;
            return (before(lead) + words + part::CHEVRON_ROOM).ceil();
        }
        let words = lay(ui.painter(), self.words, bold(part::TEXT), Look::of(ui).text).size().x;
        let icon = if self.icon.is_some() { size::icon() + part::S } else { 0.0 };
        (words + icon + 20.0).ceil()
    }

    pub fn show(self, ui: &mut Ui, rect: Rect) -> Response {
        let look = Look::of(ui);
        let response = press(ui, rect, ui.scope_id().with(("panel.button", key(ui, self.words))), self.words, !self.off);
        let hovered = !self.off && response.hovered();
        let (ground, edge, ink, sign) = if self.main {
            (look.hold, look.hold, look.on_hold, look.on_hold)
        } else {
            (if hovered { look.hover } else { look.paper }, look.edge, look.text, look.icon)
        };
        let edge = egui::Stroke::new(1.0, faded(edge, self.off));
        ui.painter().rect(rect, look.radius_chip, faded(ground, self.off), edge, egui::StrokeKind::Inside);
        focus_ring(ui, &response, rect, look);
        let icon = if self.icon.is_some() { size::icon() + part::S } else { 0.0 };
        let (way, ink) = (Way::of(rect), faded(ink, self.off));
        if let Some(lead) = self.list {
            let left = rect.left() + before(lead);
            let words = lay_in(ui.painter(), self.words, font(part::TEXT), ink, rect.right() - part::CHEVRON_ROOM - left);
            let cut = words.elided;
            ui.painter().galley(way.rect(Align2::LEFT_CENTER.anchor_size(pos2(left, rect.center().y), words.size())).min, words, ink);
            super::choose::chevron(ui, rect, faded(look.quiet, self.off));
            return if cut || !self.key.is_empty() { tip(ui, response, self.words, self.key) } else { response };
        }
        let words = lay_in(ui.painter(), self.words, bold(part::TEXT), ink, rect.width() - icon - 2.0 * part::S);
        let cut = words.elided;
        let left = rect.center().x - (words.size().x + icon) / 2.0;
        if let Some(icon) = self.icon {
            let at = Rect::from_center_size(pos2(left + size::icon() / 2.0, rect.center().y), vec2(size::icon(), size::icon()));
            icon::paint(ui.painter(), way.rect(at), icon, size::icon(), faded(sign, self.off));
        }
        let at = way.rect(Align2::LEFT_CENTER.anchor_size(pos2(left + icon, rect.center().y), words.size())).min;
        ui.painter().galley(at, words, ink);
        if cut || !self.key.is_empty() { tip(ui, response, self.words, self.key) } else { response }
    }
}

/// Buttons beside each other over the whole width, in as many rows as their words need. Gives the place of the one that was
/// pressed.
pub fn buttons(ui: &mut Ui, all: &[Button<'_>]) -> Option<usize> {
    let whole = ui.available_width();
    let mut rows: Vec<Vec<(usize, f32)>> = Vec::new();
    let mut used = f32::INFINITY;
    for (nth, button) in all.iter().enumerate() {
        let wide = button.width(ui).min(whole);
        if used + part::S + wide > whole {
            rows.push(Vec::new());
            used = -part::S;
        }
        used += part::S + wide;
        if let Some(row) = rows.last_mut() {
            row.push((nth, wide));
        }
    }
    let mut pressed = None;
    for row in rows {
        let rect = super::one(ui);
        let words: f32 = row.iter().map(|(_, wide)| wide).sum();
        let gaps = part::S * row.len().saturating_sub(1) as f32;
        let more = ((whole - words - gaps) / row.len().max(1) as f32).max(0.0);
        let (way, mut left) = (Way::of(rect), rect.left());
        for (nth, wide) in row {
            let at = Rect::from_min_size(pos2(left, rect.top()), vec2(wide + more, rect.height()));
            left = at.right() + part::S;
            if all.get(nth).is_some_and(|button| button.show(ui, way.rect(at)).clicked()) {
                pressed = Some(nth);
            }
        }
    }
    pressed
}
