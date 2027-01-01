//! Strokes: the outline a stroked path is drawn and exported with
//! (`docs/spec/03a-edit-view-drawing.md` § 17).
//!
//! A stroke is a band along the path, `width` across for a horizontal pen and `height` for a
//! vertical one (an elliptical pen), turned by `angle`. `position` moves the band sideways: −1 puts it wholly on
//! the left of the path direction, 0 centres it, 1 puts it wholly on the right.
//!
//! The outline is built from pieces and united with the nonzero rule:
//!
//! | Piece | Shape |
//! |---|---|
//! | Each segment | The area between its two offset curves (kurbo's offset curves); a curve that turns tighter than the pen reaches is stroked in stretches, each united on its own first |
//! | Each corner, outer side | Miter (bevel beyond [`MITER_LIMIT`]), bevel, or a round sector |
//! | Each corner, inner side, round full join | A round fillet of half the stroke width |
//! | Each end of an open path | Butt (none), round, square, round inset, axis-aligned |
//! | A closed path with `fill` | The path itself |
//!
//! A straight end, butt or axis-aligned, also cuts the bands just before it ([`crate::stroke_ends`]).
//!
//! The elliptical pen is a round pen in a space squeezed along its longer axis, which an angle turns
//! first: the pieces are built there and stretched back, so round joins and caps become elliptical arcs.
//! A flat nib is no ellipse: [`crate::nib`] draws its stroke.
//!
//! The offsets, mitres, arcs, cap edges and axis-aligned cuts come from [`crate::stroker`], which
//! Offset Curve's Make Stroke shares.

use std::f64::consts::PI;

use glyphcraft_geom::{Affine, BezPath, CubicBez, Line, ParamCurve, PathEl, Point, Shape, Vec2};
use kurbo::{ParamCurveArclen, PathSeg};

use crate::contour::unit_roots;
use crate::nib::{Frame, Tip, flat_outline};
use crate::stroke_ends::{EndLine, behind, tail};
use crate::stroke_redraw::without_slivers;
pub use crate::stroker::MITER_LIMIT;
use crate::stroker::{Bez, CapShape, Fit, arc, cap_edge, cut_line, folds, miter_tip, offset_piece, to_cut, turn_stretches, unit};
use crate::{PathOpError, check, union};

/// Widest stroke, in font units, either way.
pub const MAX_STROKE_WIDTH: f64 = 10_000.0;
/// Largest ratio between a stroke's width and height. Beyond it the squeezed pen space loses
/// the precision the boolean engine needs.
pub const MAX_PEN_RATIO: f64 = 100.0;
/// Most segments one stroked path may have. Each segment gives a piece of four or more
/// segments, so the pieces stay within [`crate::MAX_SEGMENTS`].
pub const MAX_STROKE_SEGMENTS: usize = 10_000;
/// Largest distance, in font units, between an offset curve or arc and the true one.
pub const STROKE_TOLERANCE: f64 = 0.05;

/// Accuracy of arc-length measures when an end is trimmed.
pub(crate) const ARCLEN_ACCURACY: f64 = 1e-3;
/// A corner whose wedge would be narrower than this, in units, is no corner.
pub(crate) const JOIN_GAP: f64 = 1e-3;
/// An axis-aligned cut more than this many half stroke widths from the butt line falls back to
/// a butt end: the path ends nearly along the forced axis.
pub(crate) const MAX_CAP_SLANT: f64 = 10.0;
/// A round full join gets no inner fillet when the corner is sharper than this (the tangent of
/// half the turn): the fillet would reach far along the segments.
pub(crate) const MAX_FILLET_TAN: f64 = 4.0;
/// Pieces with less area than this are dropped.
const MIN_PIECE_AREA: f64 = 1e-9;

/// How two segments of a stroke meet at a corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Join {
    /// The outer edges extended until they meet, up to [`MITER_LIMIT`].
    #[default]
    Miter,
    /// A round outer edge.
    Round,
    /// The outer edges joined by a straight line.
    Bevel,
    /// Round on both sides: the outer edge as with [`Join::Round`], and the inner corner filled
    /// with an arc of half the stroke width.
    RoundFull,
}

impl Join {
    pub const ALL: [Join; 4] = [Join::Miter, Join::Round, Join::Bevel, Join::RoundFull];

    /// The join a source stores as a number (`lineJoin`): 0 miter, 1 round, 2 bevel, 3 round full.
    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|j| j.code() == code)
    }

    pub fn code(self) -> u8 {
        match self {
            Join::Miter => 0,
            Join::Round => 1,
            Join::Bevel => 2,
            Join::RoundFull => 3,
        }
    }

    /// The name commands use: `miter`, `round`, `bevel`, `roundFull`.
    pub fn name(self) -> &'static str {
        match self {
            Join::Miter => "miter",
            Join::Round => "round",
            Join::Bevel => "bevel",
            Join::RoundFull => "roundFull",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|j| j.name() == name)
    }
}

/// The end of an open stroke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cap {
    /// Cut square at the end node.
    #[default]
    Butt,
    /// A half circle beyond the end node.
    Round,
    /// Extended by half the stroke width beyond the end node.
    Square,
    /// A half circle that ends at the end node: the band is shortened by half the stroke width.
    RoundInset,
    /// Cut along the X or Y axis through the end node, whichever is nearer the butt cut, unless
    /// [`CapAxis`] forces one.
    AxisAligned,
}

impl Cap {
    pub const ALL: [Cap; 5] = [Cap::Butt, Cap::Round, Cap::Square, Cap::RoundInset, Cap::AxisAligned];

    /// The cap a source stores as a number (`lineCapStart`, `lineCapEnd`): 0 butt, 1 round,
    /// 2 square, 3 round inset, 4 axis-aligned.
    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.code() == code)
    }

    pub fn code(self) -> u8 {
        match self {
            Cap::Butt => 0,
            Cap::Round => 1,
            Cap::Square => 2,
            Cap::RoundInset => 3,
            Cap::AxisAligned => 4,
        }
    }

    /// The name commands use: `butt`, `round`, `square`, `roundInset`, `axisAligned`.
    pub fn name(self) -> &'static str {
        match self {
            Cap::Butt => "butt",
            Cap::Round => "round",
            Cap::Square => "square",
            Cap::RoundInset => "roundInset",
            Cap::AxisAligned => "axisAligned",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }
}

