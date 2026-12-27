//! 18.2 The size of the cells: the slider at the foot, ⌘+ and ⌘−, ⌘ with the wheel and a pinch. While the cells change
//! their size, or the page its width, one glyph keeps its height on the screen.

use std::ops::RangeInclusive;

use egui::{Pos2, Rect, Vec2};
use glyphcraft_kit::{Cx, Ui};

use crate::Glyphs;
use crate::shown::List;

/// The smallest and the largest side of a cell.
pub(crate) const SIDES: RangeInclusive<f32> = 40.0..=200.0;

/// The glyph that stays where it is.
pub(crate) struct Anchor {
    name: String,
    /// The point of its cell that stays, from 0 at the top to 1.
    part: f32,
    /// Where that point stands below the top of the page.
    height: f32,
    /// Where the pointer was, when the wheel or a pinch chose the glyph.
    pointer: Option<Pos2>,
    /// The selected glyph at that time.
    cursor: Option<String>,
    /// Where the view was scrolled to for it. Anywhere else, somebody has scrolled since.
    offset: f32,
}

impl Glyphs {
    pub(crate) fn zoom(&mut self, factor: f32) {
        self.side = (self.side * factor).clamp(*SIDES.start(), *SIDES.end());
    }

    /// Takes a pinch, or the wheel with ⌘, over the cells. The answer is where the pointer was.
    pub(crate) fn pinch(&mut self, ui: &Ui, page: Rect) -> Option<Pos2> {
        let factor = ui.input(|input| input.zoom_delta());
        if factor == 1.0 || !factor.is_finite() || !ui.rect_contains_pointer(page) {
            return None;
        }
        self.zoom(factor);
        ui.input(|input| input.pointer.hover_pos())
    }

    /// Where to scroll to when the cells are not as at the last frame: `cell` and `columns` are the new ones.
    ///
    /// The glyph is the one under the pointer, else the selected one if it is in sight, else the one in the middle. It
    /// stays the same one until the pointer moves, another is selected or somebody scrolls, so that it cannot drift
    /// while the view stands at an end.
    pub(crate) fn keep(&mut self, cx: &Cx<'_>, page: Rect, cell: Vec2, columns: usize, list: &List, pointer: Option<Pos2>) -> Option<f32> {
        let (old, per_row) = (self.cell, self.columns);
        if old.x <= 0.0 || old.y <= 0.0 || per_row == 0 || (old.y == cell.y && per_row == columns) {
            return None;
        }
        let held = self.held.take().filter(|held| {
            (held.offset - self.offset).abs() < 1.0
                && match (held.pointer, pointer) {
                    (Some(was), Some(now)) => was.distance(now) < 4.0,
                    (None, None) => held.cursor == self.cursor,
                    _ => false,
                }
        });
        let mut anchor = match held {
            Some(held) => held,
            None => {
                let last = list.len().checked_sub(1)?;
                let top = |place: usize| (place / per_row) as f32 * old.y - self.offset;
                let at = |x: f32, y: f32| {
                    let column = ((x / old.x).floor().max(0.0) as usize).min(per_row - 1);
                    let row = ((y + self.offset) / old.y).floor().max(0.0) as usize;
                    row.saturating_mul(per_row).saturating_add(column).min(last)
                };
                let selected = self.cursor.as_deref().filter(|name| cx.stand.picked.contains(*name)).and_then(|name| list.place(name));
                let in_sight = selected.filter(|place| top(*place) + old.y > 0.0 && top(*place) < page.height());
                let (place, height) = match (pointer, in_sight) {
                    (Some(pointer), _) => (at(pointer.x - page.left(), pointer.y - page.top()), pointer.y - page.top()),
                    (None, Some(place)) => (place, top(place) + old.y / 2.0),
                    (None, None) => (at(page.width() / 2.0, page.height() / 2.0), page.height() / 2.0),
                };
                let part = ((height - top(place)) / old.y).clamp(0.0, 1.0);
                let name = list.names.get(place)?.clone();
                Anchor { name, part, height: top(place) + part * old.y, pointer, cursor: self.cursor.clone(), offset: 0.0 }
            }
        };
        let row = list.place(&anchor.name)? / columns.max(1);
        let most = (list.len().div_ceil(columns.max(1)) as f32 * cell.y - page.height()).max(0.0);
        anchor.offset = ((row as f32 + anchor.part) * cell.y - anchor.height).clamp(0.0, most);
        let offset = anchor.offset;
        self.held = Some(anchor);
        Some(offset)
    }
}
