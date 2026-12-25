//! The rail: the buttons of the tools, in as many columns as its width holds. Related tools share a button, which shows the
//! one that was on last; a right click or a long press opens the others. The sizes are those of the family's dense rail,
//! so they follow the size of the interface.

use craft::behavior::overlay::Side;
use craft::ui::contract::{Entry, Props as _, ShowContainer as _, Trigger};
use craft::ui::docking::{DockGrid, DockSizes};
use craft::ui::menu::{Menu, MenuRow, menu_rows};
use craft::ui::rails::RailDensity;
use craft::ui::runtime::env::{Env, Label};
use egui::{Pos2, Rect, Response, ScrollArea, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

use super::super::Edit;
use super::super::tool::{self, Button};
use crate::places::PlaceCx;
use crate::places::kit::controls::{focus_ring, shortcut};
use crate::places::kit::{self, Way, icon};
use crate::places::tokens::{Look, gap};

/// A button of the rail and the tools it stands for.
pub struct Slot {
    pub tools: &'static [&'static str],
    /// A line stands before it: after the tools that draw, and before those that only look.
    part: bool,
}

const fn slot(tools: &'static [&'static str]) -> Slot {
    Slot { tools, part: false }
}

/// The buttons from the top. Every tool stands in one of them.
pub const SLOTS: &[Slot] = &[
    slot(&["select", "lasso"]),
    slot(&["convert"]),
    slot(&["pen", "rapid", "spiro"]),
    slot(&["pencil", "thickness", "pixel"]),
    slot(&["shapes", "oval"]),
    slot(&["knife"]),
    slot(&["eraser"]),
    slot(&["rotate", "scale"]),
    slot(&["measure"]),
    slot(&["note"]),
    slot(&["hint"]),
    slot(&["interpolate"]),
    Slot { tools: &["text"], part: true },
    slot(&["space"]),
    slot(&["kern"]),
    Slot { tools: &["hand"], part: true },
    slot(&["zoom"]),
];
/// The room of the line between two groups.
const PART: f32 = 9.0;
/// The sign of a button that stands for several tools.
const CORNER: f32 = 4.0;

/// The button that stands for the tool `id`.
pub fn slot_of(id: &str) -> Option<&'static Slot> {
    SLOTS.iter().find(|slot| slot.has(id))
}

impl Slot {
    pub fn has(&self, id: &str) -> bool {
        self.tools.contains(&id)
    }

    /// The tool the button shows and takes: the one that is on or was on last.
    pub fn face(&self, edit: &Edit) -> Option<&'static Button> {
        let last = edit.faces.iter().copied().find(|id| self.has(id)).or(self.tools.first().copied());
        let id = Some(edit.button).filter(|id| self.has(id)).or(last)?;
        tool::button(id).map(|(_, button)| button)
    }

    /// The tool that was chosen with the slot's button or in the menu that hangs from it on `side`.
    pub fn pressed(&self, ui: &mut Ui, edit: &Edit, button: &Response, side: Side) -> Option<&'static str> {
        let face = self.face(edit)?;
        if self.tools.len() > 1 {
            let corner = button.rect.right_bottom() - Vec2::splat(2.0);
            let way = Way::of(button.rect);
            let points = [corner, corner - vec2(CORNER, 0.0), corner - vec2(0.0, CORNER)].map(|at| way.pos(at)).to_vec();
            ui.painter().add(Shape::convex_polygon(points, Look::of(ui).quiet, Stroke::NONE));
            let tools = self.tools.iter().filter_map(|id| tool::button(id));
            let rows: Vec<MenuRow<&'static str>> = tools
                .map(|(_, tool)| {
                    let entry = Entry::new(tool.id, (tool.name)(ui)).icon(tool.icon.spec()).checked(tool.id == edit.button);
                    MenuRow::Shortcut(entry, Label::from(shortcut(ui.ctx(), &tool.keys())))
                })
                .collect();
            let menu = Menu::new((face.name)(ui))
                .id_salt(("edit.slot", self.tools.first()))
                .side(side)
                .opened_by(button, Trigger::Hold)
                .opened_by(button, Trigger::Context)
                .show(ui, |ui, _| menu_rows(ui, &rows));
            // The body runs only while the menu is open; a release on the button then ends the press that opened it.
            if menu.inner.is_some() {
                return menu.inner.flatten();
            }
        }
        button.clicked().then_some(face.id)
    }
}