/// The axis an axis-aligned cap cuts along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CapAxis {
    /// The axis nearer the butt cut at that end.
    #[default]
    Auto,
    /// A horizontal cut.
    X,
    /// A vertical cut.
    Y,
}

impl CapAxis {
    pub const ALL: [CapAxis; 3] = [CapAxis::Auto, CapAxis::X, CapAxis::Y];

    /// The name commands and files use: `auto`, `x`, `y`.
    pub fn name(self) -> &'static str {
        match self {
            CapAxis::Auto => "auto",
            CapAxis::X => "x",
            CapAxis::Y => "y",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.name() == name)
    }
}

/// How a path is stroked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeStyle {
    /// The pen's horizontal size, in font units.
    pub width: f64,
    /// The pen's vertical size, in font units.
    pub height: f64,
    /// The degrees the pen is turned by, counter-clockwise.
    pub angle: f64,
    pub tip: Tip,
    /// −1 wholly left of the path direction, 0 centred, 1 wholly right.
    pub position: f64,
    pub join: Join,
    pub cap_start: Cap,
    pub cap_end: Cap,
    pub cap_axis: CapAxis,
    /// A closed path is also filled.
    pub fill: bool,
    /// What the whole stroke is stretched or slanted by: the path is stroked before it, so its own
    /// drawing does not change, only the pen does. Its determinant is above 0.
    pub pen: Option<Affine>,
}

impl StrokeStyle {
    /// A centred stroke with a round pen, miter joins and butt caps.
    pub fn new(width: f64) -> Self {
        Self {
            width,
            height: width,
            angle: 0.0,
            tip: Tip::Plain,
            position: 0.0,
            join: Join::Miter,
            cap_start: Cap::Butt,
            cap_end: Cap::Butt,
            cap_axis: CapAxis::Auto,
            fill: false,
            pen: None,
        }
    }

    /// The transforms into the space where a stroke with a [`StrokeStyle::pen`] is drawn without it
    /// and back, and the style there.
    pub(crate) fn without_pen(&self) -> Option<(Affine, Affine, StrokeStyle)> {
        let pen = self.pen?;
        Some((pen.inverse(), pen, StrokeStyle { pen: None, ..*self }))
    }

    /// Whether the numbers are ones a stroke can be built from: sizes above 0 and at most
    /// [`MAX_STROKE_WIDTH`], within [`MAX_PEN_RATIO`] of each other, a position from −1 to 1.
    pub fn check(&self) -> Result<(), PathOpError> {
        if ![self.width, self.height, self.position, self.angle].iter().all(|v| v.is_finite()) {
            return Err(PathOpError::NotFinite);
        }
        for (what, v) in [("width", self.width), ("height", self.height)] {
            if !(v > 0.0 && v <= MAX_STROKE_WIDTH) {
                return Err(PathOpError::Invalid(format!("the stroke {what} must be more than 0 and at most {MAX_STROKE_WIDTH}, got {v}")));
            }
        }
        if self.width.max(self.height) > MAX_PEN_RATIO * self.width.min(self.height) {
            return Err(PathOpError::Invalid(format!("the stroke width and height may differ by a factor of at most {MAX_PEN_RATIO}")));
        }
        if self.position.abs() > 1.0 {
            return Err(PathOpError::Invalid(format!("the stroke position must be from −100 % to 100 %, got {} %", self.position * 100.0)));
        }
        if let Some(pen) = self.pen {
            let [a, b, c, d, e, f] = pen.as_coeffs();
            let area = pen.determinant();
            // The sum of the squares over the area is the longer axis over the shorter one, and the reverse.
            let ratio = (a * a + b * b + c * c + d * d) / area;
            if !(area > 0.0 && ratio <= MAX_PEN_RATIO && pen.inverse().is_finite() && e == 0.0 && f == 0.0) {
                return Err(PathOpError::Invalid("the pen of the stroke is too flat".into()));
            }
        }
        Ok(())
    }
}

/// The stroke position (−1 left, 0 centred, 1 right) of the value a source of `.glyphs` format
/// version `glyphs_version` stores. Versions before 4 store 0 for right (outside), 0.5 for
/// centred and 1 for left (inside); version 4 stores the position itself.
pub fn position_from_stored(stored: f64, glyphs_version: u32) -> f64 {
    if glyphs_version < 4 { 1.0 - 2.0 * stored } else { stored }
}

/// The value a source of `glyphs_version` stores for `position` (see [`position_from_stored`]).
pub fn position_to_stored(position: f64, glyphs_version: u32) -> f64 {
    if glyphs_version < 4 { (1.0 - position) / 2.0 } else { position }
}

/// The outline of `path` stroked with `style`: closed contours, outer ones counter-clockwise,
/// without overlaps. Every subpath is stroked; open ones get caps, closed ones do not. A
/// subpath without length gives nothing.
pub fn stroke_outline(path: &BezPath, style: &StrokeStyle) -> Result<Vec<BezPath>, PathOpError> {
    style.check()?;
    if let Some((into, back, plain)) = style.without_pen() {
        return Ok(stroke_outline(&(into * path), &plain)?.into_iter().map(|p| back * p).collect());
    }
    let subpaths = subpaths(path)?;
    if style.tip == Tip::Flat {
        return flat_outline(&subpaths, style);
    }
    let pen = Pen::new(style);
    let mut budget = 0usize;
    let mut pieces = Vec::new();
    for sub in &subpaths {
        let segs: Vec<Bez> = sub.segs.iter().flat_map(|s| straighten(pen.into * *s, pen.tolerance)).filter(|s| !degenerate(s)).collect();
        let (mut built, mut folded) = (Vec::new(), Vec::new());
        if sub.closed {
            pen.closed_pieces(&segs, style, &mut built, &mut folded, &mut budget)?;
        } else {
            pen.open_pieces(segs, style, &mut built, &mut folded, &mut budget)?;
        }
        pieces.extend(built.into_iter().map(|p| pen.back * p));
        for band in folded.into_iter().filter_map(|p| oriented(pen.back * p)) {
            pieces.extend(union(&[band])?);
        }
        if sub.closed && style.fill {
            pieces.push(path_of(sub.start, &sub.segs, true));
        }
    }
    let pieces: Vec<BezPath> = pieces.into_iter().filter_map(oriented).collect();
    if pieces.is_empty() {
        return Ok(Vec::new());
    }
    Ok(without_slivers(union(&pieces)?, style.width.min(style.height)))
}

