//! Edit View text geometry on a [`Layout`]: the boxes the window draws around the text (kerned gaps, the selection),
//! the text cursor, the rectangle the whole text covers, and which glyph item a point falls in. All in text
//! coordinates: the first line's baseline at y = 0, y up. `heights` is the span above the baseline a box covers
//! (descender to ascender, both relative to the baseline); vertical text uses a column one line height wide instead.

use std::ops::Range;

use crate::{Direction, Layout};

/// A rectangle `[x0, y0, x1, y1]`, x0 ≤ x1 and y0 ≤ y1.
pub type Rect = [f64; 4];

/// The rectangle the stretch `a0..a1` along line `line` covers, from `low` to `high` above the baseline (a column one
/// line height wide in vertical text).
pub fn band(layout: &Layout, line: usize, (a0, a1): (f64, f64), (low, high): (f64, f64)) -> Rect {
    let (a0, a1) = (a0.min(a1), a0.max(a1));
    let base = layout.lines.get(line).map_or(0.0, |l| l.baseline);
    let lh = layout.line_height;
    match layout.direction {
        Direction::Ltr => [a0, base + low, a1, base + high],
        Direction::Rtl => [-a1, base + low, -a0, base + high],
        Direction::Vertical => [base - lh / 2.0, -a1, base + lh / 2.0, -a0],
    }
}

/// A line's full height: from one line height below the ascender up to the ascender.
pub fn full_height(layout: &Layout) -> (f64, f64) {
    (layout.ascender - layout.line_height, layout.ascender)
}

/// Item `index`'s advance box across `heights`; `None` past the end of the text.
pub fn item_box(layout: &Layout, index: usize, heights: (f64, f64)) -> Option<Rect> {
    let p = layout.placed.get(index)?;
    Some(band(layout, p.line, (p.offset, p.offset + p.advance), heights))
}

/// The glyph item whose advance box, across the line's full height, holds the point (x, y). Only the line under the
/// point ([`Layout::line_at`]) is searched.
pub fn item_at(layout: &Layout, x: f64, y: f64) -> Option<usize> {
    let items = layout.lines.get(layout.line_at(x, y))?.items.clone();
    let full = full_height(layout);
    items.into_iter().find(|&i| {
        layout.placed.get(i).is_some_and(|p| {
            let [x0, y0, x1, y1] = band(layout, p.line, (p.offset, p.offset + p.advance), full);
            p.glyph.is_some() && (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
        })
    })
}

/// Which half of item `index`'s advance box the point (x, y) lies in: `false` for the left half (the top half in
/// vertical text), `true` for the right (bottom) half.
pub fn far_half(layout: &Layout, index: usize, x: f64, y: f64) -> bool {
    let Some([x0, y0, x1, y1]) = item_box(layout, index, full_height(layout)) else { return false };
    match layout.direction {
        Direction::Vertical => y < (y0 + y1) / 2.0,
        Direction::Ltr | Direction::Rtl => x >= (x0 + x1) / 2.0,
    }
}

/// The text cursor at `index` as a line from one end to the other: upright across `heights` in horizontal text, one
/// line height wide across the column in vertical text.
pub fn caret(layout: &Layout, index: usize, (low, high): (f64, f64)) -> [[f64; 2]; 2] {
    let (x, y) = layout.caret(index);
    let lh = layout.line_height;
    match layout.direction {
        Direction::Vertical => [[x - lh / 2.0, y], [x + lh / 2.0, y]],
        Direction::Ltr | Direction::Rtl => [[x, y + low], [x, y + high]],
    }
}

/// The kerned gaps: for every item with a finite kerning value other than zero, the stretch the kerning adds or takes
/// between it and the item before it, across `heights`, whether the kerning is negative (closes the gap), and whether it
/// is that of a context ([`Placed::contextual`](crate::Placed::contextual)). In a run that reads against the layout's
/// direction the item before stands on the item's far side.
pub fn kerned(layout: &Layout, heights: (f64, f64)) -> Vec<(Rect, bool, bool)> {
    layout
        .placed
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kern != 0.0 && p.kern.is_finite())
        .map(|(i, p)| {
            let far = p.offset + p.advance;
            let along = if layout.follows_direction(i) { (p.offset - p.kern, p.offset) } else { (far, far + p.kern) };
            (band(layout, p.line, along, heights), p.kern < 0.0, p.contextual)
        })
        .collect()
}

/// The advance boxes of the items in `range` across `heights`, leaving out empty ones (items without an advance).
pub fn selection(layout: &Layout, range: Range<usize>, heights: (f64, f64)) -> Vec<Rect> {
    range.filter_map(|i| item_box(layout, i, heights)).filter(|[x0, y0, x1, y1]| x1 > x0 && y1 > y0).collect()
}

/// The rectangle every placed glyph covers, each from `descender` to `ascender` above its own origin; `None` without a
/// glyph or when the rectangle is empty or not finite.
pub fn text_rect(layout: &Layout, (descender, ascender): (f64, f64)) -> Option<Rect> {
    let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for p in layout.placed.iter().filter(|p| p.glyph.is_some()) {
        x0 = x0.min(p.x.min(p.x + p.advance));
        x1 = x1.max(p.x.max(p.x + p.advance));
        y0 = y0.min(p.y + descender);
        y1 = y1.max(p.y + ascender);
    }
    let rect = [x0, y0, x1, y1];
    (rect.iter().all(|v| v.is_finite()) && x1 > x0 && y1 > y0).then_some(rect)
}