/// The grid the dock sizes the rail's column by.
pub fn grid() -> DockGrid {
    DockGrid::rail(SLOTS.len()).density(RailDensity::Dense)
}

/// Where the buttons stand, from the rail's corner, and how high they are together.
struct Laid {
    side: f32,
    at: Vec<(&'static Slot, Vec2)>,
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
    for slot in SLOTS {
        let part = slot.part && !at.is_empty();
        if column == columns || (part && column > 0) {
            column = 0;
            top += pitch;
        }
        if part {
            top += PART;
        }
        at.push((slot, vec2(left + pitch * column as f32, top)));
        column += 1;
    }
    Laid { side, at, height: top + side + gap::XS }
}

/// How high the rail is at `width`.
pub fn height(ui: &Ui, width: f32) -> f32 {
    lay(ui, width).height
}

pub fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let look = &Look::of(ui);
    let laid = lay(ui, ui.available_width());
    let icons = Env::of(ui).tokens.size.icon.lg;
    let mut chosen = None;
    kit::bare_scroll(ui);
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let room = ui.allocate_exact_size(vec2(ui.available_width(), laid.height), Sense::hover()).0;
        for (i, (slot, at)) in laid.at.iter().enumerate() {
            let corner: Pos2 = pos2(room.left() + at.x, room.top() + at.y);
            let rect = Way::of(room).rect(Rect::from_min_size(corner, Vec2::splat(laid.side)));
            let Some(face) = slot.face(edit) else { continue };
            let name = (face.name)(ui);
            if slot.part && i > 0 {
                let y = (rect.top() - PART / 2.0).round() + 0.5;
                ui.painter().hline(room.x_range().shrink(gap::S), y, look.rule());
            }
            let on = slot.has(edit.button);
            let response = kit::press_on(ui, rect, cx.slot.with(("rail", i)), &name, true, on);
            if on || response.hovered() {
                ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
            }
            focus_ring(ui, &response, rect, look);
            icon::paint(ui.painter(), rect, face.icon, icons, if on { look.hold } else { look.icon });
            let keys = face.keys();
            let hint = if keys.is_empty() { name.clone() } else { format!("{name}  {}", shortcut(ui.ctx(), &keys)) };
            let response = response.on_hover_text(hint);
            chosen = slot.pressed(ui, edit, &response, Side::End).or(chosen);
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

    /// Every tool has a place on the rail, and no key is another tool's. Two that are used seldom have none.
    #[test]
    fn every_tool_stands_in_one_button_and_has_its_key() {
        let all: Vec<&Button> = tool::TOOLS.iter().flat_map(|tool| tool.buttons).collect();
        for button in &all {
            assert_eq!(SLOTS.iter().filter(|slot| slot.has(button.id)).count(), 1, "{}", button.id);
            let same = all.iter().filter(|b| b.key.is_some() && b.keys() == button.keys()).count();
            assert_eq!(same, usize::from(button.key.is_some()), "{}", button.keys());
        }
        assert_eq!(all.iter().filter(|b| b.key.is_none()).map(|b| b.id).collect::<Vec<_>>(), ["spiro", "pixel"]);
        assert_eq!(SLOTS.iter().map(|slot| slot.tools.len()).sum::<usize>(), all.len());
    }

    /// Every button stands once, inside the rail, on no other one, and two columns are lower than one.
    #[test]
    fn the_buttons_stand_apart_in_one_column_and_in_two() {
        let mut heights = Vec::new();
        for columns in [1, 2, 3] {
            let width = 30.0 * columns as f32 + 8.0;
            let laid = lay_in(width, columns, 28.0, 30.0);
            assert_eq!(laid.at.len(), SLOTS.len());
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