/// One subpath as segments.
pub(crate) struct Subpath {
    pub(crate) start: Point,
    pub(crate) segs: Vec<PathSeg>,
    pub(crate) closed: bool,
}

/// The subpaths of `path`, after checking every coordinate and the segment count. A closed
/// subpath gets its closing line as a segment.
fn subpaths(path: &BezPath) -> Result<Vec<Subpath>, PathOpError> {
    let mut out = Vec::new();
    let mut current: Option<Subpath> = None;
    let mut last = Point::ZERO;
    let mut count = 0usize;
    for el in path.elements() {
        let points: &[Point] = match el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => std::slice::from_ref(p),
            PathEl::QuadTo(a, b) => &[*a, *b],
            PathEl::CurveTo(a, b, c) => &[*a, *b, *c],
            PathEl::ClosePath => &[],
        };
        for p in points {
            check(p.x)?;
            check(p.y)?;
        }
        let seg = match *el {
            PathEl::MoveTo(p) => {
                out.extend(current.take());
                current = Some(Subpath { start: p, segs: Vec::new(), closed: false });
                last = p;
                continue;
            }
            PathEl::LineTo(p) => PathSeg::Line(Line::new(last, p)),
            PathEl::QuadTo(a, p) => PathSeg::Quad(glyphcraft_geom::QuadBez::new(last, a, p)),
            PathEl::CurveTo(a, b, p) => PathSeg::Cubic(CubicBez::new(last, a, b, p)),
            PathEl::ClosePath => {
                if let Some(mut sub) = current.take() {
                    if last != sub.start {
                        sub.segs.push(PathSeg::Line(Line::new(last, sub.start)));
                    }
                    sub.closed = true;
                    last = sub.start;
                    out.push(sub);
                }
                continue;
            }
        };
        count += 1;
        if count > MAX_STROKE_SEGMENTS {
            return Err(PathOpError::TooManySegments(count));
        }
        last = seg.end();
        if let Some(sub) = current.as_mut() {
            sub.segs.push(seg);
        }
    }
    out.extend(current);
    Ok(out)
}

pub(crate) fn path_of(start: Point, segs: &[PathSeg], closed: bool) -> BezPath {
    let mut p = BezPath::new();
    p.move_to(start);
    for s in segs {
        p.push(s.as_path_el());
    }
    if closed {
        p.close_path();
    }
    p
}

/// A segment whose points are all one point draws nothing and has no direction.
pub(crate) fn degenerate(seg: &Bez) -> bool {
    match *seg {
        Bez::Line(a, b) => a == b,
        Bez::Cubic(c) => c.p0 == c.p1 && c.p0 == c.p2 && c.p0 == c.p3,
    }
}

/// `seg` as a cubic, or as lines when its control points lie within `tolerance` of the line
/// through its ends: kurbo's offset curves need a cubic whose control points are not all on one
/// line. A straight curve whose handles reach past its ends goes there and back: one line for each
/// way it goes.
pub(crate) fn straighten(seg: PathSeg, tolerance: f64) -> Vec<Bez> {
    let c = match seg {
        PathSeg::Line(l) => return vec![Bez::Line(l.p0, l.p1)],
        PathSeg::Quad(q) => q.raise(),
        PathSeg::Cubic(c) => c,
    };
    // Along the chord, or along a handle of a curve that ends where it starts.
    let Some(along) = [c.p3 - c.p0, c.p1 - c.p0, c.p2 - c.p0].into_iter().find_map(unit) else { return vec![Bez::Line(c.p0, c.p3)] };
    let off = |p: Point| (p - c.p0).cross(along).abs();
    if off(c.p1) > tolerance || off(c.p2) > tolerance {
        return vec![Bez::Cubic(c)];
    }
    let [d0, d1, d2] = [c.p1 - c.p0, c.p2 - c.p1, c.p3 - c.p2].map(|d| d.dot(along));
    let mut out = Vec::new();
    let mut from = c.p0;
    for to in unit_roots(d0 - 2.0 * d1 + d2, 2.0 * (d1 - d0), d0).into_iter().map(|t| c.eval(t)).chain([c.p3]) {
        out.push(Bez::Line(from, to));
        from = to;
    }
    out
}

/// The unit normal on the right of direction `t` (y up).
pub(crate) fn right(t: Vec2) -> Vec2 {
    Vec2::new(t.y, -t.x)
}

/// `p` drawn counter-clockwise, or `None` when it has no area or a point is not finite.
pub(crate) fn oriented(p: BezPath) -> Option<BezPath> {
    let area = p.area();
    if !p.is_finite() || !area.is_finite() || area.abs() < MIN_PIECE_AREA {
        return None;
    }
    Some(if area < 0.0 { p.reverse_subpaths() } else { p })
}

/// A sector of the circle around `center`: from `center + r · from`, turning by `sweep` radians
/// (counter-clockwise when positive).
fn sector(center: Point, r: f64, from: Vec2, sweep: f64, tolerance: f64) -> BezPath {
    let mut p = BezPath::new();
    p.move_to(center);
    p.line_to(center + r * from);
    arc_to(&mut p, center, r, from, sweep, tolerance);
    p.close_path();
    p
}

/// Appends the arc around `center` that starts at `center + r · from` (the current point) and
/// turns by `sweep` radians.
fn arc_to(p: &mut BezPath, center: Point, r: f64, from: Vec2, sweep: f64, tolerance: f64) {
    let u = r * from;
    for c in arc(center, u, Vec2::new(-u.y, u.x), sweep, tolerance) {
        p.curve_to(c.p1, c.p2, c.p3);
    }
}

fn polygon(points: &[Point]) -> BezPath {
    let mut p = BezPath::new();
    for (i, q) in points.iter().enumerate() {
        if i == 0 {
            p.move_to(*q);
        } else {
            p.line_to(*q);
        }
    }
    p.close_path();
    p
}

/// Where an axis-aligned cap cuts: the line through `m` across `normal` (a unit axis), and how
/// far the path must be shortened so that the band ends inside it.
#[derive(Clone, Copy)]
struct Cut {
    m: Point,
    normal: Vec2,
    trim: f64,
}

/// One end of an open subpath: the end point, the unit direction of travel there, and which
/// way is out of the path.
#[derive(Clone, Copy)]
struct End {
    p: Point,
    t: Vec2,
    out: Vec2,
}

