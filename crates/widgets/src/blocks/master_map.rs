//! All masters as small letters where they stand: columns for one axis, rows for another. A click goes to a master.

use egui::{Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::{Look, gap, size};

const CELL: egui::Vec2 = egui::vec2(46.0, 36.0);
/// The narrowest a column gets.
const LEAST: f32 = 24.0;
const PADDING: f32 = 5.0;

pub struct MapCell<'a> {
    /// From the left.
    pub column: usize,
    /// From the top.
    pub row: usize,
    pub name: &'a str,
    pub chosen: bool,
}

/// `letter` draws the letter of a cell, by its place in `cells`; gives the place of the clicked one.
pub fn master_map(
    ui: &mut Ui,
    widest: f32,
    columns: usize,
    rows: usize,
    cells: &[MapCell<'_>],
    letter: &dyn Fn(&Ui, usize, Rect, bool),
) -> Option<usize> {
    if columns == 0 || rows == 0 {
        return None;
    }
    let width = CELL.x.min((widest - 2.0 * PADDING) / columns as f32).max(LEAST);
    let size_of_all = vec2(width * columns as f32, CELL.y * rows as f32) + vec2(2.0 * PADDING, 2.0 * PADDING);
    let (whole, _) = ui.allocate_exact_size(size_of_all, Sense::hover());
    let look = Look::of(ui);
    ui.painter().rect(whole, size::RADIUS_MENU, look.paper, look.rule(), egui::StrokeKind::Inside);
    let mut taken = None;
    for (at, cell) in cells.iter().enumerate() {
        let from = whole.min + vec2(PADDING + cell.column as f32 * width, PADDING + cell.row as f32 * CELL.y);
        let place = Rect::from_min_size(from, vec2(width, CELL.y));
        let response = ui.interact(place, ui.scope_id().with(("map", at)), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, cell.chosen, cell.name));
        if cell.chosen {
            ui.painter().rect_filled(place, size::RADIUS, look.chosen);
        } else if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(place, size::RADIUS, look.hover);
        }
        let inside = Rect::from_center_size(pos2(place.center().x, place.center().y), vec2(width - gap::xs(), CELL.y - gap::xs()));
        letter(ui, at, inside, cell.chosen);
        if response.on_hover_text(cell.name).clicked() {
            taken = Some(at);
        }
    }
    taken
}
