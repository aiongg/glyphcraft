//! Cells with a glyph and its name, in rows: the grids of the large view of the kerning groups and of the view of Batch Edit.

use std::ops::Range;

use egui::{Rect, Vec2, vec2};

/// A cell is so many times as wide and as high as its glyph is large, at least this wide, with the line of its name below.
const WIDE: f32 = 1.45;
const HIGH: f32 = 1.5;
const LEAST: f32 = 64.0;
pub const NAME: f32 = 20.0;
/// The room between two cells, and around the grid.
pub const GAP: f32 = 2.0;
pub const AROUND: f32 = 8.0;

/// Where the cells stand.
pub struct Grid {
    cell: Vec2,
    /// How many stand beside each other, and how far their middles are from each other.
    across: usize,
    step: Vec2,
}

impl Grid {
    /// For glyphs `size` points large in a room `room` points wide.
    pub fn new(size: f32, room: f32) -> Grid {
        let cell = vec2((size * WIDE).round().max(LEAST), (size * HIGH).round() + NAME);
        let room = (room - 2.0 * AROUND).max(cell.x);
        let across = ((room + GAP) / (cell.x + GAP)).floor().max(1.0);
        Grid { cell, across: across as usize, step: vec2((room + GAP) / across, cell.y + GAP) }
    }

    /// How high `count` cells are.
    pub fn high(&self, count: usize) -> f32 {
        count.div_ceil(self.across.max(1)) as f32 * self.step.y
    }

    /// The room of the cell at the place `nth`, from the corner of the grid, counted from the left.
    pub fn at(&self, nth: usize) -> Rect {
        let across = self.across.max(1);
        let min = vec2((nth % across) as f32 * self.step.x + (self.step.x - GAP - self.cell.x) / 2.0, (nth / across) as f32 * self.step.y);
        Rect::from_min_size(min.to_pos2(), self.cell)
    }

    /// The places of the cells between two heights.
    pub fn seen(&self, from: f32, to: f32, count: usize) -> Range<usize> {
        let row = |y: f32| (y / self.step.y).max(0.0).floor() as usize;
        let across = self.across.max(1);
        let end = row(to).saturating_add(1).saturating_mul(across).min(count);
        row(from).saturating_mul(across).min(end)..end
    }
}