/// The round pen in squeezed space, the band it draws and the way back to font units.
pub(crate) struct Pen {
    pub(crate) into: Affine,
    pub(crate) back: Affine,
    /// The band's edges, as signed distances to the right of the path.
    pub(crate) d1: f64,
    pub(crate) d2: f64,
    tolerance: f64,
    /// The directions of the page's level and upright lines.
    axes: [Vec2; 2],
}

impl Pen {
    pub(crate) fn new(style: &StrokeStyle) -> Self {
        let Frame { into, back, diameter, squeeze, axes } = style.frame();
        let half = diameter / 2.0;
        let centre = style.position * half;
        Self { into, back, d1: centre - half, d2: centre + half, tolerance: STROKE_TOLERANCE * squeeze, axes }
    }

    fn half(&self) -> f64 {
        (self.d2 - self.d1) / 2.0
    }

    /// The offset of `seg` at `d` units to its right (the shared pen counts left as positive).
    fn offset(&self, seg: &Bez, d: f64, budget: &mut usize) -> Result<Vec<Bez>, PathOpError> {
        offset_piece(seg, Vec2::new(1.0, 1.0), -d, Fit::Parallel(self.tolerance), budget)
    }

    /// The area between the offsets of `seg` at the band's two edges.
    fn strip(&self, seg: &Bez, budget: &mut usize) -> Result<Option<BezPath>, PathOpError> {
        let near = self.offset(seg, self.d1, budget)?;
        let far = self.offset(seg, self.d2, budget)?;
        let (Some(first), Some(back)) = (near.first(), far.last()) else { return Ok(None) };
        let mut p = BezPath::new();
        p.move_to(first.start());
        for b in &near {
            b.push_to(&mut p);
        }
        p.line_to(back.end());
        for b in far.iter().rev() {
            b.reversed().push_to(&mut p);
        }
        p.close_path();
        Ok(Some(p))
    }

    /// The band of `seg`: one piece in `out`, or for a curve that turns tighter than the band's
    /// edges are from it, the pieces of its [`turn_stretches`] in `folded`. Those cover some of
    /// their area backwards, so each is to be united on its own first.
    fn band(&self, seg: &Bez, out: &mut Vec<BezPath>, folded: &mut Vec<BezPath>, budget: &mut usize) -> Result<(), PathOpError> {
        if let Bez::Cubic(c) = seg
            && [self.d1, self.d2].iter().any(|d| folds(c, Vec2::new(1.0, 1.0), -d))
        {
            for (from, to) in turn_stretches(c) {
                folded.extend(self.strip(&Bez::Cubic(c.subsegment(from..to)), budget)?);
            }
        } else {
            out.extend(self.strip(seg, budget)?);
        }
        Ok(())
    }

    fn closed_pieces(
        &self,
        segs: &[Bez],
        style: &StrokeStyle,
        out: &mut Vec<BezPath>,
        folded: &mut Vec<BezPath>,
        budget: &mut usize,
    ) -> Result<(), PathOpError> {
        for (i, seg) in segs.iter().enumerate() {
            self.band(seg, out, folded, budget)?;
            let next = segs.get(i + 1).or_else(|| segs.first());
            if let Some(next) = next {
                self.join(seg, next, style.join, out);
            }
        }
        Ok(())
    }

    fn open_pieces(
        &self,
        mut segs: Vec<Bez>,
        style: &StrokeStyle,
        out: &mut Vec<BezPath>,
        folded: &mut Vec<BezPath>,
        budget: &mut usize,
    ) -> Result<(), PathOpError> {
        let (Some(first), Some(last)) = (segs.first().copied(), segs.last().copied()) else { return Ok(()) };
        let (Some(t0), Some(t1)) = (first.start_dir(), last.end_dir()) else { return Ok(()) };
        let start = End { p: first.start(), t: t0, out: -t0 };
        let end = End { p: last.end(), t: t1, out: t1 };
        let start_cut = (style.cap_start == Cap::AxisAligned).then(|| self.cut(start, style.cap_axis)).flatten();
        let end_cut = (style.cap_end == Cap::AxisAligned).then(|| self.cut(end, style.cap_axis)).flatten();
        let trim = |cap: Cap, cut: Option<Cut>| match cap {
            Cap::RoundInset => self.half(),
            Cap::AxisAligned => cut.map_or(0.0, |c| c.trim),
            Cap::Butt | Cap::Round | Cap::Square => 0.0,
        };
        let (mut trim_start, mut trim_end) = (trim(style.cap_start, start_cut), trim(style.cap_end, end_cut));
        let length: f64 = segs.iter().map(|s| s.path_seg().arclen(ARCLEN_ACCURACY)).sum();
        if trim_start + trim_end >= length {
            // A path too short for its caps keeps a sliver, shortened from both ends alike.
            let k = 0.999 * length / (trim_start + trim_end);
            trim_start *= k;
            trim_end *= k;
        }
        trim_front(&mut segs, trim_start);
        trim_back(&mut segs, trim_end);
        let tails = self.tails(&segs, style, [start_cut, end_cut]);
        let parts = split_at_tails(&segs, tails);
        for (i, (seg, lines)) in parts.iter().enumerate() {
            let (mut bands, mut folds) = (Vec::new(), Vec::new());
            self.band(seg, &mut bands, &mut folds, budget)?;
            out.extend(bands.into_iter().filter_map(|p| cut_back(p, *lines)));
            folded.extend(folds.into_iter().filter_map(|p| cut_back(p, *lines)));
            if let Some((next, after)) = parts.get(i + 1) {
                let mut wedge = Vec::new();
                self.join(seg, next, style.join, &mut wedge);
                // A corner belongs to a tail when both its sides do.
                let [a, b] = [0, 1].map(|k| lines.get(k).copied().flatten().filter(|_| after.get(k).is_some_and(Option::is_some)));
                out.extend(wedge.into_iter().filter_map(|p| cut_back(p, [a, b])));
            }
        }
        let (Some(first), Some(last)) = (segs.first(), segs.last()) else { return Ok(()) };
        if let Some(t) = first.start_dir() {
            self.cap(End { p: first.start(), t, out: -t }, style.cap_start, start_cut, out);
        }
        if let Some(t) = last.end_dir() {
            self.cap(End { p: last.end(), t, out: t }, style.cap_end, end_cut, out);
        }
        Ok(())
    }

