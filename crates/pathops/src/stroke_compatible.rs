//! Strokes with the same points in several sources (`docs/spec/03a-edit-view-drawing.md` § 17):
//! the form a variable font needs, and Expand Outline when it keeps masters compatible.
//!
//! The same path, taken from every source, is stroked by one plan:
//!
//! - each segment is split at equal parameters into the number of parts the source that needs the
//!   most takes to stay within [`STROKE_TOLERANCE`] (at most [`MAX_SPLITS`]);
//! - each band, corner, cap and fill is its own contour, with a fixed number of points for its
//!   join or cap style, and it stays when it covers nothing;
//! - a corner that turns left in one source and right in another has a wedge for each side, and
//!   each source draws one of them at the node.
//!
//! A flat nib has a plan of its own ([`crate::nib`]).
//!
//! The contours overlap and are not united: their union is the stroke [`crate::stroke_outline`]
//! draws. Each is wound counter-clockwise by construction, in every source alike, so the overlaps
//! fill under the nonzero rule. Each ends with a segment that returns to its start.

use std::f64::consts::PI;

use glyphcraft_geom::{Affine, BezPath, CubicBez, Line, ParamCurve, ParamCurveNearest, PathEl, Point, QuadBez, Shape, Vec2};
use kurbo::{ParamCurveArclen, PathSeg};

use crate::nib::{FlatNib, Frame, Tip, sweep};
use crate::stroke::{
    ARCLEN_ACCURACY, Cap, JOIN_GAP, Join, MAX_CAP_SLANT, MAX_FILLET_TAN, MAX_STROKE_SEGMENTS, MAX_STROKE_WIDTH, STROKE_TOLERANCE, StrokeStyle, right,
    straighten,
};
use crate::stroker::{Bez, cut_line, fit, miter_tip, tangent, to_cut};
use glyphcraft_geom::width_law::Span;

use crate::thickness::{Widths, check_spans, scaled, turned};
use crate::{MAX_SEGMENTS, PathOpError, check};

/// Most sources one stroke is built for at once.
pub const MAX_STROKE_SOURCES: usize = 256;
/// Most segments over all sources together.
pub const MAX_STROKE_SOURCE_SEGMENTS: usize = 100_000;
/// Most parts one segment is split into. A segment that bends more tightly than half the stroke
/// width has an offset no number of parts follows.
pub const MAX_SPLITS: usize = 32;

/// Points of an edge part its cubic is compared with.
const SAMPLES: usize = 8;
/// Step of the numeric derivative of an edge of changing width, in curve parameter.
const DERIV_STEP: f64 = 1e-4;

/// One source of a stroke: the path as that master or layer draws it.
#[derive(Clone, Copy, Debug)]
pub struct StrokeSource<'a> {
    pub path: &'a BezPath,
    pub style: StrokeStyle,
    /// The nodes' own widths, as [`crate::thickness::stroke_outline_widths`] takes them; empty
    /// for a path without any.
    pub widths: &'a [Option<Widths>],
    /// How the stroke changes over each segment, as [`crate::thickness::stroke_outline_spans`] takes it; empty without.
    pub spans: &'a [Option<Span>],
}

