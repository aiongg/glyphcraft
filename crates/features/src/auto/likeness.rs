//! Whether the glyphs a rule swaps look different: what a glyph is called says which feature it is for, and only its
//! drawing says whether the feature does anything.
//!
//! Rows: `autoFeature.onum`, `lnum`, `font.features.listAvailable`.

use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_model::Font;

use super::{AutoContext, AutoEntry};

/// How far two points may lie apart, in units, and still be the same: an instance rounds each glyph by itself.
const NEAR: f64 = 1.5;

/// Most path elements read to find out whether one feature changes anything. Beyond them it counts as one that does.
const MAX_ELEMENTS: usize = 4_000_000;

/// The features that may do their work by the space around a glyph alone.
const BY_WIDTH: [&str; 12] = ["tnum", "pnum", "case", "fwid", "hwid", "pwid", "qwid", "twid", "vert", "vrt2", "vkna", "salt"];

/// How a glyph compares with another one, in every master that draws both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Likeness {
    /// The same drawing, wherever it stands from left to right.
    pub drawing: bool,
    /// The same advance width.
    pub width: bool,
}

/// The likeness of `a` and `b`, and how many path elements were read for it. `None` where one of them has no drawing
/// yet, or none that can be read.
fn compare(font: &Font, a: &str, b: &str) -> Option<(Likeness, usize)> {
    let (first, second) = (font.glyphs.get(a)?, font.glyphs.get(b)?);
    let mut found = Likeness { drawing: true, width: true };
    let (mut read, mut drawn) = (0usize, false);
    for master in font.masters.iter() {
        let (Some(one), Some(two)) = (first.layer(&master.id), second.layer(&master.id)) else { continue };
        let (left, right) = (font.outline(a, &master.id).ok()?, font.outline(b, &master.id).ok()?);
        read = read.saturating_add(left.elements().len()).saturating_add(right.elements().len());
        if left.elements().is_empty() || right.elements().is_empty() {
            return None;
        }
        drawn = true;
        found.width &= (one.width - two.width).abs() <= NEAR;
        found.drawing &= same_drawing(&left, &right);
        if !found.drawing && !found.width {
            break;
        }
    }
    drawn.then_some((found, read))
}

/// Whether `a` moved sideways is `b`.
fn same_drawing(a: &BezPath, b: &BezPath) -> bool {
    let (a, b) = (a.elements(), b.elements());
    let start = |path: &[PathEl]| path.first().and_then(PathEl::end_point);
    let (Some(from), Some(to)) = (start(a), start(b)) else { return false };
    let by = to.x - from.x;
    let near = |p: &Point, q: &Point| (p.x + by - q.x).abs() <= NEAR && (p.y - q.y).abs() <= NEAR;
    a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (PathEl::MoveTo(p), PathEl::MoveTo(q)) | (PathEl::LineTo(p), PathEl::LineTo(q)) => near(p, q),
            (PathEl::QuadTo(p1, p2), PathEl::QuadTo(q1, q2)) => near(p1, q1) && near(p2, q2),
            (PathEl::CurveTo(p1, p2, p3), PathEl::CurveTo(q1, q2, q3)) => near(p1, q1) && near(p2, q2) && near(p3, q3),
            (PathEl::ClosePath, PathEl::ClosePath) => true,
            _ => false,
        })
}

/// The two glyphs of a line `sub a by b;`.
fn swapped(line: &str) -> Option<(&str, &str)> {
    let mut words = line.trim().strip_suffix(';')?.split_ascii_whitespace();
    match (words.next()?, words.next()?, words.next()?, words.next()?, words.next()) {
        ("sub", from, "by", to, None) => Some((from, to)),
        _ => None,
    }
}

/// Whether a glyph may keep its drawing under the feature `tag` and get another width only. A stylistic set and a
/// character variant are what their designer makes of them.
fn may_only_space(tag: &str) -> bool {
    BY_WIDTH.contains(&tag) || (tag.len() == 4 && (tag.starts_with("ss") || tag.starts_with("cv")))
}

impl AutoContext {
    /// How the glyphs `a` and `b` compare; `None` where that cannot be told.
    pub(super) fn likeness(&self, a: &str, b: &str) -> Option<Likeness> {
        compare(self.font.as_ref()?, a, b).map(|(found, _)| found)
    }

    /// Whether the feature `entry` shows in a text: not when each of its rules gives a glyph that is drawn like the one it
    /// takes. A glyph without a drawing yet counts as one that will differ, and so does what is no plain swap.
    pub fn changes_anything(&self, entry: &AutoEntry) -> bool {
        let Some(font) = &self.font else { return true };
        let by_width = may_only_space(&entry.name);
        let mut left = MAX_ELEMENTS;
        entry.code.lines().filter(|line| !line.trim().is_empty()).any(|line| {
            let Some((found, read)) = swapped(line).and_then(|(from, to)| compare(font, from, to)) else { return true };
            match left.checked_sub(read) {
                Some(rest) => left = rest,
                None => return true,
            }
            !found.drawing || (by_width && !found.width)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_swap_is_read_and_nothing_else() {
        assert_eq!(swapped("sub a by a.sc;"), Some(("a", "a.sc")));
        assert_eq!(swapped("sub f i by f_i;"), None);
        assert_eq!(swapped("sub a' b by c;"), None);
        assert_eq!(swapped("feature smcp;"), None);
    }
}
