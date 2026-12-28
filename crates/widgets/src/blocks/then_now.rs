//! Letters as they were, in black, over the same ones as they are now, in pale blue: what differs between two states.

use std::sync::Arc;

use egui::{Rect, Role, ScrollArea, Sense, WidgetInfo, pos2, vec2};
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::{Look, Ui, gap, size};

/// Where the letters stand in their cell, from its top.
const FOOT: f32 = 0.74;
/// The em against the height of a cell.
const EM: f64 = 0.78;

/// A letter of one state: its drawing and its width in font units.
pub type Drawing = (Arc<BezPath>, f64);

#[derive(Clone, Debug, Default)]
pub struct ThenNow {
    pub name: String,
    /// `None` when it wasn't there then.
    pub then: Option<Drawing>,
    /// `None` when it isn't there now.
    pub now: Option<Drawing>,
}

/// Cells across all the room there is; `em` is that of the font.
pub fn then_now(ui: &mut Ui, letters: &[ThenNow], em: f64) {
    let look = Look::of(ui);
    let columns = ((ui.available_width() / size::THEN_NOW).floor() as usize).max(1);
    let height = size::THEN_NOW;
    let rows = letters.len().div_ceil(columns);
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().id_salt("then and now").auto_shrink(false).show_rows(ui, height, rows, |ui, shown| {
        for row in shown {
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let wide = line.width() / columns as f32;
            for (column, letter) in letters.iter().skip(row.saturating_mul(columns)).take(columns).enumerate() {
                let cell = Rect::from_min_size(pos2(line.left() + column as f32 * wide, line.top()), vec2(wide, height));
                let width = letter.then.iter().chain(&letter.now).map(|drawing| drawing.1).fold(1.0, f64::max);
                // A wide letter is made smaller.
                let scale = (f64::from(height) * EM / em.max(1.0)).min(f64::from(wide - gap::S) / width) as f32;
                let at = pos2(cell.center().x - width as f32 * scale / 2.0, cell.top() + height * FOOT);
                let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                if let Some((path, _)) = &letter.now {
                    fill(&painter, path, at, scale, look.side);
                }
                if let Some((path, _)) = &letter.then {
                    fill(&painter, path, at, scale, look.ink);
                }
                let read = ui.interact(cell, ui.scope_id().with(("then", row, column)), Sense::hover());
                read.widget_info(|| WidgetInfo::labeled(Role::Image, true, letter.name.as_str()));
                read.on_hover_text(&letter.name);
            }
        }
    });
}
