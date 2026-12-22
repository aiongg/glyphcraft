//! Cubic curves in `glyf` (`compile.ttfCurveModes`, the curve modes `mixed` and `keep-cubic`).
//!
//! The draft `glyf` version 1 (`glyf1-cubicOutlines` of the public boring-expansion-spec) marks
//! an off-curve point of a cubic curve with bit 7 of its flag, and a font that holds one has
//! `head.glyphDataFormat` 1. `write-fonts` writes neither, so a glyph with a cubic curve is
//! encoded here; every other glyph goes through `write-fonts`.
//!
//! The off-curve points between two on-curve points are all quadratic or all cubic, and cubic
//! ones come in pairs. An on-curve point exactly halfway between two off-curve points of the same
//! kind may be left out, as in a quadratic outline. The first point of a contour is never left
//! out between two cubic curves: a contour that starts with a cubic control point is refused by
//! readers (read-fonts' `to_path`).

use glyphcraft_geom::{BezPath, PathEl, Point};
use read_fonts::tables::glyf::CurvePoint;
use write_fonts::tables::glyf::{Contour, SimpleGlyph, SomeGlyph};
use write_fonts::validate::{Validate, ValidationCtx};
use write_fonts::{FontWrite, TableWriter};

use crate::points::{Keep, implied_between};
use crate::{MAX_TT_POINTS, i16_of};

const ON_CURVE: u8 = 0x01;
const X_SHORT: u8 = 0x02;
const Y_SHORT: u8 = 0x04;
const REPEAT: u8 = 0x08;
const X_SAME_OR_POSITIVE: u8 = 0x10;
const Y_SAME_OR_POSITIVE: u8 = 0x20;
const OVERLAP: u8 = 0x40;
const CUBIC: u8 = 0x80;

/// A simple glyph with at least one cubic curve.
#[derive(Clone, Debug, PartialEq)]
pub struct CubicGlyph {
    /// Its points and box. A cubic control point is off the curve, as a quadratic one is.
    pub glyph: SimpleGlyph,
    /// For each point of `glyph`, in order: whether it is a control point of a cubic curve.
    pub cubic: Vec<bool>,
}

/// Whether `path` has a cubic segment.
pub fn has_cubic(path: &BezPath) -> bool {
    path.elements().iter().any(|el| matches!(el, PathEl::CurveTo(..)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    On,
    Quadratic,
    Cubic,
}

/// The points of each contour of `path`; `None` for a segment before any move.
fn path_points(path: &BezPath) -> Option<Vec<Vec<(Point, Kind)>>> {
    let mut contours: Vec<Vec<(Point, Kind)>> = Vec::new();
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => contours.push(vec![(p, Kind::On)]),
            PathEl::LineTo(p) => contours.last_mut()?.push((p, Kind::On)),
            PathEl::QuadTo(a, p) => contours.last_mut()?.extend([(a, Kind::Quadratic), (p, Kind::On)]),
            PathEl::CurveTo(a, b, p) => contours.last_mut()?.extend([(a, Kind::Cubic), (b, Kind::Cubic), (p, Kind::On)]),
            PathEl::ClosePath => {
                let c = contours.last_mut()?;
                if c.len() > 1 && c.last() == c.first() {
                    c.pop();
                }
            }
        }
    }
    Some(contours)
}

/// Whether point `i` of `c` can be left out: an on-curve point halfway between two off-curve
/// points of one kind.
fn implied(c: &[(Point, Kind)], i: usize) -> bool {
    let n = c.len();
    let at = |k: usize| k.checked_rem(n).and_then(|k| c.get(k)).copied();
    let (Some((p, Kind::On)), Some((before, a)), Some((after, b))) = (at(i), at(i + n.saturating_sub(1)), at(i + 1)) else { return false };
    a != Kind::On && a == b && !(i == 0 && a == Kind::Cubic) && implied_between(before, p, after)
}

/// The glyphs of `paths` (one per source, the origin first) with the same points in each. An
/// on-curve point implied in every source is left out unless the origin's lies at a place in
/// `keep`. `None` when the paths do not have the same points.
pub(crate) fn cubic_glyphs(paths: &[BezPath], keep: &[Point]) -> Option<Vec<CubicGlyph>> {
    let lists: Vec<Vec<Vec<(Point, Kind)>>> = paths.iter().map(path_points).collect::<Option<_>>()?;
    let first = lists.first()?;
    let same = lists
        .iter()
        .all(|l| l.len() == first.len() && l.iter().zip(first).all(|(a, b)| a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.1 == q.1)));
    if !same {
        return None;
    }
    let keep = Keep::new(keep);
    let left: Vec<Vec<usize>> = first
        .iter()
        .enumerate()
        .map(|(ci, origin)| {
            let dropped = |i: usize, p: Point| lists.iter().all(|l| l.get(ci).is_some_and(|c| implied(c, i))) && !keep.holds(p);
            origin.iter().enumerate().filter(|(i, (p, _))| !dropped(*i, *p)).map(|(i, _)| i).collect()
        })
        .collect();
    let cubic: Vec<bool> =
        first.iter().zip(&left).flat_map(|(c, left)| left.iter().filter_map(|&i| c.get(i)).map(|(_, kind)| *kind == Kind::Cubic)).collect();
    let glyph = |list: &Vec<Vec<(Point, Kind)>>| {
        let contours = list
            .iter()
            .zip(&left)
            .map(|(c, left)| {
                let points = left.iter().filter_map(|&i| c.get(i)).map(|&(p, kind)| CurvePoint::new(i16_of(p.x), i16_of(p.y), kind == Kind::On));
                Contour::from(points.collect::<Vec<_>>())
            })
            .collect();
        let mut glyph = SimpleGlyph { contours, ..SimpleGlyph::default() };
        glyph.recompute_bounding_box();
        CubicGlyph { glyph, cubic: cubic.clone() }
    };
    Some(lists.iter().map(glyph).collect())
}

