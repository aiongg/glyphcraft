//! What the pages of Release and Font Info are made of: a column that scrolls, words over several lines, fields with what
//! was refused of them, the one filled button.

use std::collections::VecDeque;

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::text::TextField;
use egui::{Align, Align2, Color32, FontId, Id, Rect, Response, ScrollArea, Ui, pos2, vec2};
use serde_json::Value;

use crate::app::plain_text;
use crate::places::kit::{self, Icon, icon, say};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// The widest a page gets, so that its lines stay readable.
pub const WIDTH: f32 = 720.0;
/// The size of a page's title.
const HEAD: f32 = 18.0;
/// Most characters a field over several lines takes.
const LIMIT: usize = 20_000;

/// A page: its title, and `add` below it in a column that scrolls.
pub fn page(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    let room = ui.max_rect();
    kit::part(ui, room, ("release.page", title), egui::Layout::top_down(egui::Align::Min), |ui| {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.add_space(gap::XL);
            inset(ui, gap::XL, |ui| {
                ui.set_max_width(ui.available_width().min(WIDTH));
                lines(ui, title, bold(HEAD), Look::of(ui).text);
                add(ui);
            });
            ui.add_space(2.0 * gap::XL);
        });
    });
}

/// Words over as many lines as they need.
pub fn lines(ui: &mut Ui, words: &str, face: FontId, colour: Color32) -> Rect {
    let galley = ui.painter().layout(words.to_string(), face, colour, ui.available_width());
    let rect = ui.allocate_space(galley.size()).1;
    ui.painter().galley(rect.min, galley, colour);
    rect
}

/// Quiet words over as many lines as they need.
pub fn note(ui: &mut Ui, words: &str) {
    let look = Look::of(ui);
    lines(ui, words, font(size::SMALL), look.quiet);
}

/// [`lines`] that answer something one did: a screen reader reads them, and a request finds them. `id` tells them apart.
pub fn told(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, words: &str, face: FontId, colour: Color32) {
    let rect = lines(ui, words, face, colour);
    let response = ui.interact(rect, ui.scope_id().with(("told", id)), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words));
}

/// [`head`] over an answer, as [`told`].
pub fn told_head(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, words: &str) {
    ui.add_space(gap::XL);
    told(ui, id, words, bold(size::TITLE), Look::of(ui).text);
    ui.add_space(gap::XS);
}

/// The title of a part of a page.
pub fn head(ui: &mut Ui, words: &str) {
    ui.add_space(gap::XL);
    lines(ui, words, bold(size::TITLE), Look::of(ui).text);
    ui.add_space(gap::XS);
}

/// The button of a page that is filled with the accent.
pub fn main_button(ui: &mut Ui, words: &str, enabled: bool) -> Response {
    let look = Look::of(ui);
    let galley = kit::lay(ui.painter(), words, bold(size::TEXT), look.on_hold);
    let rect = ui.allocate_space(vec2(galley.size().x + 2.0 * gap::L, size::control() + gap::XS)).1;
    let response = kit::press(ui, rect, ui.scope_id().with(("main", words)), words, enabled);
    ui.painter().rect_filled(rect, look.radius, if enabled { look.hold } else { look.track });
    kit::controls::focus_ring(ui, &response, rect, look);
    ui.painter().galley(Align2::CENTER_CENTER.anchor_size(rect.center(), galley.size()).min, galley, look.on_hold);
    response
}

/// Controls beside each other.
pub fn beside(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control() + gap::XS)).1;
    kit::part(ui, rect, name, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap::S;
        add(ui);
    });
}

/// The room of a field's name at its left, and the width from which a page has it.
const NAME: f32 = 150.0;
const BESIDE_FROM: f32 = 400.0;
/// How long the field one was led to stays marked, in seconds.
const LIT: f64 = 1.6;

/// What a page's fields remember: the one to go to, and what was refused. A page runs its commands through
/// [`Fields::run`], and its place hands the answers with the tag [`FIELD`] to [`Fields::answer`].
#[derive(Default)]
pub struct Fields {
    seek: Option<String>,
    lit: Option<(String, f64)>,
    /// The fields whose commands are on their way, in the order they were given.
    asked: VecDeque<String>,
    /// The field that was refused last, and why.
    fault: Option<(String, String)>,
}

/// What the commands of fields are called ([`crate::places::Place::answer`]).
pub const FIELD: &str = "field";

impl Fields {
    /// Runs a command for the field `key`, as one undo step. A refusal shows at the field.
    pub fn run(&mut self, cx: &mut PlaceCx<'_>, key: &str, command: &str, params: Value) {
        self.fault = None;
        self.asked.push_back(key.to_string());
        cx.ask(FIELD, command, params);
    }

    /// What was typed into the field `key` cannot be taken, for the reason `why`.
    pub fn refuse(&mut self, key: &str, why: &str) {
        self.fault = Some((key.to_string(), why.to_string()));
    }