    /// The tails of an open path at its straight ends, start and end: the line that cuts each, and
    /// where it stops (at the start) or begins (at the end), as a segment and a parameter on it.
    fn tails(&self, segs: &[Bez], style: &StrokeStyle, cuts: [Option<Cut>; 2]) -> [Option<Tail>; 2] {
        let [start_cut, end_cut] = cuts;
        let line = |cap: Cap, cut: Option<Cut>, p: Point, out: Vec2| match (cap, cut) {
            (Cap::AxisAligned, Some(c)) => Some(EndLine { through: c.m, normal: if c.normal.dot(out) < 0.0 { -c.normal } else { c.normal } }),
            (Cap::Butt | Cap::AxisAligned, _) => Some(EndLine { through: p, normal: out }),
            (Cap::Round | Cap::Square | Cap::RoundInset, _) => None,
        };
        let at_start = segs.first().and_then(|s| {
            let line = line(style.cap_start, start_cut, s.start(), -s.start_dir()?)?;
            let (i, t) = tail(segs.iter().map(Bez::reversed), line, [-self.d1, -self.d2], self.tolerance)?;
            Some(Tail { line, at: (i, 1.0 - t) })
        });
        let at_end = segs.last().and_then(|s| {
            let line = line(style.cap_end, end_cut, s.end(), s.end_dir()?)?;
            let (i, t) = tail(segs.iter().rev().copied(), line, [self.d1, self.d2], self.tolerance)?;
            Some(Tail { line, at: (segs.len().checked_sub(i + 1)?, t) })
        });
        [at_start, at_end]
    }

    /// The pieces where `a` meets `b`: the outer wedge, and for a round full join the inner
    /// fillet.
    fn join(&self, a: &Bez, b: &Bez, join: Join, out: &mut Vec<BezPath>) {
        let (Some(t0), Some(t1)) = (a.end_dir(), b.start_dir()) else { return };
        let p = a.end();
        let turn = t0.cross(t1).atan2(t0.dot(t1));
        if turn.abs() * self.d2.max(-self.d1) <= JOIN_GAP {
            return;
        }
        let tol = self.tolerance;
        if PI - turn.abs() <= 1e-9 {
            // The path turns back on itself: both sides are outer, and only a round join closes
            // the end.
            if matches!(join, Join::Round | Join::RoundFull) {
                out.push(sector(p, self.d2, right(t0), PI, tol));
                out.push(sector(p, -self.d1, -right(t0), -PI, tol));
            }
            return;
        }
        // A left turn opens a gap on the right of the path, a right turn on the left.
        let (r_out, n0, n1, r_in, m0, m1) = if turn > 0.0 {
            (self.d2, right(t0), right(t1), -self.d1, -right(t0), -right(t1))
        } else {
            (-self.d1, -right(t0), -right(t1), self.d2, right(t0), right(t1))
        };
        if r_out > 0.0 {
            let a0 = p + r_out * n0;
            let a1 = p + r_out * n1;
            match join {
                Join::Miter => match miter_tip(a0, t0, a1, t1, p, r_out) {
                    Some(tip) => out.push(polygon(&[p, a0, tip, a1])),
                    None => out.push(polygon(&[p, a0, a1])),
                },
                Join::Bevel => out.push(polygon(&[p, a0, a1])),
                Join::Round | Join::RoundFull => out.push(sector(p, r_out, n0, turn, tol)),
            }
        }
        if join == Join::RoundFull {
            out.extend(self.fillet(p, t0, turn, r_in, m0, m1));
        }
    }

    /// The fillet that rounds the inner corner of a turn by `turn` radians at `p`: the inner
    /// edges are `r_in` from the path on the side of the normals `m0` and `m1`.
    #[allow(clippy::too_many_arguments)]
    fn fillet(&self, p: Point, t0: Vec2, turn: f64, r_in: f64, m0: Vec2, m1: Vec2) -> Option<BezPath> {
        let rho = self.half();
        let tan = (turn.abs() / 2.0).tan();
        if !(rho > 0.0 && tan.is_finite() && tan <= MAX_FILLET_TAN) {
            return None;
        }
        let corner = p + r_in * (m0 + m1) / (1.0 + turn.cos());
        let k = rho * tan;
        let from = corner - k * t0;
        // The fillet's centre is on the side the path turns toward.
        let toward = if turn > 0.0 { -right(t0) } else { right(t0) };
        let centre = from + rho * toward;
        let mut path = BezPath::new();
        path.move_to(corner);
        path.line_to(from);
        arc_to(&mut path, centre, rho, -toward, turn, self.tolerance);
        path.close_path();
        Some(path)
    }

    /// The cut of an axis-aligned cap at `end`, or `None` (a butt end) when the path ends along
    /// the cut's axis.
    fn cut(&self, end: End, axis: CapAxis) -> Option<Cut> {
        let n = right(end.t);
        let (normal, along) = cut_line(end.t, axis, self.axes);
        let cos = n.dot(along).abs();
        if cos <= 1e-9 {
            return None;
        }
        let slant = n.dot(normal).abs() / cos;
        if slant > MAX_CAP_SLANT {
            return None;
        }
        let m = end.p + (self.d1 + self.d2) / 2.0 * n;
        Some(Cut { m, normal, trim: self.half() * slant })
    }

    fn cap(&self, end: End, cap: Cap, cut: Option<Cut>, out: &mut Vec<BezPath>) {
        let n = right(end.t);
        let a = end.p + self.d1 * n;
        let b = end.p + self.d2 * n;
        match cap {
            Cap::Butt => {}
            Cap::Square | Cap::Round | Cap::RoundInset => {
                let shape = if cap == Cap::Square { CapShape::Square } else { CapShape::Round };
                let mut p = BezPath::new();
                p.move_to(a);
                for piece in cap_edge(a, b, end.out, shape, self.tolerance) {
                    piece.push_to(&mut p);
                }
                p.close_path();
                out.push(p);
            }
            Cap::AxisAligned => {
                let Some(cut) = cut else { return };
                let (Some(sa), Some(sb)) = (to_cut(a, end.out, cut.m, cut.normal), to_cut(b, end.out, cut.m, cut.normal)) else { return };
                out.push(polygon(&[a, b, b + sb.max(0.0) * end.out, a + sa.max(0.0) * end.out]));
            }
        }
    }
}