/// The flag bits of one coordinate that differs by `delta` from the point before, whose bytes
/// are added to `out`; `None` when the difference does not fit 16 bits.
fn coordinate(delta: i32, short: u8, same_or_positive: u8, out: &mut Vec<u8>) -> Option<u8> {
    if delta == 0 {
        return Some(same_or_positive);
    }
    if let Ok(size) = u8::try_from(delta.unsigned_abs()) {
        out.push(size);
        return Some(if delta > 0 { short | same_or_positive } else { short });
    }
    out.extend(i16::try_from(delta).ok()?.to_be_bytes());
    Some(0)
}

impl CubicGlyph {
    /// The glyph's `glyf` entry, an even number of bytes; the error says why it has none.
    pub(crate) fn encode(&self) -> Result<Encoded, String> {
        let g = &self.glyph;
        let count: usize = g.contours.iter().map(Contour::len).sum();
        if count > MAX_TT_POINTS || g.contours.iter().any(Contour::is_empty) {
            return Err(format!("the outline has {count} points; a TrueType glyph holds at most {MAX_TT_POINTS}, and a contour at least one"));
        }
        let contours = i16::try_from(g.contours.len()).map_err(|_| "the outline has more contours than a TrueType glyph holds".to_string())?;
        let size = u16::try_from(g.instructions.len()).map_err(|_| "its program is too long".to_string())?;
        let mut out = Vec::with_capacity(count.saturating_mul(5).saturating_add(16));
        for v in [contours, g.bbox.x_min, g.bbox.y_min, g.bbox.x_max, g.bbox.y_max] {
            out.extend(v.to_be_bytes());
        }
        let mut end = 0usize;
        for c in &g.contours {
            end = end.saturating_add(c.len());
            out.extend(u16::try_from(end.saturating_sub(1)).unwrap_or(u16::MAX).to_be_bytes());
        }
        out.extend(size.to_be_bytes());
        out.extend(&g.instructions);

        let (mut flags, mut xs, mut ys) = (Vec::with_capacity(count), Vec::new(), Vec::new());
        let (mut x, mut y) = (0i32, 0i32);
        for (i, p) in g.contours.iter().flat_map(|c| c.iter()).enumerate() {
            let far = || "two points in a row lie too far apart for a TrueType outline".to_string();
            let mut flag = if p.on_curve {
                ON_CURVE
            } else if self.cubic.get(i) == Some(&true) {
                CUBIC
            } else {
                0
            };
            if i == 0 && g.overlaps {
                flag |= OVERLAP;
            }
            flag |= coordinate(i32::from(p.x) - x, X_SHORT, X_SAME_OR_POSITIVE, &mut xs).ok_or_else(far)?;
            flag |= coordinate(i32::from(p.y) - y, Y_SHORT, Y_SAME_OR_POSITIVE, &mut ys).ok_or_else(far)?;
            (x, y) = (i32::from(p.x), i32::from(p.y));
            flags.push(flag);
        }
        let mut rest = flags.as_slice();
        while let Some(&flag) = rest.first() {
            let run = rest.iter().take(256).take_while(|f| **f == flag).count();
            match u8::try_from(run.saturating_sub(1)) {
                // A repeat takes two bytes, so it pays from the third equal flag on.
                Ok(more) if more > 1 => out.extend([flag | REPEAT, more]),
                _ => out.extend(std::iter::repeat_n(flag, run)),
            }
            rest = rest.get(run..).unwrap_or_default();
        }
        out.extend(xs);
        out.extend(ys);
        if !out.len().is_multiple_of(2) {
            out.push(0);
        }
        Ok(Encoded(out))
    }
}

/// The bytes of one `glyf` entry, for `GlyfLocaBuilder`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Encoded(Vec<u8>);

impl FontWrite for Encoded {
    fn write_into(&self, writer: &mut TableWriter) {
        self.0.write_into(writer);
    }
}

impl Validate for Encoded {
    fn validate_impl(&self, _: &mut ValidationCtx) {}
}

impl SomeGlyph for Encoded {}

#[cfg(test)]
#[path = "cubic_tests.rs"]
mod tests;
