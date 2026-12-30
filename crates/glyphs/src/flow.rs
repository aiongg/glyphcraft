//! Where the cells of the grid stand: row by row, with a heading where a group of glyphs begins.

use egui::Vec2;
use glyphcraft_kit::size;

/// The height of a heading.
pub(crate) const HEAD: f32 = 30.0;

/// A heading, or a row of cells.
pub(crate) struct Line {
    pub top: f32,
    pub height: f32,
    /// The place in the list of its first cell; of a heading, of the first cell under it.
    pub first: usize,
    /// How many cells it holds; a heading holds none.
    pub count: usize,
    /// The group a heading names.
    pub group: Option<usize>,
}

#[derive(Default)]
pub(crate) struct Flow {
    pub lines: Vec<Line>,
    pub cell: Vec2,
    pub columns: usize,
    /// The height of all lines.
    pub height: f32,
}

impl Flow {
    /// The lines of `count` glyphs in groups that begin as `groups` say; one without a title has no heading.
    pub fn new(count: usize, groups: &[(String, usize)], cell: Vec2, columns: usize) -> Flow {
        let columns = columns.max(1);
        let mut flow = Flow { lines: Vec::with_capacity(count / columns + groups.len() * 2 + 1), cell, columns, height: 0.0 };
        let ends = groups.iter().skip(1).map(|group| group.1).chain([count]);
        if groups.is_empty() {
            flow.rows(0, count);
        }
        for ((at, (title, first)), end) in groups.iter().enumerate().zip(ends) {
            if !title.is_empty() {
                flow.lines.push(Line { top: flow.height, height: size::row(HEAD), first: *first, count: 0, group: Some(at) });
                flow.height += size::row(HEAD);
            }
            flow.rows(*first, end);
        }
        flow
    }

    fn rows(&mut self, mut first: usize, end: usize) {
        while first < end {
            let count = (end - first).min(self.columns);
            self.lines.push(Line { top: self.height, height: self.cell.y, first, count, group: None });
            self.height += self.cell.y;
            first += count;
        }
    }

    /// The row the glyph at `place` stands in, and its number among the lines.
    fn line_of(&self, place: usize) -> Option<(usize, &Line)> {
        // A heading has the place of the row after it, which comes later.
        let at = self.lines.partition_point(|line| line.first <= place).checked_sub(1)?;
        self.lines.get(at).map(|line| (at, line))
    }

    /// How far down the cell of a place begins.
    pub fn top_of(&self, place: usize) -> f32 {
        self.line_of(place).map_or(0.0, |(_, line)| line.top)
    }

    /// The place of the cell at a height and a column; beside and below the cells, the nearest one.
    pub fn at(&self, y: f32, column: usize) -> usize {
        let at = self.lines.partition_point(|line| line.top <= y).saturating_sub(1);
        let row = self.lines.iter().skip(at).find(|line| line.count > 0);
        row.map_or(0, |row| row.first + column.min(row.count - 1))
    }

    /// The first line that reaches below `y`.
    pub fn from(&self, y: f32) -> usize {
        self.lines.partition_point(|line| line.top + line.height <= y)
    }

    /// The place above or below `place`, in the same column where the row has it.
    pub fn step(&self, place: usize, down: bool) -> usize {
        let Some((at, line)) = self.line_of(place) else { return place };
        let column = place.saturating_sub(line.first);
        let row = if down {
            self.lines.iter().skip(at + 1).find(|line| line.count > 0)
        } else {
            self.lines.iter().take(at).rev().find(|line| line.count > 0)
        };
        row.map_or(place, |row| row.first + column.min(row.count.saturating_sub(1)))
    }
}
