//! The two rows of the bar, laid out from a table: columns with a field at the top and one below, in groups with a line
//! between them. To move a field, move its name in the table of its half.

use craft::ui::contract::{Bind, ShowContainer as _};
use craft::ui::popover::Popover;
use egui::{Align, Align2, FontId, Layout, Rect, Sense, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{icon_control, words_in};
use glyphcraft_kit::{Look, Ui, gap, icons, size};

/// Between two columns, between the rows, and between a sign and its field.
const GAP: f32 = gap::M;
const BETWEEN: f32 = gap::XS;
const NEAR: f32 = 5.0;
/// Both rows together, and the line between two groups.
const HEIGHT: f32 = 2.0 * size::CONTROL + BETWEEN;
const LINE: f32 = 50.0;

/// What stands in a column.
#[derive(Clone, Copy)]
pub enum Cells<F> {
    /// One in each row.
    Two(F, F),
    /// One as high as both rows.
    Tall(F),
}

/// A column: its width and what stands in it. A field takes the room its sign leaves.
#[derive(Clone, Copy)]
pub struct Column<F> {
    width: f32,
    cells: Cells<F>,
    /// In a wide window the column is wider.
    grows: bool,
}

impl<F: Copy> Column<F> {
    pub const fn two(width: f32, top: F, bottom: F) -> Column<F> {
        Column { width, cells: Cells::Two(top, bottom), grows: false }
    }

    pub const fn tall(width: f32, field: F) -> Column<F> {
        Column { width, cells: Cells::Tall(field), grows: false }
    }

    pub const fn grows(self) -> Column<F> {
        Column { grows: true, ..self }
    }

    fn wide(&self, extra: f32) -> f32 {
        if self.grows { self.width + extra } else { self.width }
    }
}

/// Columns that belong together.
pub type Group<F> = [Column<F>];

/// How the bar stands in this window.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fit {
    /// What a column that grows gets more.
    pub extra: f32,
}

/// Draws the groups, with a line between them. The last ones that don't fit are found behind a » at the end; `more` says
/// whether that is open.
pub fn show<F: Copy>(ui: &mut Ui, groups: &[&Group<F>], fit: Fit, more: &mut bool, mut draw: impl FnMut(&mut Ui, F)) {
    let room = ui.available_width();
    let mut end = 0.0;
    let ends: Vec<f32> = groups
        .iter()
        .map(|group| {
            let own: f32 = group.iter().map(|column| column.wide(fit.extra)).sum();
            end += own + GAP * group.len().saturating_sub(1) as f32 + if end > 0.0 { 2.0 * GAP + 1.0 } else { 0.0 };
            end
        })
        .collect();
    let all = ends.last().is_none_or(|end| *end <= room);
    let fits = if all { groups.len() } else { ends.iter().take_while(|end| **end + GAP + size::CONTROL <= room).count() };
    let (shown, hidden) = groups.split_at(fits.min(groups.len()));
    ui.spacing_mut().item_spacing.x = 0.0;
    row(ui, shown, 0, fit, &mut draw);
    if hidden.is_empty() {
        *more = false;
        return;
    }
    ui.add_space(GAP);
    let button = icon_control(ui, "chevrons-right", "More Fields", true);
    if button.clicked() {
        *more = !*more;
    }
    let _ = Popover::new("More Fields", Bind::bound(more)).opened_by(&button.response).show(ui, |ui, _| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            row(ui, hidden, shown.len(), fit, &mut draw);
        });
    });
}

/// `first` is the place of the first group in the table.
fn row<F: Copy>(ui: &mut Ui, groups: &[&Group<F>], first: usize, fit: Fit, draw: &mut impl FnMut(&mut Ui, F)) {
    for (place, group) in groups.iter().enumerate() {
        if place > 0 {
            line(ui);
        }
        for (at, column) in group.iter().enumerate() {
            let salt = (first.saturating_add(place), at);
            if at > 0 {
                ui.add_space(GAP);
            }
            let one = vec2(column.wide(fit.extra), size::CONTROL);
            let (rect, _) = ui.allocate_exact_size(vec2(one.x, HEIGHT), Sense::hover());
            match column.cells {
                Cells::Two(top, bottom) => {
                    cell(ui, Rect::from_min_size(rect.min, one), (salt, 0), top, draw);
                    cell(ui, Rect::from_min_size(pos2(rect.left(), rect.bottom() - one.y), one), (salt, 1), bottom, draw);
                }
                Cells::Tall(field) => cell(ui, rect, (salt, 0), field, draw),
            }
        }
    }
}

/// `salt` tells two fields with the same words apart.
fn cell<F>(ui: &mut Ui, rect: Rect, salt: ((usize, usize), u8), field: F, draw: &mut impl FnMut(&mut Ui, F)) {
    let mut cell = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    cell.spacing_mut().item_spacing.x = 0.0;
    draw(&mut cell, field);
}

/// The line between two groups.
pub fn line(ui: &mut Ui) {
    ui.add_space(GAP);
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, LINE), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Look::of(ui).rule());
    ui.add_space(GAP);
}

/// The room of a sign before a field; `tip` names the field.
fn before(ui: &mut Ui, width: f32, tip: &str) -> Rect {
    let (rect, response) = ui.allocate_exact_size(vec2(width, size::CONTROL), Sense::hover());
    response.on_hover_text(tip);
    ui.add_space(NEAR);
    rect
}

/// An icon before a field.
pub fn sign(ui: &mut Ui, icon: &str, tip: &str) {
    let rect = before(ui, size::ICON, tip);
    icons::paint(ui.painter(), rect.center(), icon, size::ICON, Look::of(ui).icon);
}

/// A letter before a field, where no icon says it.
pub fn letter(ui: &mut Ui, words: &str, tip: &str) {
    let short = words.chars().count() < 2;
    let rect = before(ui, if short { size::WORDS } else { size::ICON }, tip);
    let font = FontId::proportional(if short { size::WORDS } else { size::SMALL });
    words_in(ui, rect.expand2(vec2(3.0, 0.0)), words, font, Look::of(ui).text, Align2::CENTER_CENTER);
}