    /// The answer to the oldest command under way.
    pub fn answer(&mut self, out: &Result<Value, String>) {
        let key = self.asked.pop_front();
        if let (Some(key), Err(why)) = (key, out) {
            self.fault = Some((key, plain_text::message(why).to_string()));
        }
    }

    /// Scrolls to the field `key` in the next pass that shows it. One for text takes the keyboard.
    pub fn seek(&mut self, key: &str) {
        self.seek = Some(key.to_string());
    }

    /// Whether the way leads to a field that no pass has shown yet.
    pub fn seeks(&self) -> bool {
        self.seek.is_some()
    }

    /// Call it with the place `rect` of the field `key`, before the field is drawn. `true` while the field is to take the
    /// keyboard: call [`Fields::found`] once it has it, or at once for one that takes none.
    pub fn reach(&mut self, ui: &Ui, key: &str, rect: Rect) -> bool {
        let now = ui.input(|i| i.time);
        let sought = self.seek.as_deref() == Some(key);
        if sought {
            ui.scroll_to_rect_animation(rect, Some(Align::Center), egui::style::ScrollAnimation::none());
            self.lit = Some((key.to_string(), now + LIT));
            ui.ctx().request_repaint();
        }
        if let Some((_, until)) = self.lit.as_ref().filter(|(lit, until)| lit == key && *until > now) {
            ui.painter().rect_filled(rect.expand(gap::XS), Look::of(ui).radius, Look::of(ui).soft);
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.02)));
        }
        sought
    }

    pub fn found(&mut self) {
        self.seek = None;
    }

    /// Writes under the field `key` why it was refused.
    pub fn fault(&self, ui: &mut Ui, key: &str) {
        if let Some((_, why)) = self.fault.as_ref().filter(|(of, _)| of == key) {
            ui.add_space(gap::XS);
            let look = Look::of(ui);
            lines(ui, why, font(size::SMALL), look.warn);
        }
    }
}

/// What a field shows.
pub struct Field<'a> {
    /// What the field is called in its place, for its id and for [`Fields::seek`].
    pub key: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    pub placeholder: &'a str,
}

/// The id of the field `key` in the place of `cx`: Release and Font Info can show the same page at once.
fn id_of(cx: &PlaceCx<'_>, key: &str) -> Id {
    cx.slot.with((cx.place, "field", key))
}

/// The room of a control `high` points high with its name `title` at its left, or over it on a narrow page.
pub fn named(ui: &mut Ui, title: &str, high: f32) -> Rect {
    let look = Look::of(ui);
    ui.add_space(gap::S);
    if ui.available_width() < BESIDE_FROM {
        lines(ui, title, font(size::TEXT), look.text);
        ui.add_space(gap::XS);
        return ui.allocate_space(vec2(ui.available_width(), high)).1;
    }
    let rect = ui.allocate_space(vec2(ui.available_width(), high)).1;
    let line = size::control().min(high) / 2.0;
    kit::lay_line(ui, pos2(rect.left(), rect.top() + line), title, font(size::TEXT), look.text, NAME - gap::S);
    Rect::from_min_max(pos2(rect.left() + NAME, rect.top()), rect.max)
}

/// A field with its name. Returns what was entered.
pub fn field(ui: &mut Ui, cx: &PlaceCx<'_>, fields: &mut Fields, field: &Field<'_>) -> Option<String> {
    entry(ui, cx, fields, field, false)
}

/// [`field`] for a number, which Up and Down move.
pub fn number_field(ui: &mut Ui, cx: &PlaceCx<'_>, fields: &mut Fields, field: &Field<'_>) -> Option<String> {
    entry(ui, cx, fields, field, true)
}

fn entry(ui: &mut Ui, cx: &PlaceCx<'_>, fields: &mut Fields, field: &Field<'_>, number: bool) -> Option<String> {
    let rect = named(ui, field.title, size::control());
    let take = fields.reach(ui, field.key, rect);
    let show = if number { kit::typed_number } else { kit::typed };
    let typed = show(ui, rect, id_of(cx, field.key), field.title, field.text, field.placeholder, take);
    if take && typed.has_focus {
        fields.found();
    }
    fields.fault(ui, field.key);
    typed.entered
}

/// [`field`] for a text over several lines, entered by leaving it.
pub fn long_field(ui: &mut Ui, cx: &PlaceCx<'_>, fields: &mut Fields, field: &Field<'_>, rows: usize) -> Option<String> {
    let rect = named(ui, field.title, rows as f32 * 18.0 + gap::M);
    if fields.reach(ui, field.key, rect) {
        fields.found();
    }
    let id = id_of(cx, field.key);
    let entered = kit::part(ui, rect, id, egui::Layout::left_to_right(egui::Align::Min), |ui| {
        let out = TextField::new(field.title.to_string(), Bind::given(field.text.to_string()))
            .placeholder(field.placeholder.to_string())
            .limit(LIMIT)
            .lines(rows)
            .id_salt(id)
            .sizing(Sizing::FillWidth)
            .show(ui);
        out.events.committed().filter(|t| *t != field.text).cloned()
    });
    fields.fault(ui, field.key);
    entered
}