/// The stretch at one end of an open path whose bands are cut along the line of that end.
#[derive(Clone, Copy)]
struct Tail {
    line: EndLine,
    /// The segment and the parameter on it that bound the stretch.
    at: (usize, f64),
}

/// `segs` split where a tail begins or stops, each part with the lines that cut it: the start's and
/// the end's.
fn split_at_tails(segs: &[Bez], tails: [Option<Tail>; 2]) -> Vec<(Bez, [Option<EndLine>; 2])> {
    let [start, end] = tails;
    let mut out = Vec::with_capacity(segs.len() + 2);
    for (i, seg) in segs.iter().enumerate() {
        let mut at = vec![0.0, 1.0];
        at.extend(tails.iter().flatten().filter(|t| t.at.0 == i && t.at.1 > 1e-6 && t.at.1 < 1.0 - 1e-6).map(|t| t.at.1));
        at.sort_by(f64::total_cmp);
        for w in at.windows(2) {
            let &[from, to] = w else { continue };
            if to <= from {
                continue;
            }
            let middle = (i, 0.5 * (from + to));
            let part = if from == 0.0 && to == 1.0 { *seg } else { Bez::of_seg(seg.path_seg().subsegment(from..to)) };
            out.push((part, [start.filter(|t| middle < t.at).map(|t| t.line), end.filter(|t| middle > t.at).map(|t| t.line)]));
        }
    }
    out
}

/// `piece` behind each of `lines`.
fn cut_back(piece: BezPath, lines: [Option<EndLine>; 2]) -> Option<BezPath> {
    lines.into_iter().flatten().try_fold(piece, |p, line| behind(&p, line))
}

/// Shortens `segs` by `len` units of arc length from the start.
fn trim_front(segs: &mut Vec<Bez>, mut len: f64) {
    while len > 0.0 {
        let Some(first) = segs.first().map(Bez::path_seg) else { return };
        let l = first.arclen(ARCLEN_ACCURACY);
        if len >= l {
            segs.remove(0);
            len -= l;
            continue;
        }
        let t = first.inv_arclen(len, ARCLEN_ACCURACY);
        if let Some(f) = segs.first_mut() {
            *f = Bez::of_seg(first.subsegment(t..1.0));
        }
        return;
    }
}

