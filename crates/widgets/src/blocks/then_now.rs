//! Letters as they were, in black, over the same ones as they are now, in pale blue: what differs between two states.
//! Where the sidebearings differ, lines stand at both sides of the letter, in the colors of the two states.

use std::sync::Arc;

use egui::{Align2, FontId, Rect, Role, ScrollArea, Sense, Stroke, WidgetInfo, pos2, vec2};
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::{Look, Ui, Way, gap, size};
use kurbo::Shape as _;

use super::OneSize;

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

impl ThenNow {
    /// The size in which all of `letters` are seen whole; `em` is that of the font.
    pub fn size_of(letters: &[ThenNow], em: f64) -> OneSize {
        let drawings = letters.iter().flat_map(|letter| letter.then.iter().chain(&letter.now));
        OneSize::of(drawings.map(|(path, width)| (path.as_ref(), *width)), em)
    }
}

/// Cells across all the room there is, with the letters in the size [`ThenNow::size_of`] gives.
pub fn then_now(ui: &mut Ui, letters: &[ThenNow], one: OneSize) {
    let look = Look::of(ui);
    let columns = ((ui.available_width() / size::THEN_NOW).floor() as usize).max(1);
    // Under the letter a line for its two widths.
    let room = size::THEN_NOW;
    let height = room + size::SMALL + gap::xs();
    let rows = letters.len().div_ceil(columns);
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().id_salt("then and now").auto_shrink(false).show_rows(ui, height, rows, |ui, shown| {
        for row in shown {
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let wide = line.width() / columns as f32;
            let (scale, foot) = one.stand(wide - gap::s(), room);
            for (column, letter) in letters.iter().skip(row.saturating_mul(columns)).take(columns).enumerate() {
                let cell = Way::of(line).rect(Rect::from_min_size(pos2(line.left() + column as f32 * wide, line.top()), vec2(wide, height)));
                let width = letter.then.iter().chain(&letter.now).map(|drawing| drawing.1).fold(1.0, f64::max);
                let at = pos2(cell.center().x - width as f32 * scale / 2.0, cell.top() + foot);
                let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                // A letter that is cut leaves the line for the widths free.
                let picture = painter.with_clip_rect(painter.clip_rect().intersect(cell.with_max_y(cell.top() + room)));
                if let Some((path, _)) = &letter.now {
                    fill(&picture, path, at, scale, look.side);
                }
                if let Some((path, _)) = &letter.then {
                    fill(&picture, path, at, scale, look.ink);
                }
                if let (Some((was, then)), Some((is, now))) = (&letter.then, &letter.now) {
                    // Where the drawing starts says the left sidebearing, the width the right one.
                    let moved = (was.bounding_box().x0 - is.bounding_box().x0).abs() > 0.5;
                    let resized = (then - now).abs() > 0.5;
                    if moved || resized {
                        let line = |x: f64, color| {
                            let x = at.x + x as f32 * scale;
                            painter.vline(x, cell.top() + gap::s()..=cell.top() + room - gap::xs(), Stroke::new(1.0, color));
                        };
                        line(0.0, look.quiet);
                        line(*now, look.hand);
                        line(*then, look.text);
                    }
                    if resized {
                        let words = format!("{} → {}", number(*then), number(*now));
                        let foot = pos2(cell.center().x, cell.bottom() - gap::xs());
                        painter.text(foot, Align2::CENTER_BOTTOM, words, FontId::proportional(size::SMALL), look.text);
                    }
                }
                let read = ui.interact(cell, ui.scope_id().with(("then", row, column)), Sense::hover());
                read.widget_info(|| WidgetInfo::labeled(Role::Image, true, letter.name.as_str()));
                read.on_hover_text(&letter.name);
            }
        }
    });
}

fn number(value: f64) -> String {
    crate::fields::trimmed(value, 0).replace('-', "−")
}