/// The stroke of every source as contours with the same elements: entry `i` belongs to
/// `sources[i]`, and contour `c` of every entry has the same element types.
///
/// The paths must have the same subpaths, closed alike, with the same number of segments; a line
/// in one source may be a curve in another. Joins, caps and fill must agree. Widths, heights,
/// positions, cap axes and node widths may differ.
pub fn stroke_outlines_compatible(sources: &[StrokeSource<'_>]) -> Result<Vec<Vec<BezPath>>, PathOpError> {
    let Some(first) = sources.first() else { return Ok(Vec::new()) };
    if sources.len() > MAX_STROKE_SOURCES {
        return Err(invalid(format!("a stroke is built for at most {MAX_STROKE_SOURCES} sources at once, got {}", sources.len())));
    }
    if sources.iter().any(|s| s.style.pen.is_some()) {
        let mut moved = Vec::with_capacity(sources.len());
        for source in sources {
            source.style.check()?;
            let (into, back, style) = source.style.without_pen().unwrap_or((Affine::IDENTITY, Affine::IDENTITY, source.style));
            moved.push((into * source.path, back, style));
        }
        let plain: Vec<StrokeSource<'_>> = moved
            .iter()
            .zip(sources)
            .map(|((path, _, style), source)| StrokeSource { path, style: *style, widths: source.widths, spans: source.spans })
            .collect();
        let drawn = stroke_outlines_compatible(&plain)?;
        return Ok(drawn.into_iter().zip(&moved).map(|(paths, (_, back, _))| paths.into_iter().map(|p| *back * p).collect()).collect());
    }
    let variable = sources.iter().any(|s| s.widths.iter().any(Option::is_some));
    let flat = first.style.tip == Tip::Flat;
    let mut parsed = Vec::with_capacity(sources.len());
    let mut total = 0usize;
    for source in sources {
        source.style.check()?;
        check_spans(source.spans)?;
        let (a, b) = (&source.style, &first.style);
        if (a.tip == Tip::Flat) != flat {
            return Err(invalid("the nib is oval in one source and flat in another"));
        }
        if flat && variable {
            return Err(invalid("a flat nib cannot have widths of its own at nodes in several sources"));
        }
        if !flat && a.join != b.join {
            return Err(invalid("the stroke joins differ between the sources"));
        }
        if !flat && (a.cap_start != b.cap_start || a.cap_end != b.cap_end) {
            return Err(invalid("the stroke caps differ between the sources"));
        }
        if a.fill != b.fill {
            return Err(invalid("the stroke fill differs between the sources"));
        }
        // The stroke of changing width has a round pen unless its nib is turned, no inner fillet and three caps.
        let uniform_only = (a.height != a.width && a.angle == 0.0)
            || a.join == Join::RoundFull
            || [a.cap_start, a.cap_end].iter().any(|c| matches!(c, Cap::RoundInset | Cap::AxisAligned));
        if variable && uniform_only && !source.widths.iter().any(Option::is_some) {
            return Err(invalid(
                "only some sources have node widths, and the others use a height, join or cap that a stroke of changing width has not",
            ));
        }
        for v in source.widths.iter().flatten().flatten() {
            if !(v.is_finite() && (0.0..=MAX_STROKE_WIDTH).contains(v)) {
                return Err(invalid(format!("a node's stroke width must be from 0 to {MAX_STROKE_WIDTH}, got {v}")));
            }
        }
        let subpaths = parse(source.path)?;
        total += subpaths.iter().map(|s| s.segs.len()).sum::<usize>();
        if total > MAX_STROKE_SOURCE_SEGMENTS {
            return Err(PathOpError::TooManySegments(total));
        }
        parsed.push(subpaths);
    }
    let shape = |p: &Vec<Subpath>| p.iter().map(|s| (s.closed, s.segs.len())).collect::<Vec<_>>();
    if let Some(one) = parsed.first().map(shape)
        && parsed.iter().any(|p| shape(p) != one)
    {
        return Err(invalid("the paths do not have the same segments in every source"));
    }
    let mut out = Contours { sources: vec![Vec::new(); sources.len()], segments: 0 };
    let subpaths = parsed.first().map_or(0, Vec::len);
    for k in 0..subpaths {
        let subs: Vec<&Subpath> = parsed.iter().filter_map(|p| p.get(k)).collect();
        stroke_subpath(sources, &subs, variable, &mut out)?;
    }
    Ok(out.sources)
}

fn invalid(message: impl Into<String>) -> PathOpError {
    PathOpError::Invalid(message.into())
}

/// The contours made so far, per source.
struct Contours {
    sources: Vec<Vec<BezPath>>,
    segments: usize,
}

impl Contours {
    /// Adds one contour: `pieces[i]` is source `i`'s, mapped to font units by `back[i]`.
    fn add(&mut self, pieces: Vec<Vec<Bez>>, back: &[Affine]) -> Result<(), PathOpError> {
        for ((out, piece), back) in self.sources.iter_mut().zip(pieces).zip(back) {
            self.segments += piece.len();
            if self.segments > MAX_SEGMENTS {
                return Err(PathOpError::TooManySegments(self.segments));
            }
            let Some(first) = piece.first() else { continue };
            let mut path = BezPath::new();
            path.move_to(first.start());
            for b in &piece {
                b.push_to(&mut path);
            }
            path.close_path();
            let path = *back * path;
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
            }
            out.push(path);
        }
        Ok(())
    }
}

/// One subpath of a source: its segments as they are, with the index of the on-curve points at
/// their two ends (the index into the node widths).
struct Subpath {
    start: Point,
    start_knot: usize,
    segs: Vec<(PathSeg, usize, usize)>,
    closed: bool,
}

fn parse(path: &BezPath) -> Result<Vec<Subpath>, PathOpError> {
    let mut out: Vec<Subpath> = Vec::new();
    let mut current: Option<Subpath> = None;
    let (mut last, mut last_knot, mut knot, mut count) = (Point::ZERO, 0usize, 0usize, 0usize);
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
                current = Some(Subpath { start: p, start_knot: knot, segs: Vec::new(), closed: false });
                (last, last_knot) = (p, knot);
                knot += 1;
                continue;
            }
            PathEl::LineTo(p) => PathSeg::Line(Line::new(last, p)),
            PathEl::QuadTo(a, p) => PathSeg::Quad(QuadBez::new(last, a, p)),
            PathEl::CurveTo(a, b, p) => PathSeg::Cubic(CubicBez::new(last, a, b, p)),
            PathEl::ClosePath => {
                if let Some(mut sub) = current.take() {
                    sub.closed = true;
                    (last, last_knot) = (sub.start, sub.start_knot);
                    out.push(sub);
                }
                continue;
            }
        };
        count += 1;
        if count > MAX_STROKE_SEGMENTS {
            return Err(PathOpError::TooManySegments(count));
        }
        if let Some(sub) = current.as_mut() {
            sub.segs.push((seg, last_knot, knot));
        }
        (last, last_knot) = (seg.end(), knot);
        knot += 1;
    }
    out.extend(current);
    Ok(out)
}

/// The end of the last segment of `sub`, and its knot.
fn end_of(sub: &Subpath) -> (Point, usize) {
    sub.segs.last().map_or((sub.start, sub.start_knot), |(s, _, k)| (s.end(), *k))
}

/// One segment as one source strokes it, in that source's pen space.
#[derive(Clone, Copy)]
struct Seg {
    c: CubicBez,
    line: bool,
    /// The unit directions of travel at the two ends.
    t0: Vec2,
    t1: Vec2,
    /// The band's edges at the two ends, as distances to the right of the path.
    from: [f64; 2],
    to: [f64; 2],
    /// The degrees the line across the path is turned by at the two ends.
    angle: [f64; 2],
    span: Option<Span>,
}

impl Seg {
    /// The distance of the edge `side` at `t`, to the right of the path, and the angle there.
    fn edge(&self, side: usize, t: f64) -> (f64, f64) {
        if let Some(span) = self.span {
            let station = span.at(t);
            let [l, r] = station.sides;
            return (if side == 0 { -l } else { r }, station.angle);
        }
        let (a, b) = (self.from.get(side).copied().unwrap_or(0.0), self.to.get(side).copied().unwrap_or(0.0));
        (a + (b - a) * t, 0.0)
    }
}