/// Shortens `segs` by `len` units of arc length from the end.
fn trim_back(segs: &mut Vec<Bez>, mut len: f64) {
    while len > 0.0 {
        let Some(last) = segs.last().map(Bez::path_seg) else { return };
        let l = last.arclen(ARCLEN_ACCURACY);
        if len >= l {
            segs.pop();
            len -= l;
            continue;
        }
        let t = last.inv_arclen(l - len, ARCLEN_ACCURACY);
        if let Some(e) = segs.last_mut() {
            *e = Bez::of_seg(last.subsegment(0.0..t));
        }
        return;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn open(svg: &str) -> BezPath {
        BezPath::from_svg(svg).unwrap()
    }

    fn area(out: &[BezPath]) -> f64 {
        out.iter().map(Shape::area).sum()
    }

    fn covers(out: &[BezPath], x: f64, y: f64) -> bool {
        out.iter().map(|p| p.winding(Point::new(x, y))).sum::<i32>() != 0
    }

    fn style(width: f64, join: Join, cap: Cap) -> StrokeStyle {
        StrokeStyle { join, cap_start: cap, cap_end: cap, ..StrokeStyle::new(width) }
    }

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    /// A 100-unit square, counter-clockwise.
    fn square() -> BezPath {
        open("M0,0 L100,0 L100,100 L0,100 Z")
    }

    #[test]
    fn caps_on_an_open_line() {
        let line = open("M0,0 L100,0");
        let q = PI * 100.0; // a disc of radius 10
        let cases = [(Cap::Butt, 2000.0), (Cap::Square, 2400.0), (Cap::Round, 2000.0 + q), (Cap::RoundInset, 1600.0 + q)];
        for (cap, want) in cases {
            let out = stroke_outline(&line, &style(20.0, Join::Miter, cap)).unwrap();
            assert!(near(area(&out), want, 1.0), "{cap:?}: {}", area(&out));
        }
        // Round inset ends at the end nodes; round reaches beyond them.
        let inset = stroke_outline(&line, &style(20.0, Join::Miter, Cap::RoundInset)).unwrap();
        assert!(covers(&inset, 1.0, 0.0) && !covers(&inset, -1.0, 0.0) && !covers(&inset, 101.0, 0.0));
        let round = stroke_outline(&line, &style(20.0, Join::Miter, Cap::Round)).unwrap();
        assert!(covers(&round, -9.0, 0.0) && covers(&round, 109.0, 0.0));
    }

    #[test]
    fn an_axis_aligned_cap_cuts_along_the_nearer_axis() {
        // Rising at 1 in 2: the butt cut is nearer vertical, so both ends are cut vertically
        // through the end nodes and the band is a parallelogram 100 units wide.
        let line = open("M0,0 L100,50");
        let out = stroke_outline(&line, &style(20.0, Join::Miter, Cap::AxisAligned)).unwrap();
        let want = 100.0 * 20.0 * 5f64.sqrt() / 2.0;
        assert!(near(area(&out), want, 1.0), "{}", area(&out));
        let bbox = out.iter().map(Shape::bounding_box).reduce(|a, b| a.union(b)).unwrap();
        assert!(near(bbox.x0, 0.0, 0.01) && near(bbox.x1, 100.0, 0.01), "{bbox:?}");
        // Forcing the X axis cuts horizontally instead: the band now ends at y = 0 and y = 50.
        let forced = StrokeStyle { cap_axis: CapAxis::X, ..style(20.0, Join::Miter, Cap::AxisAligned) };
        let out = stroke_outline(&line, &forced).unwrap();
        let bbox = out.iter().map(Shape::bounding_box).reduce(|a, b| a.union(b)).unwrap();
        assert!(near(bbox.y0, 0.0, 0.01) && near(bbox.y1, 50.0, 0.01), "{bbox:?}");
        // A horizontal line has a vertical butt cut already: axis-aligned is butt.
        let flat = stroke_outline(&open("M0,0 L100,0"), &style(20.0, Join::Miter, Cap::AxisAligned)).unwrap();
        assert!(near(area(&flat), 2000.0, 0.5));
    }

    #[test]
    fn joins_on_an_open_corner() {
        // East then north: the corner's outer side is the lower right.
        let corner = open("M0,0 L100,0 L100,100");
        let quarter = PI * 100.0 / 4.0;
        let cases = [(Join::Miter, 4000.0), (Join::Bevel, 3950.0), (Join::Round, 3900.0 + quarter), (Join::RoundFull, 4000.0)];
        for (join, want) in cases {
            let out = stroke_outline(&corner, &style(20.0, join, Cap::Butt)).unwrap();
            assert!(near(area(&out), want, 1.0), "{join:?}: {}", area(&out));
        }
        let miter = stroke_outline(&corner, &style(20.0, Join::Miter, Cap::Butt)).unwrap();
        assert!(covers(&miter, 109.0, -9.0));
        let round = stroke_outline(&corner, &style(20.0, Join::Round, Cap::Butt)).unwrap();
        assert!(!covers(&round, 109.0, -9.0) && covers(&round, 105.0, -5.0));
        // Round full also rounds the inner corner: a fillet of radius 10 around (80, 20).
        let full = stroke_outline(&corner, &style(20.0, Join::RoundFull, Cap::Butt)).unwrap();
        assert!(covers(&full, 89.0, 11.0) && !covers(&round, 89.0, 11.0));
    }

    #[test]
    fn joins_and_caps_on_a_closed_path() {
        let quarter = PI * 100.0 / 4.0;
        let cases = [(Join::Miter, 8000.0), (Join::Bevel, 7800.0), (Join::Round, 8000.0 - 4.0 * (100.0 - quarter)), (Join::RoundFull, 8000.0)];
        for (join, want) in cases {
            // Caps do not apply to a closed path.
            for cap in Cap::ALL {
                let out = stroke_outline(&square(), &style(20.0, join, cap)).unwrap();
                assert!(near(area(&out), want, 1.0), "{join:?} {cap:?}: {}", area(&out));
                assert!(!covers(&out, 50.0, 50.0), "a closed stroke is a ring");
            }
        }
        let full = stroke_outline(&square(), &style(20.0, Join::RoundFull, Cap::Butt)).unwrap();
        assert!(covers(&full, 11.0, 11.0), "the inner corners are round");
        let round = stroke_outline(&square(), &style(20.0, Join::Round, Cap::Butt)).unwrap();
        assert!(!covers(&round, 11.0, 11.0));
    }

    #[test]
    fn a_turn_just_before_a_straight_end_leaves_no_spike() {
        // The last nodes lie much closer together than the stroke is thick, after a turn to either
        // side, in one step and in several, and as a curve.
        for svg in [
            "M0,0 L300,0 L303,2",
            "M0,0 L300,0 L303,-2",
            "M0,0 L300,0 L304,1 L307,4 L308,7",
            "M0,0 C100,40 200,0 300,0 C302,0 304,1 305,3",
            "M0,0 L40,0 L43,2",
        ] {
            let path = open(svg);
            for path in [path.clone(), path.reverse_subpaths()] {
                let segs: Vec<Bez> = path.segments().map(Bez::of_seg).collect();
                let (t0, t1) = (segs[0].start_dir().unwrap(), segs[segs.len() - 1].end_dir().unwrap());
                for position in [0.0, 1.0, -1.0] {
                    let out = stroke_outline(&path, &StrokeStyle { position, ..StrokeStyle::new(60.0) }).unwrap();
                    for (p, t, away) in [(segs[0].start(), t0, -t0), (segs[segs.len() - 1].end(), t1, t1)] {
                        // The place a little inside the end is covered, and nothing beyond its line.
                        let inside = p + right(t) * position * 30.0 - away * 0.5;
                        assert!(covers(&out, inside.x, inside.y), "{svg} {position}: {inside:?}");
                        for (i, j) in (1..12).flat_map(|i| (-12..=12).map(move |j| (i, j))) {
                            let q = p + away * (f64::from(i) * 3.0 - 2.0) + right(away) * (f64::from(j) * 5.0);
                            assert!(!covers(&out, q.x, q.y), "{svg} {position}: {q:?} is beyond {p:?}");
                        }
                    }
                }
            }
        }
        // Along an axis: the last piece leans less than the one before, whose edge would pass x = 120.
        let out = stroke_outline(&open("M0,0 L100,173 L120,186.5"), &style(60.0, Join::Miter, Cap::AxisAligned)).unwrap();
        let bbox = out.iter().map(Shape::bounding_box).reduce(|a, b| a.union(b)).unwrap();
        assert!(near(bbox.x1, 120.0, 0.01) && near(bbox.y0, 0.0, 0.01), "{bbox:?}");
    }

    #[test]
    fn an_end_cuts_only_the_path_just_before_it() {
        // The path begins as an upright in front of its own end.
        let out = stroke_outline(&open("M130,-80 L130,80 L0,80 L0,0 L100,0 L103,2"), &StrokeStyle::new(20.0)).unwrap();
        assert!(covers(&out, 130.0, 0.0) && covers(&out, 130.0, 9.0) && covers(&out, 98.0, 0.0));
        // A foot at a right angle is part of the drawing.
        let foot = open("M0,0 L300,0 L300,10");
        let out = stroke_outline(&foot, &StrokeStyle::new(60.0)).unwrap();
        assert!(covers(&out, 290.0, 25.0) && covers(&out, 325.0, 5.0));
    }

    #[test]
    fn position_moves_the_band_to_one_side() {
        // The square runs counter-clockwise, so its right side is the outside.
        let at = |position: f64| StrokeStyle { position, ..StrokeStyle::new(20.0) };
        let outside = stroke_outline(&square(), &at(1.0)).unwrap();
        assert!(near(area(&outside), 140.0 * 140.0 - 10_000.0, 1.0), "{}", area(&outside));
        assert!(covers(&outside, -15.0, 50.0) && !covers(&outside, 5.0, 50.0));
        let inside = stroke_outline(&square(), &at(-1.0)).unwrap();
        assert!(near(area(&inside), 10_000.0 - 60.0 * 60.0, 1.0), "{}", area(&inside));
        // An open line moves to its right (down) as well.
        let line = stroke_outline(&open("M0,0 L100,0"), &at(0.5)).unwrap();
        assert!(covers(&line, 50.0, -14.0) && !covers(&line, 50.0, 6.0));
        assert!(near(area(&line), 2000.0, 0.5));
    }

    #[test]
    fn height_and_fill() {
        // Width is the pen's horizontal size: a horizontal line is as thick as the height.
        let pen = StrokeStyle { height: 20.0, ..StrokeStyle::new(40.0) };
        assert!(near(area(&stroke_outline(&open("M0,0 L100,0"), &pen).unwrap()), 2000.0, 0.5));
        assert!(near(area(&stroke_outline(&open("M0,0 L0,100"), &pen).unwrap()), 4000.0, 0.5));
        let filled = StrokeStyle { fill: true, ..StrokeStyle::new(20.0) };
        let out = stroke_outline(&square(), &filled).unwrap();
        assert!(near(area(&out), 120.0 * 120.0, 1.0) && covers(&out, 50.0, 50.0));
    }

    #[test]
    fn curves_are_offset() {
        // A half circle of radius 50 drawn as two cubics, stroked 20 wide: half an annulus.
        let k = 50.0 * 0.552_284_75;
        let arc = open(&format!("M0,0 C0,{k} {},50 50,50 C{},50 100,{k} 100,0", 50.0 - k, 50.0 + k));
        let out = stroke_outline(&arc, &StrokeStyle::new(20.0)).unwrap();
        let want = PI * (60.0 * 60.0 - 40.0 * 40.0) / 2.0;
        assert!(near(area(&out), want, want * 0.01), "{} vs {want}", area(&out));
    }

    #[test]
    fn a_curve_tighter_than_the_stroke_has_no_hole() {
        // A circle of radius 5 stroked 40 wide is a disc of radius 25, round pen or not.
        let k = 5.0 * 0.552_284_75;
        let circle = open(&format!("M5,0 C5,{k} {k},5 0,5 C-{k},5 -5,{k} -5,0 C-5,-{k} -{k},-5 0,-5 C{k},-5 5,-{k} 5,0 Z"));
        for path in [circle.clone(), circle.reverse_subpaths()] {
            let out = stroke_outline(&path, &StrokeStyle::new(40.0)).unwrap();
            assert!(near(area(&out), PI * 625.0, 20.0), "{}", area(&out));
            for (x, y) in [(0.0, 0.0), (10.0, 0.0), (0.0, -14.0), (-24.0, 0.0)] {
                assert!(covers(&out, x, y), "({x}, {y})");
            }
        }
        // One curve that turns by more than half a circle.
        let hook = open("M0,0 C40,0 40,30 10,10");
        let out = stroke_outline(&hook, &StrokeStyle::new(60.0)).unwrap();
        for t in 1..10 {
            let p = CubicBez::new((0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (10.0, 10.0)).eval(f64::from(t) / 10.0);
            assert!(covers(&out, p.x, p.y), "{p:?}");
        }
    }

    #[test]
    fn a_corner_is_one_contour_without_leftovers() {
        // The bands and the wedge all meet at the node, inside the stroke.
        for join in [Join::Miter, Join::Bevel] {
            let out = stroke_outline(&open("M100,100 L400,500 L700,300"), &style(40.0, join, Cap::Butt)).unwrap();
            assert_eq!(out.len(), 1, "{join:?}: {out:?}");
        }
    }

    #[test]
    fn a_straight_curve_that_goes_past_its_end_is_stroked_all_the_way() {
        // Out to about x = 166 and back to 100.
        let path = open("M0,0 C200,0 200,0 100,0");
        let out = stroke_outline(&path, &StrokeStyle::new(20.0)).unwrap();
        let far = CubicBez::new((0.0, 0.0), (200.0, 0.0), (200.0, 0.0), (100.0, 0.0));
        let reach = (0..=1000).map(|t| far.eval(f64::from(t) / 1000.0).x).fold(0.0, f64::max);
        assert!(reach > 150.0 && near(area(&out), reach * 20.0, 1.0), "{} for {reach}", area(&out));
    }

    #[test]
    fn bad_styles_and_paths_are_errors() {
        let line = open("M0,0 L100,0");
        for bad in [
            StrokeStyle::new(0.0),
            StrokeStyle::new(f64::NAN),
            StrokeStyle::new(MAX_STROKE_WIDTH * 2.0),
            StrokeStyle { height: 0.01, ..StrokeStyle::new(100.0) },
            StrokeStyle { position: 1.5, ..StrokeStyle::new(10.0) },
        ] {
            assert!(stroke_outline(&line, &bad).is_err(), "{bad:?}");
        }
        let far = open("M0,0 L1e9,0");
        assert!(stroke_outline(&far, &StrokeStyle::new(10.0)).is_err());
        // A path without length draws nothing.
        assert!(stroke_outline(&open("M5,5 L5,5"), &StrokeStyle::new(10.0)).unwrap().is_empty());
    }

    #[test]
    fn stored_positions_follow_the_format_version() {
        for (stored, v, want) in [(0.0, 3, 1.0), (0.5, 3, 0.0), (1.0, 3, -1.0), (-1.0, 4, -1.0), (0.25, 4, 0.25)] {
            assert_eq!(position_from_stored(stored, v), want);
            assert_eq!(position_to_stored(want, v), stored);
        }
        for j in Join::ALL {
            assert_eq!(Join::from_code(j.code()), Some(j));
            assert_eq!(Join::from_name(j.name()), Some(j));
        }
        for c in Cap::ALL {
            assert_eq!(Cap::from_code(c.code()), Some(c));
            assert_eq!(Cap::from_name(c.name()), Some(c));
        }
    }
    /// A square cap only adds to the butt-ended stroke.
    #[test]
    fn a_square_cap_keeps_everything_a_butt_end_covers() {
        for svg in ["M317,4 C411,-10 502,49 532,169 L518,176", "M349,58 C466,-10 553,56 590,169 L521,192"] {
            let path = open(svg);
            let butt = stroke_outline(&path, &style(60.0, Join::Miter, Cap::Butt)).unwrap();
            let square = stroke_outline(&path, &style(60.0, Join::Miter, Cap::Square)).unwrap();
            let mut missing = Vec::new();
            for i in 0..80 {
                for j in 0..60 {
                    let (x, y) = (260.0 + f64::from(i) * 5.0, -60.0 + f64::from(j) * 5.0);
                    if covers(&butt, x, y) && !covers(&square, x, y) {
                        missing.push((x, y));
                    }
                }
            }
            assert!(missing.is_empty(), "{svg}: square lacks {missing:?}");
        }
    }
}