/// A choice with its name, called `key` as a field is. Returns the one that was picked.
pub fn choice<T: craft::behavior::Value>(
    ui: &mut Ui,
    fields: &mut Fields,
    (key, title): (&str, &str),
    now: &T,
    choices: &[craft::ui::contract::Entry<T>],
) -> Option<T> {
    let rect = named(ui, title, size::control());
    if fields.reach(ui, key, rect) {
        fields.found();
    }
    let picked = kit::part(ui, rect, ("choice", key), egui::Layout::left_to_right(Align::Center), |ui| {
        kit::pick(ui, title, now, choices, rect.width().min(240.0))
    });
    fields.fault(ui, key);
    picked
}

/// A name in a file: what it is called and the name itself, which one presses to set it by hand.
pub fn computed(ui: &mut Ui, name: &str, value: &str) -> Response {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(28.0))).1;
    let response = kit::press(ui, rect, ui.scope_id().with(("computed", name)), &format!("{name}: {value}"), true);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    kit::controls::focus_ring(ui, &response, rect, look);
    let x = rect.left() + (rect.width() * 0.34).min(NAME);
    kit::lay_line(ui, pos2(rect.left(), rect.center().y), name, font(size::SMALL), look.quiet, x - rect.left() - gap::S);
    kit::lay_line(ui, pos2(x, rect.center().y), value, font(size::TEXT), look.text, rect.right() - x);
    response
}

/// How a part of the release stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stand {
    /// Nothing is left to do.
    Done,
    /// Something is open.
    Open,
    /// Nobody looked yet.
    #[default]
    Unknown,
}

/// The mark of a stand, [`size::icon`] wide, around `at`.
pub fn mark(ui: &Ui, at: egui::Pos2, stand: Stand) {
    let look = Look::of(ui);
    match stand {
        Stand::Done => {
            let rect = Rect::from_center_size(at, egui::Vec2::splat(size::icon()));
            icon::paint(ui.painter(), rect, Icon::Check, size::icon(), look.marks[2]);
        }
        Stand::Open => {
            ui.painter().circle_filled(at, 4.5, look.marks[0]);
        }
        Stand::Unknown => {
            ui.painter().circle_stroke(at, 4.0, egui::Stroke::new(1.2, look.dot));
        }
    }
}

/// A part of the release in the list at the left: its name, how it stands, and what is open in words.
pub fn part_row(ui: &mut Ui, name: &str, state: &str, stand: Stand, on: bool) -> Response {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), 48.0)).1;
    let response = kit::press_on(ui, rect, ui.scope_id().with(("part", name)), &format!("{name}: {state}"), true, on);
    if on || response.hovered() {
        ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
    }
    kit::controls::focus_ring(ui, &response, rect, look);
    mark(ui, pos2(rect.left() + 18.0, rect.center().y), stand);
    let x = rect.left() + 38.0;
    let width = rect.right() - x - gap::S;
    kit::lay_line(ui, pos2(x, rect.center().y - 9.0), name, bold(size::TEXT), if on { look.hold } else { look.text }, width);
    kit::lay_line(ui, pos2(x, rect.center().y + 9.0), state, font(size::SMALL), look.quiet, width);
    response
}

/// How far something is: a bar over the width that is left.
pub fn bar(ui: &mut Ui, name: &str, part: f32) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), 6.0)).1;
    let response = ui.interact(rect, ui.scope_id().with(("bar", name)), egui::Sense::hover());
    let percent = f64::from((part * 100.0).round());
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, name);
        info.value = Some(percent);
        info
    });
    ui.painter().rect_filled(rect, 3.0, look.track);
    let filled = Rect::from_min_size(rect.min, vec2(rect.width() * part.clamp(0.0, 1.0), rect.height()));
    ui.painter().rect_filled(filled, 3.0, look.hold);
}

/// Words on the line of a row, with quiet words at its end.
pub fn line(ui: &mut Ui, words: &str, end: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
    let end = say(ui, rect.right_center(), Align2::RIGHT_CENTER, end, font(size::SMALL), look.quiet);
    kit::lay_line(ui, rect.left_center(), words, font(size::TEXT), look.text, end.left() - rect.left() - gap::S);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::Fields;

    /// Commands answer in the order they were given, and a refusal stays with its field.
    #[test]
    fn a_refusal_stays_at_its_field() {
        let mut fields = Fields::default();
        fields.asked.extend(["date".to_string(), "vendorID".to_string()]);
        fields.answer(&Err("font.info.set: no date".to_string()));
        fields.answer(&Ok(json!({})));
        assert_eq!(fields.fault, Some(("date".to_string(), "no date".to_string())));
        fields.answer(&Err("nobody asked".to_string()));
        assert_eq!(fields.fault.map(|(key, _)| key).as_deref(), Some("date"));
    }
}
