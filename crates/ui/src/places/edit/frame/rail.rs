//! The rail: the buttons of the tools, in as many columns as its width holds. The sizes are those of the family's dense
//! rail, so they follow the size of the interface.

use craft::ui::docking::{DockGrid, DockSizes};
use craft::ui::rails::RailDensity;
use craft::ui::runtime::env::Env;
use egui::{Pos2, Rect, ScrollArea, Sense, Ui, Vec2, pos2, vec2};

use super::super::Edit;
use super::super::tool::{Button, TOOLS};
use crate::places::PlaceCx;
use crate::places::kit::controls::{focus_ring, shortcut};
use crate::places::kit::{self, icon};
use crate::places::tokens::{Look, gap};

/// A gap stands before these: after the tools that draw, and before the one that only looks.
const PARTS: &[&str] = &["text", "hand"];
const PART: f32 = gap::S;

fn buttons() -> impl Iterator<Item = &'static Button> {
    TOOLS.iter().flat_map(|tool| tool.buttons)
}

/// The grid the dock sizes the rail's column by.
pub fn grid() -> DockGrid {
    DockGrid::rail(buttons().count()).density(RailDensity::Dense)
}

/// Where the buttons stand, from the rail's corner, and how high they are together.
struct Laid {
    side: f32,
    at: Vec<(&'static Button, Vec2)>,
    height: f32,
}

fn lay(ui: &Ui, width: f32) -> Laid {
    let grid = grid().resolved(&DockSizes::of_scope(ui));
    let columns = grid.steps_within(width);
    let side = RailDensity::Dense.button(&Env::of(ui).tokens);
    let pitch = (grid.width(2) - grid.width(1)).max(side);
    lay_in(width, usize::from(columns), side, pitch)
}

fn lay_in(width: f32, columns: usize, side: f32, pitch: f32) -> Laid {
    let columns = columns.max(1);
    let used = pitch * (columns - 1) as f32 + side;
    let left = ((width - used) / 2.0).max(0.0).round();
    let (mut at, mut column, mut top) = (Vec::new(), 0, gap::XS);
    for button in buttons() {
        let part = PARTS.contains(&button.id) && !at.is_empty();
        if column == columns || (part && column > 0) {
            column = 0;
            top += pitch;
        }
        if part {
            top += PART;
        }
        at.push((button, vec2(left + pitch * column as f32, top)));
        column += 1;
    }
    Laid { side, at, height: top + side + gap::XS }
}

/// How high the rail is at `width`.
pub fn height(ui: &Ui, width: f32) -> f32 {
    lay(ui, width).height
}

pub fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let look = Look::of(ui);
    let laid = lay(ui, ui.available_width());
    let icons = Env::of(ui).tokens.size.icon.lg;
    let mut chosen = None;
    kit::bare_scroll(ui);
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let room = ui.allocate_exact_size(vec2(ui.available_width(), laid.height), Sense::hover()).0;
        for (button, at) in &laid.at {
            let corner: Pos2 = pos2(room.left() + at.x, room.top() + at.y);
            let rect = Rect::from_min_size(corner, Vec2::splat(laid.side));
            let name = (button.name)(ui);
            let on = button.id == edit.button;
            let response = kit::press_on(ui, rect, cx.slot.with(("rail", button.id)), &name, true, on);
            if on || response.hovered() {
                ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
            }
            focus_ring(ui, &response, rect, look);
            icon::paint(ui.painter(), rect, button.icon, icons, if on { look.hold } else { look.icon });
            let key = shortcut(ui.ctx(), button.key.name());
            if response.on_hover_text(format!("{name}  {key}")).clicked() {
                chosen = Some(button.id);
            }
        }
    });
    if let Some(button) = chosen {
        edit.choose(button, cx);
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// Every button stands once, inside the rail, on no other one, and two columns are lower than one.
    #[test]
    fn the_buttons_stand_apart_in_one_column_and_in_two() {
        let mut heights = Vec::new();
        for columns in [1, 2, 3] {
            let width = 30.0 * columns as f32 + 8.0;
            let laid = lay_in(width, columns, 28.0, 30.0);
            assert_eq!(laid.at.len(), buttons().count());
            let rects: Vec<Rect> = laid.at.iter().map(|(_, at)| Rect::from_min_size(at.to_pos2(), Vec2::splat(laid.side))).collect();
            for (i, a) in rects.iter().enumerate() {
                assert!(a.left() >= 0.0 && a.right() <= width && a.bottom() <= laid.height, "{a:?} in {width}");
                assert!(rects.iter().skip(i + 1).all(|b| !a.shrink(0.5).intersects(b.shrink(0.5))));
            }
            heights.push(laid.height);
        }
        assert!(heights.windows(2).all(|h| h[1] < h[0]), "{heights:?}");
    }
}
