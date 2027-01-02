//! Rows of a form that are dragged to another place by a grip at their start.

use egui::{CursorIcon, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::{Look, icons, size, way};

/// The room of a grip.
pub const GRIP: f32 = 14.0;

/// The rows of one list while it is drawn. Make it where the rows are drawn, call [`Grips::row`] in each, [`Grips::end`] at
/// the end.
#[derive(Default)]
pub struct Grips {
    rows: Vec<Rect>,
    from: Option<usize>,
    dropped: bool,
}

impl Grips {
    /// Draws the grip of the next row.
    pub fn row(&mut self, ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug) {
        let (left, width) = (way::next(ui).x, ui.available_width());
        let (rect, _) = ui.allocate_exact_size(vec2(GRIP, size::control()), Sense::hover());
        let response = ui.interact(rect, ui.scope_id().with((id, "grip")), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
        let look = Look::of(ui);
        icons::paint(ui.painter(), rect.center(), "grip", GRIP, if response.hovered() { look.text } else { look.quiet });
        let at = self.rows.len();
        self.rows.push(Rect::from_min_size(pos2(left, rect.top()), vec2(width, rect.height())));
        if response.dragged() || response.drag_stopped() {
            self.from = Some(at);
            self.dropped = response.drag_stopped();
        }
    }

    /// Where a dropped row goes: the row that is moved, and the one it goes to stand before.
    pub fn end(self, ui: &Ui) -> Option<(usize, usize)> {
        let from = self.from?;
        if row_drag_given_up(ui) {
            return None;
        }
        let pointer = ui.input(|input| input.pointer.latest_pos())?;
        let to = self.rows.iter().filter(|row| row.center().y < pointer.y).count();
        if to == from || to == from.saturating_add(1) {
            return None;
        }
        if self.dropped {
            return Some((from, to));
        }
        let y = self.rows.get(to).map_or_else(|| self.rows.last().map_or(0.0, |row| row.bottom()), |row| row.top());
        ui.painter().hline(self.rows.first()?.x_range(), y, egui::Stroke::new(2.0, Look::of(ui).hold));
        None
    }
}
