//! What the pages of Release are made of: a column that scrolls, words over several lines, fields that say what they are
//! for, the one filled button.

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::text::TextField;
use egui::{Align2, Color32, FontId, Id, Rect, Response, ScrollArea, Ui, pos2, vec2};

use crate::places::inset;
use crate::places::kit::{self, Icon, icon, say};
use crate::places::tokens::{Look, bold, font, gap, size};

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

/// What a field shows.
pub struct Field<'a> {
    /// What the field is called in its place, for its id.
    pub key: &'a str,
    pub title: &'a str,
    /// What it is for, in plain words.
    pub about: &'a str,
    pub text: &'a str,
    pub placeholder: &'a str,
}

/// A field under its name and what it is for. Returns what was entered.
pub fn field(ui: &mut Ui, slot: Id, field: &Field<'_>) -> Option<String> {
    named(ui, field.title, field.about);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    kit::typed(ui, rect, slot.with(("release", field.key)), field.title, field.text, field.placeholder, false).entered
}

/// [`field`] for a text over several lines, entered by leaving it.
pub fn long_field(ui: &mut Ui, slot: Id, field: &Field<'_>, rows: usize) -> Option<String> {
    named(ui, field.title, field.about);
    let height = rows as f32 * 18.0 + gap::M;
    let rect = ui.allocate_space(vec2(ui.available_width(), height)).1;
    let id = slot.with(("release", field.key));
    kit::part(ui, rect, id, egui::Layout::left_to_right(egui::Align::Min), |ui| {
        let out = TextField::new(field.title.to_string(), Bind::given(field.text.to_string()))
            .placeholder(field.placeholder.to_string())
            .limit(LIMIT)
            .lines(rows)
            .id_salt(id)
            .sizing(Sizing::FillWidth)
            .show(ui);
        out.events.committed().filter(|t| *t != field.text).cloned()
    })
}

fn named(ui: &mut Ui, title: &str, about: &str) {
    let look = Look::of(ui);
    ui.add_space(gap::L);
    lines(ui, title, bold(size::TEXT), look.text);
    if !about.is_empty() {
        note(ui, about);
    }
    ui.add_space(gap::XS + 2.0);
}

/// A value the font gets by itself: its name, the value in gray, and where it comes from.
pub fn computed(ui: &mut Ui, name: &str, value: &str, from: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), 38.0)).1;
    let x = rect.left() + (rect.width() * 0.34).min(220.0);
    kit::lay_line(ui, pos2(rect.left(), rect.top() + 10.0), name, font(size::TEXT), look.text, x - rect.left() - gap::S);
    kit::lay_line(ui, pos2(x, rect.top() + 10.0), value, font(size::TEXT), look.quiet, rect.right() - x);
    kit::lay_line(ui, pos2(x, rect.top() + 26.0), from, font(size::CAPTION), look.quiet, rect.right() - x);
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