/// One source's pen and segments.
struct Source {
    back: Affine,
    tolerance: f64,
    segs: Vec<Seg>,
    /// Where an axis-aligned cap cuts at the start and the end: a point of the line and its
    /// normal, taken at the path's own ends; `None` for a butt end.
    cuts: [Option<(Point, Vec2)>; 2],
}

fn line_cubic(a: Point, b: Point) -> CubicBez {
    CubicBez::new(a, a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b)
}

fn point_like(c: &CubicBez) -> bool {
    c.p0 == c.p1 && c.p0 == c.p2 && c.p0 == c.p3
}

fn stroke_subpath(sources: &[StrokeSource<'_>], subs: &[&Subpath], variable: bool, out: &mut Contours) -> Result<(), PathOpError> {
    let Some(closed) = subs.first().map(|s| s.closed) else { return Ok(()) };
    // The closing line exists in every source when any source needs it.
    let closing = closed && subs.iter().any(|s| end_of(s).0 != s.start);
    let raw: Vec<Vec<(PathSeg, usize, usize)>> = subs
        .iter()
        .map(|s| {
            let mut segs = s.segs.clone();
            if closing {
                let (end, knot) = end_of(s);
                segs.push((PathSeg::Line(Line::new(end, s.start)), knot, s.start_knot));
            }
            segs
        })
        .collect();
    // A segment without length in every source draws nothing; in only some, it stays.
    let length = |s: &PathSeg| {
        let c = s.to_cubic();
        !point_like(&c)
    };
    let count = raw.first().map_or(0, Vec::len);
    let kept: Vec<usize> = (0..count).filter(|&i| raw.iter().any(|r| r.get(i).is_some_and(|(s, _, _)| length(s)))).collect();
    if kept.is_empty() {
        return Ok(());
    }

    let Some(style) = sources.first().map(|s| s.style) else { return Ok(()) };
    if style.tip == Tip::Flat {
        let page = vec![Affine::IDENTITY; sources.len()];
        let pieces = |r: &Vec<(PathSeg, usize, usize)>| kept.iter().filter_map(|&i| r.get(i).map(|(seg, _, _)| one_piece(*seg))).collect();
        let paths: Vec<Vec<Bez>> = raw.iter().map(pieces).collect();
        // A flat nib looks the same after a half turn: its corners go with the nearest ones of the first source.
        let near = |angle: f64| style.angle + (angle - style.angle + 90.0).rem_euclid(180.0) - 90.0;
        let nibs: Vec<FlatNib> = sources.iter().map(|s| FlatNib::new(&StrokeStyle { angle: near(s.style.angle), ..s.style })).collect();
        for contour in sweep(&paths, &nibs) {
            out.add(contour, &page)?;
        }
        if closed && style.fill {
            out.add(fill_pieces(&raw, &kept), &page)?;
        }
        return Ok(());
    }

    let mut list = Vec::with_capacity(sources.len());
    for (source, raw) in sources.iter().zip(&raw) {
        list.push(prepare(source, raw, &kept, closed, variable)?);
    }
    // A segment is drawn with straight edges only when it is a line in every source.
    let straight: Vec<bool> = (0..kept.len()).map(|i| list.iter().all(|s| s.segs.get(i).is_some_and(|g| g.line && g.from == g.to))).collect();
    let back: Vec<Affine> = list.iter().map(|s| s.back).collect();

    let n = kept.len();
    for i in 0..n {
        let line = straight.get(i) == Some(&true);
        let parts = if line { 1 } else { splits(&list, i) };
        let pieces = list.iter().map(|s| s.segs.get(i).map_or_else(Vec::new, |g| band(g, parts, line))).collect();
        out.add(pieces, &back)?;
        let next = if i + 1 < n { Some(i + 1) } else { closed.then_some(0) };
        if let Some(next) = next {
            join(&list, i, next, style.join, variable, &back, out)?;
        }
    }
    if !closed {
        for (at_end, cap) in [(false, style.cap_start), (true, style.cap_end)] {
            let none = cap == Cap::Butt || (variable && matches!(cap, Cap::RoundInset | Cap::AxisAligned));
            if none {
                continue;
            }
            let pieces = list
                .iter()
                .map(|s| {
                    let [start, end] = s.cuts;
                    let (g, cut) = if at_end { (s.segs.last(), end) } else { (s.segs.first(), start) };
                    g.map_or_else(Vec::new, |g| cap_piece(g, at_end, cap, cut))
                })
                .collect();
            out.add(pieces, &back)?;
        }
    }
    if closed && style.fill {
        out.add(fill_pieces(&raw, &kept), &vec![Affine::IDENTITY; sources.len()])?;
    }
    Ok(())
}

/// `seg` as one piece: a straight curve that runs past its ends and back is the line between them.
fn one_piece(seg: PathSeg) -> Bez {
    match straighten(seg, STROKE_TOLERANCE).as_slice() {
        [Bez::Cubic(c)] => Bez::Cubic(*c),
        _ => Bez::Line(seg.start(), seg.end()),
    }
}

/// The closed path itself, counter-clockwise, as each source draws it.
fn fill_pieces(raw: &[Vec<(PathSeg, usize, usize)>], kept: &[usize]) -> Vec<Vec<Bez>> {
    let straight_raw: Vec<bool> = kept.iter().map(|&i| raw.iter().all(|r| matches!(r.get(i), Some((PathSeg::Line(_), _, _))))).collect();
    let mut pieces: Vec<Vec<Bez>> = raw
        .iter()
        .map(|r| {
            kept.iter()
                .zip(&straight_raw)
                .filter_map(|(&i, &line)| {
                    let (s, _, _) = r.get(i)?;
                    Some(if line { Bez::Line(s.start(), s.end()) } else { Bez::Cubic(s.to_cubic()) })
                })
                .collect()
        })
        .collect();
    // The first source's direction decides for all, so that points keep corresponding.
    let area: f64 = pieces.first().map_or(0.0, |p| {
        let mut path = BezPath::new();
        if let Some(first) = p.first() {
            path.move_to(first.start());
            p.iter().for_each(|b| b.push_to(&mut path));
            path.close_path();
        }
        path.area()
    });
    if area < 0.0 {
        pieces = pieces.iter().map(|p| reversed(p)).collect();
    }
    pieces
}

fn reversed(piece: &[Bez]) -> Vec<Bez> {
    piece.iter().rev().map(Bez::reversed).collect()
}

/// Source `source`'s segments `kept` of `raw`, in its pen space, with the ends of an open path
/// shortened for its caps.
fn prepare(source: &StrokeSource<'_>, raw: &[(PathSeg, usize, usize)], kept: &[usize], closed: bool, variable: bool) -> Result<Source, PathOpError> {
    let style = &source.style;
    // The pen: round, in a space squeezed along the longer axis of an elliptical one.
    let Frame { into, back, diameter, squeeze, axes } = if variable { style.frame_of_widths() } else { style.frame() };
    let tolerance = STROKE_TOLERANCE * squeeze;
    let half = diameter / 2.0;
    // Widths are stated in the page's units, for the nib's whole width.
    let share = diameter / style.width;
    let default = [half * (style.position - 1.0), half * (style.position + 1.0)];
    let edges = |knot: usize| source.widths.get(knot).copied().flatten().map_or(default, |[l, r]| [-l * share, r * share]);

    let mut curves = Vec::with_capacity(kept.len());
    for &i in kept {
        let Some(&(seg, a, b)) = raw.get(i) else { continue };
        let seg = into * seg;
        // Every source draws a segment as one piece, so a straight curve that runs past its ends and
        // back is the line between them here.
        let (c, line) = match straighten(seg, tolerance).as_slice() {
            [Bez::Cubic(c)] => (*c, false),
            _ => (line_cubic(seg.start(), seg.end()), true),
        };
        curves.push((c, line, edges(a), edges(b), source.spans.get(b).copied().flatten().map(|s| scaled(s, share))));
    }

    // The part of each segment that is left after the ends are shortened.
    let lengths: Vec<f64> = curves.iter().map(|(c, ..)| c.arclen(ARCLEN_ACCURACY)).collect();
    let total: f64 = lengths.iter().sum();
    let (mut lo, mut hi) = (0.0, total);
    let mut cuts = [None, None];
    if !closed && !variable && total > 0.0 {
        let first = curves.iter().find_map(|(c, _, from, ..)| Some((c.p0, tangent(c, 0.0)?, *from)));
        let last = curves.iter().rev().find_map(|(c, _, _, to, _)| Some((c.p3, tangent(c, 1.0)?, *to)));
        let mut trims = [0.0; 2];
        for (((trim, cut), cap), end) in trims.iter_mut().zip(cuts.iter_mut()).zip([style.cap_start, style.cap_end]).zip([first, last]) {
            *trim = match cap {
                Cap::RoundInset => half,
                Cap::AxisAligned => {
                    match end.and_then(|(p, t, [d1, d2])| slant(t, style, axes).map(|(normal, s)| (p + right(t) * ((d1 + d2) / 2.0), normal, s))) {
                        Some((m, normal, s)) => {
                            *cut = Some((m, normal));
                            half * s
                        }
                        None => 0.0,
                    }
                }
                Cap::Butt | Cap::Round | Cap::Square => 0.0,
            };
        }
        let [mut a, mut b] = trims;
        if a + b >= total {
            let k = 0.999 * total / (a + b);
            (a, b) = (a * k, b * k);
        }
        (lo, hi) = (a, total - b);
    }
    let mut at = 0.0;
    let mut ranges: Vec<Option<(f64, f64)>> = Vec::with_capacity(curves.len());
    for ((c, ..), len) in curves.iter().zip(&lengths) {
        let (s, e) = (at, at + len);
        at = e;
        let inside = if *len > 0.0 { e > lo && s < hi } else { s >= lo && s <= hi };
        ranges.push(inside.then(|| {
            let u0 = if s < lo { c.inv_arclen(lo - s, ARCLEN_ACCURACY) } else { 0.0 };
            let u1 = if e > hi { c.inv_arclen(hi - s, ARCLEN_ACCURACY) } else { 1.0 };
            (u0, u1)
        }));
    }
    for ((c, ..), range) in curves.iter_mut().zip(&ranges) {
        if let Some((u0, u1)) = *range
            && (u0 > 0.0 || u1 < 1.0)
        {
            *c = c.subsegment(u0..u1.max(u0));
        }
    }
    // A segment cut away whole shrinks to the point where the stroke now starts or ends.
    let first = ranges.iter().position(Option::is_some);
    if let Some(first) = first {
        let (head, tail) =
            (curves.get(first).map(|(c, ..)| c.p0), ranges.iter().rposition(Option::is_some).and_then(|i| curves.get(i)).map(|(c, ..)| c.p3));
        for (i, ((c, line, ..), range)) in curves.iter_mut().zip(&ranges).enumerate() {
            let at = if i < first { head } else { tail };
            if let (None, Some(p)) = (range, at) {
                *c = line_cubic(p, p);
                *line = true;
            }
        }
    }

    // Directions; a segment without one takes its neighbour's.
    let starts: Vec<Option<Vec2>> = curves.iter().map(|(c, ..)| tangent(c, 0.0)).collect();
    let ends: Vec<Option<Vec2>> = curves.iter().map(|(c, ..)| tangent(c, 1.0)).collect();
    let segs = curves
        .iter()
        .enumerate()
        .map(|(i, &(c, line, from, to, span))| {
            let near = || {
                ends.get(..i)
                    .and_then(|v| v.iter().rev().find_map(|t| *t))
                    .or_else(|| starts.get(i + 1..).and_then(|v| v.iter().find_map(|t| *t)))
                    .unwrap_or(Vec2::new(1.0, 0.0))
            };
            let t0 = starts.get(i).copied().flatten().unwrap_or_else(near);
            let t1 = ends.get(i).copied().flatten().unwrap_or_else(near);
            // A subpath without length in this source draws nothing there.
            let (from, to) = if total > 0.0 { (from, to) } else { ([0.0; 2], [0.0; 2]) };
            let span = span.filter(|_| total > 0.0);
            let angle = span.map_or([0.0; 2], |s| [s.at(0.0).angle, s.at(1.0).angle]);
            Seg { c, line, t0, t1, from, to, angle, span }
        })
        .collect();
    Ok(Source { back, tolerance, segs, cuts })
}

/// The cut of an axis-aligned cap for a path that ends in direction `t`: the cut's normal and the
/// slant against a butt cut, or `None` for a butt end.
fn slant(t: Vec2, style: &StrokeStyle, axes: [Vec2; 2]) -> Option<(Vec2, f64)> {
    let n = right(t);
    let (normal, along) = cut_line(t, style.cap_axis, axes);
    let cos = n.dot(along).abs();
    if cos <= 1e-9 {
        return None;
    }
    let slant = n.dot(normal).abs() / cos;
    (slant <= MAX_CAP_SLANT).then_some((normal, slant))
}

/// The point of an edge of the part `c` of a segment at `u`, where `edge` gives the edge's distance and angle. `ends` are the
/// directions at the part's ends.
fn edge_point(c: &CubicBez, ends: (Vec2, Vec2), edge: &dyn Fn(f64) -> (f64, f64), u: f64) -> Point {
    let t = if u <= 0.0 {
        ends.0
    } else if u >= 1.0 {
        ends.1
    } else {
        tangent(c, u).unwrap_or(ends.0)
    };
    let (distance, angle) = edge(u);
    c.eval(u) + turned(right(t), angle) * distance
}

/// Part `j` of `parts` of segment `g`, on edge `side`, as one cubic, with the part of the path, its directions and the share of
/// the segment it is.
fn edge_part(g: &Seg, side: usize, j: usize, parts: usize) -> (CubicBez, CubicBez, (Vec2, Vec2), [f64; 2]) {
    let (u0, u1) = (j as f64 / parts as f64, (j + 1) as f64 / parts as f64);
    let c = if parts == 1 { g.c } else { g.c.subsegment(u0..u1) };
    let t0 = if j == 0 { g.t0 } else { tangent(&c, 0.0).unwrap_or(g.t0) };
    let t1 = if j + 1 == parts { g.t1 } else { tangent(&c, 1.0).unwrap_or(g.t1) };
    let edge = |u: f64| g.edge(side, u0 + (u1 - u0) * u);
    let (p0, p3) = (edge_point(&c, (t0, t1), &edge, 0.0), edge_point(&c, (t0, t1), &edge, 1.0));
    let (a, b) = (edge(0.0), edge(1.0));
    let even = g.span.is_none() && g.angle == [0.0; 2];
    let fitted = if point_like(&g.c) {
        line_cubic(p0, p3)
    } else if even && a == b {
        if a.0 == 0.0 { c } else { fit(&c, p0, p3, Vec2::new(1.0, 1.0), -a.0, [false, false]) }
    } else {
        // Hermite, through central differences of the true edge.
        let deriv = |u: f64| {
            let (x, y) = ((u - DERIV_STEP).max(0.0), (u + DERIV_STEP).min(1.0));
            (edge_point(&c, (t0, t1), &edge, y) - edge_point(&c, (t0, t1), &edge, x)) / (y - x)
        };
        CubicBez::new(p0, p0 + deriv(0.0) / 3.0, p3 - deriv(1.0) / 3.0, p3)
    };
    (fitted, c, (t0, t1), [u0, u1])
}

/// The number of parts segment `i` needs in the source that needs the most.
fn splits(list: &[Source], i: usize) -> usize {
    let mut parts = 1;
    for source in list {
        let Some(g) = source.segs.get(i) else { continue };
        while parts < MAX_SPLITS && !follows(g, parts, source.tolerance) {
            parts *= 2;
        }
    }
    parts
}

/// Whether both edges of `g` split into `parts` stay within `tolerance` of the true ones.
fn follows(g: &Seg, parts: usize, tolerance: f64) -> bool {
    (0..2).all(|side| {
        (0..parts).all(|j| {
            let (fitted, c, ends, [u0, u1]) = edge_part(g, side, j, parts);
            let edge = |u: f64| g.edge(side, u0 + (u1 - u0) * u);
            (0..SAMPLES).all(|k| {
                let p = edge_point(&c, ends, &edge, (k as f64 + 0.5) / SAMPLES as f64);
                fitted.nearest(p, 1e-6).distance_sq <= tolerance * tolerance
            })
        })
    })
}

/// The band along one segment: the right edge forward, the left edge back.
fn band(g: &Seg, parts: usize, line: bool) -> Vec<Bez> {
    let side = |side: usize| {
        let mut out: Vec<Bez> = Vec::with_capacity(parts);
        for j in 0..parts {
            let (mut c, ..) = edge_part(g, side, j, parts);
            if let Some(last) = out.last() {
                c.p0 = last.end();
            }
            out.push(if line { Bez::Line(c.p0, c.p3) } else { Bez::Cubic(c) });
        }
        out
    };
    let (mut out, left) = (side(1), side(0));
    let (Some(start), Some(end), Some(left_start), Some(left_end)) =
        (out.first().map(Bez::start), out.last().map(Bez::end), left.first().map(Bez::start), left.last().map(Bez::end))
    else {
        return Vec::new();
    };
    out.push(Bez::Line(end, left_end));
    out.extend(reversed(&left));
    out.push(Bez::Line(left_start, start));
    out
}

/// Two cubics around `centre` from `centre + u`, turning by `sweep` radians: the same count for
/// every size and angle.
fn two_arcs(centre: Point, u: Vec2, sweep: f64) -> [Bez; 2] {
    let w = Vec2::new(-u.y, u.x);
    let step = sweep / 2.0;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let at = |a: f64| (centre + u * a.cos() + w * a.sin(), w * a.cos() - u * a.sin());
    [0.0, step].map(|a| {
        let ((p0, d0), (p3, d1)) = (at(a), at(a + step));
        Bez::Cubic(CubicBez::new(p0, p0 + d0 * k, p3 - d1 * k, p3))
    })
}

/// `points` joined by straight lines, back to the first.
fn polygon<const N: usize>(points: [Point; N]) -> Vec<Bez> {
    points.iter().enumerate().map(|(i, p)| Bez::Line(*p, points.get((i + 1) % N).copied().unwrap_or(*p))).collect()
}

/// Lines from `p` to the arc and back around it.
fn wedge(p: Point, arc: [Bez; 2]) -> Vec<Bez> {
    let [a, mut b] = arc;
    b.set_start(a.end());
    vec![Bez::Line(p, a.start()), a, b, Bez::Line(b.end(), p)]
}

/// How one source turns at a corner.
struct Corner {
    p: Point,
    t0: Vec2,
    t1: Vec2,
    turn: f64,
    edges: [f64; 2],
    /// Degrees the line across the path is turned by at the corner.
    angle: f64,
    bends: bool,
    back_on_itself: bool,
}

/// The pieces where segment `i` meets segment `next`: for each direction any source turns in, the
/// outer wedge and, for a round full join, the inner fillet.
#[allow(clippy::too_many_arguments)]
fn join(list: &[Source], i: usize, next: usize, kind: Join, variable: bool, back: &[Affine], out: &mut Contours) -> Result<(), PathOpError> {
    let corners: Vec<Corner> = list
        .iter()
        .filter_map(|s| {
            let (a, b) = (s.segs.get(i)?, s.segs.get(next)?);
            let (t0, t1) = (a.t1, b.t0);
            let turn = t0.cross(t1).atan2(t0.dot(t1));
            let [d1, d2] = b.from;
            let bends = turn.abs() * d2.max(-d1) > JOIN_GAP;
            Some(Corner { p: a.c.p3, t0, t1, turn, edges: b.from, angle: b.angle[0], bends, back_on_itself: PI - turn.abs() <= 1e-9 })
        })
        .collect();
    let round = matches!(kind, Join::Round | Join::RoundFull);
    // `side` is 1 where the path turns left (the outer side is on the right) and −1 for right.
    let active = |c: &Corner, side: f64| c.bends && if c.back_on_itself { round } else { c.turn * side > 0.0 };
    let mut sides: Vec<f64> = [1.0, -1.0].into_iter().filter(|&side| corners.iter().any(|c| active(c, side))).collect();
    if sides.is_empty() {
        sides.push(1.0);
    }
    for side in sides {
        let outer = corners
            .iter()
            .map(|c| {
                let [d1, d2] = c.edges;
                let r = if side > 0.0 { d2 } else { -d1 }.max(0.0);
                let r = if active(c, side) { r } else { 0.0 };
                if c.back_on_itself {
                    let n = turned(right(c.t0), c.angle);
                    return match kind {
                        Join::Miter => polygon([c.p; 4]),
                        Join::Bevel => polygon([c.p; 3]),
                        Join::Round | Join::RoundFull => wedge(c.p, two_arcs(c.p, n * r, PI)),
                    };
                }
                let (n0, n1) = (turned(right(c.t0), c.angle) * side, turned(right(c.t1), c.angle) * side);
                let (a0, a1) = (c.p + n0 * r, c.p + n1 * r);
                // Counter-clockwise: from the incoming edge on the right side, from the outgoing
                // one on the left.
                let (from, to, start) = if side > 0.0 { (a0, a1, n0) } else { (a1, a0, n1) };
                match kind {
                    Join::Miter => {
                        let tip = if r > 0.0 { miter_tip(a0, c.t0, a1, c.t1, c.p, r).unwrap_or_else(|| a0.midpoint(a1)) } else { c.p };
                        polygon([c.p, from, tip, to])
                    }
                    Join::Bevel => polygon([c.p, from, to]),
                    Join::Round | Join::RoundFull => wedge(c.p, two_arcs(c.p, start * r, if r > 0.0 { c.turn.abs() } else { 0.0 })),
                }
            })
            .collect();
        out.add(outer, back)?;
        if kind != Join::RoundFull || variable {
            continue;
        }
        let inner = corners.iter().map(|c| fillet(c, side, active(c, side))).collect();
        out.add(inner, back)?;
    }
    Ok(())
}

/// The fillet that rounds the inner corner of a turn towards `side`, or its points at the node.
fn fillet(c: &Corner, side: f64, active: bool) -> Vec<Bez> {
    let [d1, d2] = c.edges;
    let rho = (d2 - d1) / 2.0;
    let tan = (c.turn.abs() / 2.0).tan();
    let p = c.p;
    if !(active && !c.back_on_itself && rho > 0.0 && tan.is_finite() && tan <= MAX_FILLET_TAN) {
        let [a, b] = two_arcs(p, Vec2::ZERO, 0.0);
        return vec![Bez::Line(p, p), a, b, Bez::Line(p, p)];
    }
    // The inner side is the left one for a left turn.
    let r_in = if side > 0.0 { -d1 } else { d2 };
    let (m0, m1) = (right(c.t0) * -side, right(c.t1) * -side);
    let corner = p + (m0 + m1) * (r_in / (1.0 + c.turn.cos()));
    let from = corner - c.t0 * (rho * tan);
    let toward = right(c.t0) * -side;
    let centre = from + toward * rho;
    let [mut a, mut b] = two_arcs(centre, toward * -rho, c.turn);
    a.set_start(from);
    b.set_start(a.end());
    let piece = vec![Bez::Line(corner, from), a, b, Bez::Line(b.end(), corner)];
    // Drawn like this a left turn's fillet runs clockwise.
    if side > 0.0 { reversed(&piece) } else { piece }
}

/// The cap at one end of an open path.
fn cap_piece(g: &Seg, at_end: bool, cap: Cap, cut: Option<(Point, Vec2)>) -> Vec<Bez> {
    let (p, t, [d1, d2], angle) = if at_end { (g.c.p3, g.t1, g.to, g.angle[1]) } else { (g.c.p0, g.t0, g.from, g.angle[0]) };
    let out = if at_end { t } else { -t };
    let n = turned(right(t), angle);
    let (a, b) = (p + n * d1, p + n * d2);
    // Counter-clockwise: the start cap runs from the left edge to the right one, the end cap back.
    let (s, e) = if at_end { (b, a) } else { (a, b) };
    let ext = out * (s.distance(e) / 2.0);
    match cap {
        Cap::Butt => Vec::new(),
        Cap::Square => polygon([s, s + ext, e + ext, e]),
        Cap::Round | Cap::RoundInset => {
            let centre = s.midpoint(e);
            let u = s - centre;
            // The half turn that bulges away from the path.
            let [mut first, mut second] = two_arcs(centre, u, if Vec2::new(-u.y, u.x).dot(out) >= 0.0 { PI } else { -PI });
            first.set_start(s);
            second.set_start(first.end());
            second.set_end(e);
            vec![first, second, Bez::Line(e, s)]
        }
        Cap::AxisAligned => {
            let reach = |q: Point| cut.and_then(|(m, normal)| to_cut(q, out, m, normal)).map_or(0.0, |v| v.max(0.0));
            polygon([e, s, s + out * reach(s), e + out * reach(e)])
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::{coverage_difference, stroke_outline, union};

    fn path(svg: &str) -> BezPath {
        BezPath::from_svg(svg).unwrap()
    }

    fn build(paths: &[&BezPath], styles: &[StrokeStyle]) -> Vec<Vec<BezPath>> {
        let sources: Vec<StrokeSource> =
            paths.iter().zip(styles).map(|(p, s)| StrokeSource { path: p, style: *s, widths: &[], spans: &[] }).collect();
        stroke_outlines_compatible(&sources).unwrap()
    }

    fn structure(out: &[BezPath]) -> Vec<Vec<std::mem::Discriminant<PathEl>>> {
        out.iter().map(|p| p.elements().iter().map(std::mem::discriminant).collect()).collect()
    }

    fn united(out: &[BezPath]) -> Vec<BezPath> {
        let pieces: Vec<BezPath> = out.iter().filter(|p| p.area().abs() > 1e-9).cloned().collect();
        union(&pieces).unwrap()
    }

    fn assert_covers(out: &[BezPath], want: &[BezPath], what: &str) {
        // No piece runs the wrong way: overlaps would cancel.
        assert!(out.iter().all(|p| p.area() > -1e-6), "{what}: a clockwise piece");
        let d = coverage_difference(&united(out), want).unwrap();
        assert!(d.within(0.5, 0.005), "{what}: {d:?}");
    }

    /// A curve, a corner and a line, in two weights with different curvature.
    const LIGHT: &str = "M0,0 C0,80 60,160 200,160 L320,60 L420,60";
    const BOLD: &str = "M0,0 C0,140 100,220 240,200 L340,40 L480,100";

    #[test]
    fn every_join_and_cap_has_the_same_points_and_covers_the_stroke() {
        for closed in [false, true] {
            let close = if closed { " Z" } else { "" };
            let (a, b) = (path(&format!("{LIGHT}{close}")), path(&format!("{BOLD}{close}")));
            for join in Join::ALL {
                for cap in Cap::ALL {
                    if closed && cap != Cap::Butt {
                        continue;
                    }
                    let style = |w: f64| StrokeStyle { join, cap_start: cap, cap_end: cap, ..StrokeStyle::new(w) };
                    let styles = [style(20.0), style(60.0)];
                    let out = build(&[&a, &b], &styles);
                    assert_eq!(structure(&out[0]), structure(&out[1]), "{join:?} {cap:?} {closed}");
                    for (i, p) in [&a, &b].into_iter().enumerate() {
                        assert_covers(&out[i], &stroke_outline(p, &styles[i]).unwrap(), &format!("{join:?} {cap:?} {closed} {i}"));
                    }
                }
            }
        }
    }

    #[test]
    fn elliptical_pens_positions_and_fill_cover_the_stroke() {
        let a = path("M0,0 C0,100 100,200 200,200 L200,0 Z");
        let b = path("M0,0 C0,120 120,220 260,220 L220,-20 Z");
        for position in [-1.0, 0.4, 1.0] {
            for fill in [false, true] {
                let styles = [
                    StrokeStyle { height: 10.0, position, fill, ..StrokeStyle::new(30.0) },
                    StrokeStyle { height: 80.0, position, fill, join: Join::Miter, ..StrokeStyle::new(40.0) },
                ];
                let out = build(&[&a, &b], &styles);
                assert_eq!(structure(&out[0]), structure(&out[1]));
                for (i, p) in [&a, &b].into_iter().enumerate() {
                    assert_covers(&out[i], &stroke_outline(p, &styles[i]).unwrap(), &format!("{position} {fill} {i}"));
                }
            }
        }
    }

    /// The outline half-way between two compatible ones.
    fn halfway(a: &[BezPath], b: &[BezPath]) -> Vec<BezPath> {
        a.iter()
            .zip(b)
            .map(|(a, b)| {
                let els = a.elements().iter().zip(b.elements()).map(|(a, b)| match (*a, *b) {
                    (PathEl::MoveTo(p), PathEl::MoveTo(q)) => PathEl::MoveTo(p.midpoint(q)),
                    (PathEl::LineTo(p), PathEl::LineTo(q)) => PathEl::LineTo(p.midpoint(q)),
                    (PathEl::CurveTo(a, b, c), PathEl::CurveTo(d, e, f)) => PathEl::CurveTo(a.midpoint(d), b.midpoint(e), c.midpoint(f)),
                    (other, _) => other,
                });
                BezPath::from_vec(els.collect())
            })
            .collect()
    }

    #[test]
    fn a_corner_that_turns_the_other_way_keeps_its_points() {
        // Up to the corner, then down-right in one source and up-right in the other; flat in a third.
        let (up, down, flat) = (path("M0,0 L100,0 L200,80"), path("M0,0 L100,0 L200,-80"), path("M0,0 L100,0 L200,0"));
        for join in Join::ALL {
            let style = StrokeStyle { join, ..StrokeStyle::new(30.0) };
            let out = build(&[&up, &down, &flat], &[style; 3]);
            assert_eq!(structure(&out[0]), structure(&out[1]), "{join:?}");
            assert_eq!(structure(&out[0]), structure(&out[2]), "{join:?}");
            for (i, p) in [&up, &down, &flat].into_iter().enumerate() {
                assert_covers(&out[i], &stroke_outline(p, &style).unwrap(), &format!("{join:?} {i}"));
            }
            assert!(halfway(&out[0], &out[1]).iter().all(|p| p.area() > -1e-6), "{join:?}: a piece turns over between the sources");
        }
    }

    #[test]
    fn a_line_against_a_curve_and_a_segment_without_length() {
        let (a, b) = (path("M0,0 L100,0 L100,0 L200,0"), path("M0,0 C30,40 70,40 100,0 L150,50 L250,50"));
        let style = StrokeStyle { cap_start: Cap::Round, cap_end: Cap::RoundInset, ..StrokeStyle::new(20.0) };
        let out = build(&[&a, &b], &[style; 2]);
        assert_eq!(structure(&out[0]), structure(&out[1]));
        for (i, p) in [&a, &b].into_iter().enumerate() {
            assert_covers(&out[i], &stroke_outline(p, &style).unwrap(), &format!("{i}"));
        }
    }

    #[test]
    fn node_widths_are_followed_per_source() {
        let p = path("M0,0 C50,100 150,100 200,0");
        let style = StrokeStyle::new(20.0);
        let wide = [None, Some([30.0, 30.0])];
        let sources = [StrokeSource { path: &p, style, widths: &[], spans: &[] }, StrokeSource { path: &p, style, widths: &wide, spans: &[] }];
        let out = stroke_outlines_compatible(&sources).unwrap();
        assert_eq!(structure(&out[0]), structure(&out[1]));
        assert_covers(&out[0], &stroke_outline(&p, &style).unwrap(), "plain");
        assert_covers(&out[1], &crate::thickness::stroke_outline_widths(&p, &style, &wide).unwrap(), "widths");
        // A source without node widths cannot borrow an elliptical pen from the uniform stroker.
        let ellipse = StrokeStyle { height: 10.0, ..style };
        let mixed = [StrokeSource { path: &p, style: ellipse, widths: &[], spans: &[] }, sources[1]];
        assert!(stroke_outlines_compatible(&mixed).is_err());
    }

    #[test]
    fn differing_structures_styles_and_budgets_are_errors() {
        let (a, b) = (path("M0,0 L100,0"), path("M0,0 L100,0 L100,100"));
        let style = StrokeStyle::new(20.0);
        let source = |p, style| StrokeSource { path: p, style, widths: &[], spans: &[] };
        for bad in [
            [source(&a, style), source(&b, style)],
            [source(&a, style), source(&a, StrokeStyle { join: Join::Bevel, ..style })],
            [source(&a, style), source(&a, StrokeStyle { cap_end: Cap::Round, ..style })],
            [source(&a, style), source(&a, StrokeStyle { fill: true, ..style })],
            [source(&a, style), source(&a, StrokeStyle { width: f64::NAN, ..style })],
        ] {
            assert!(stroke_outlines_compatible(&bad).is_err(), "{bad:?}");
        }
        let mut long = BezPath::new();
        long.move_to((0.0, 0.0));
        for i in 0..100_000 {
            long.line_to((f64::from(i % 100), f64::from(i / 100)));
        }
        assert!(matches!(stroke_outlines_compatible(&[source(&long, style)]), Err(PathOpError::TooManySegments(_))));
        let many = vec![source(&a, style); MAX_STROKE_SOURCES + 1];
        assert!(stroke_outlines_compatible(&many).is_err());
    }
}
