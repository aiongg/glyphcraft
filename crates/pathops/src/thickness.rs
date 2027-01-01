//! Strokes whose width changes along the path: the outline of a stroked path whose on-curve
//! nodes carry their own widths (the Thickness tool, `thickness` row).
//!
//! Each on-curve point has a left and a right width: the distances from the point to the band's
//! two edges, looking along the path direction. Along a segment both widths change linearly with
//! the curve parameter from one end's value to the other's. The pieces, united with the nonzero
//! rule, are:
//!
//! | Piece | Shape |
//! |---|---|
//! | Each segment | The area between its left and right edge curves; a curve that turns tighter than a width is built in stretches, each united on its own first |
//! | Each corner, outer side | Miter (bevel beyond [`MITER_LIMIT`]), bevel, or a round sector of that side's width |
//! | Each end of an open path | Butt (none), round (a half disk across the band) or square |
//! | A closed path with `fill` | The path itself |
//!
//! The pen is round where the nib is level: its height is not used once widths vary. A turned oval nib keeps its shape and a
//! flat one too ([`crate::nib`]): they grow and shrink as their width does. The edge curves are cubic
//! Hermite pieces through points of the exact edge, split until they lie within
//! [`STROKE_TOLERANCE`] of it.

use glyphcraft_geom::width_law::{Span, Station};
use glyphcraft_geom::{Affine, BezPath, CubicBez, ParamCurve, PathEl, Point, QuadBez, Shape, Vec2};
use kurbo::ParamCurveDeriv;

use crate::nib::{FlatNib, Frame, Tip, swelling};
use crate::stroke::{Cap, Join, MAX_STROKE_SEGMENTS, MAX_STROKE_WIDTH, MITER_LIMIT, STROKE_TOLERANCE, StrokeStyle};
use crate::stroke_redraw::without_slivers;
use crate::stroker::{FOLD_SAMPLES, arc, turn_stretches};
use crate::{MAX_SEGMENTS, PathOpError, check, union};

/// Deepest halving of one edge curve: at most 2^6 cubic pieces per segment side.
const MAX_EDGE_DEPTH: u32 = 6;
/// Step of the numeric derivative of an edge curve, in curve parameter.
const DERIV_STEP: f64 = 1e-4;
/// Tangents shorter than this count as zero.
const TANGENT_EPSILON: f64 = 1e-9;
/// Two segments whose directions differ by less than this (the sine of the angle) meet without
/// a corner piece.
const STRAIGHT: f64 = 1e-6;
/// Pieces with less area than this are dropped.
const MIN_PIECE_AREA: f64 = 1e-9;

/// `[left, right]` widths in font units.
pub type Widths = [f64; 2];

/// One segment of a subpath as a cubic, with the widths at its two ends.
#[derive(Clone, Copy, Debug)]
struct Seg {
    c: CubicBez,
    from: Widths,
    to: Widths,
    /// How the widths and the angle change between the ends, when not evenly and straight across.
    span: Option<Span>,
}

impl Seg {
    /// What the stroke has at `t`.
    fn station(&self, t: f64) -> Station {
        if let Some(span) = self.span {
            return span.at(t);
        }
        let ([l0, r0], [l1, r1]) = (self.from, self.to);
        Station { sides: [l0 + (l1 - l0) * t, r0 + (r1 - r0) * t], angle: 0.0 }
    }

    /// The segment in the space `into` leads to, its widths `share` times as large.
    fn within(&self, into: Affine, share: f64) -> Self {
        if into == Affine::IDENTITY {
            return *self;
        }
        let [from, to] = [self.from, self.to].map(|w| w.map(|w| w * share));
        Self { c: into * self.c, from, to, span: self.span.map(|s| scaled(s, share)) }
    }

    fn part(&self, a: f64, b: f64) -> Self {
        Self { c: self.c.subsegment(a..b), from: self.station(a).sides, to: self.station(b).sides, span: self.span.map(|s| s.part(a, b)) }
    }
}

/// `v` turned by `degrees`, counter-clockwise (y up).
pub(crate) fn turned(v: Vec2, degrees: f64) -> Vec2 {
    if degrees == 0.0 {
        return v;
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
}

/// `span` with its widths `by` times as large.
pub(crate) fn scaled(span: Span, by: f64) -> Span {
    let station = |s: Station| Station { sides: s.sides.map(|w| w * by), ..s };
    Span { from: station(span.from), to: station(span.to), ..span }
}

struct Subpath {
    segs: Vec<Seg>,
    closed: bool,
    /// The subpath itself, for `fill`.
    outline: BezPath,
}

/// The outline of `path` stroked with `style`, where on-curve point `k` of `path` (in element
/// order: each move's point, then each line's, quadratic's and cubic's end point) has the widths
/// `widths[k]`. A point whose entry is `None`, or that has no entry, takes the stroke's own
/// widths: `style.width` split by `style.position`. The closing line of a closed subpath ends at
/// the subpath's first point and takes its widths.
pub fn stroke_outline_widths(path: &BezPath, style: &StrokeStyle, widths: &[Option<Widths>]) -> Result<Vec<BezPath>, PathOpError> {
    stroke_outline_spans(path, style, widths, &[])
}

/// [`stroke_outline_widths`] where entry `k` of `spans` says how the stroke changes over the segment that ends at on-curve point
/// `k` (the closing line of a closed subpath ends at its first point). Without one it changes evenly from width to width.
pub fn stroke_outline_spans(
    path: &BezPath,
    style: &StrokeStyle,
    widths: &[Option<Widths>],
    spans: &[Option<Span>],
) -> Result<Vec<BezPath>, PathOpError> {
    style.check()?;
    check_spans(spans)?;
    if let Some((into, back, plain)) = style.without_pen() {
        return Ok(stroke_outline_spans(&(into * path), &plain, widths, spans)?.into_iter().map(|p| back * p).collect());
    }
    let half = style.width / 2.0;
    let p = style.position;
    let default = [half * (1.0 - p), half * (1.0 + p)];
    for w in widths.iter().flatten() {
        for v in w {
            if !(v.is_finite() && (0.0..=MAX_STROKE_WIDTH).contains(v)) {
                return Err(PathOpError::Invalid(format!("a node's stroke width must be from 0 to {MAX_STROKE_WIDTH}, got {v}")));
            }
        }
    }
    let at = |k: usize| widths.get(k).copied().flatten().unwrap_or(default);
    let subpaths = subpaths(path, &at, spans)?;
    let mut budget = MAX_SEGMENTS;
    let mut pieces = Vec::new();
    let flat = (style.tip == Tip::Flat).then(|| FlatNib::new(style));
    let frame = style.frame_of_widths();
    let Frame { into, back, .. } = frame;
    let share = frame.diameter / style.width;
    let tolerance = STROKE_TOLERANCE * frame.squeeze;
    for sub in &subpaths {
        if let Some(nib) = &flat {
            for seg in &sub.segs {
                pieces.extend(swelling(&seg.c, &|t| seg.station(t).sides.iter().sum::<f64>() / style.width, nib, &mut budget)?);
            }
            if sub.closed && style.fill {
                pieces.push(sub.outline.clone());
            }
            continue;
        }
        let segs: Vec<Seg> = sub.segs.iter().map(|seg| seg.within(into, share)).collect();
        for seg in &segs {
            pieces.extend(band(seg, back, tolerance, &mut budget)?);
        }
        let count = segs.len();
        let joins = if sub.closed { count } else { count.saturating_sub(1) };
        for i in 0..joins {
            if let (Some(a), Some(b)) = (segs.get(i), segs.get((i + 1) % count.max(1))) {
                pieces.extend(join(a, b, style.join, tolerance).map(|p| back * p));
            }
        }
        if !sub.closed
            && let (Some(first), Some(last)) = (segs.first(), segs.last())
        {
            if let Some(t) = tangent(&first.c, 0.0) {
                pieces.extend(cap(first.c.p0, t, -t, first.station(0.0), style.cap_start, tolerance).map(|p| back * p));
            }
            if let Some(t) = tangent(&last.c, 1.0) {
                pieces.extend(cap(last.c.p3, t, t, last.station(1.0), style.cap_end, tolerance).map(|p| back * p));
            }
        }
        if sub.closed && style.fill {
            pieces.push(sub.outline.clone());
        }
    }
    let pieces: Vec<BezPath> = pieces.into_iter().filter_map(oriented).collect();
    if pieces.is_empty() {
        return Ok(Vec::new());
    }
    let widest = widths.iter().flatten().map(|[l, r]| l + r).fold(style.width, f64::max);
    let thinnest = if style.is_round_with_widths() { widest } else { widest * style.height.min(style.width) / style.width };
    Ok(without_slivers(union(&pieces)?, thinnest))
}

/// Spans come from the same stored values as widths; refuse what would not be finite.
pub(crate) fn check_spans(spans: &[Option<Span>]) -> Result<(), PathOpError> {
    let good = |s: &Station| s.angle.is_finite() && s.sides.iter().all(|w| w.is_finite() && (0.0..=MAX_STROKE_WIDTH).contains(w));
    let fine = |s: &Span| good(&s.from) && good(&s.to) && s.u.iter().chain(&s.rates).all(|v| v.is_finite());
    if spans.iter().flatten().all(fine) { Ok(()) } else { Err(PathOpError::Invalid("a stroke width, angle or rate is out of range".into())) }
}

/// The subpaths of `path` as cubics with their end widths, after checking every coordinate and
/// the segment count. Segments without length are left out.
fn subpaths(path: &BezPath, at: &dyn Fn(usize) -> Widths, spans: &[Option<Span>]) -> Result<Vec<Subpath>, PathOpError> {
    let span = |k: usize| spans.get(k).copied().flatten();
    let mut out = Vec::new();
    let mut current: Option<(Subpath, Point, Widths, usize)> = None;
    let mut last = Point::ZERO;
    let mut last_w = [0.0; 2];
    let mut knot = 0usize;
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
        let (c, end) = match *el {
            PathEl::MoveTo(p) => {
                out.extend(current.take().map(|(sub, ..)| sub));
                let w = at(knot);
                let first = knot;
                knot += 1;
                let mut outline = BezPath::new();
                outline.move_to(p);
                current = Some((Subpath { segs: Vec::new(), closed: false, outline }, p, w, first));
                last = p;
                last_w = w;
                continue;
            }
            PathEl::LineTo(p) => (line(last, p), p),
            PathEl::QuadTo(a, p) => (QuadBez::new(last, a, p).raise(), p),
            PathEl::CurveTo(a, b, p) => (CubicBez::new(last, a, b, p), p),
            PathEl::ClosePath => {
                if let Some((mut sub, start, start_w, first)) = current.take() {
                    if last != start {
                        count += 1;
                        let c = line(last, start);
                        if !degenerate(&c) {
                            sub.segs.push(Seg { c, from: last_w, to: start_w, span: span(first) });
                        }
                    }
                    sub.closed = true;
                    sub.outline.close_path();
                    last = start;
                    last_w = start_w;
                    out.push(sub);
                }
                continue;
            }
        };
        count += 1;
        if count > MAX_STROKE_SEGMENTS {
            return Err(PathOpError::TooManySegments(count));
        }
        let w = at(knot);
        let own = span(knot);
        knot += 1;
        if let Some((sub, ..)) = current.as_mut() {
            sub.outline.push(*el);
            if !degenerate(&c) {
                sub.segs.push(Seg { c, from: last_w, to: w, span: own });
            }
        }
        last = end;
        last_w = w;
    }
    out.extend(current.map(|(sub, ..)| sub));
    Ok(out)
}

fn line(a: Point, b: Point) -> CubicBez {
    CubicBez::new(a, a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b)
}

fn degenerate(c: &CubicBez) -> bool {
    c.p0 == c.p1 && c.p0 == c.p2 && c.p0 == c.p3
}

/// The unit direction of travel of `c` at `t`. Where the derivative vanishes (a handle on its
/// node) the direction comes from a nearby chord.
fn tangent(c: &CubicBez, t: f64) -> Option<Vec2> {
    let d = c.deriv().eval(t).to_vec2();
    let len = d.hypot();
    if len > TANGENT_EPSILON && len.is_finite() {
        return Some(d / len);
    }
    let (a, b) = if t < 0.5 { (t, (t + 1e-3).min(1.0)) } else { ((t - 1e-3).max(0.0), t) };
    for v in [c.eval(b) - c.eval(a), c.p3 - c.p0] {
        let len = v.hypot();
        if len > TANGENT_EPSILON && len.is_finite() {
            return Some(v / len);
        }
    }
    None
}

/// The unit normal on the left of direction `t` (y up).
fn left(t: Vec2) -> Vec2 {
    Vec2::new(-t.y, t.x)
}

/// A point of one edge of `seg` at `t`: `side` is 1 for the left edge, −1 for the right.
fn edge_point(seg: &Seg, side: f64, t: f64) -> Point {
    let station = seg.station(t);
    let [l, r] = station.sides;
    let w = if side > 0.0 { l } else { r };
    let n = tangent(&seg.c, t).map_or(Vec2::ZERO, left);
    seg.c.eval(t) + turned(n, station.angle) * (side * w)
}

/// The derivative of an edge at `t`, by central differences (one-sided at the ends).
fn edge_deriv(seg: &Seg, side: f64, t: f64) -> Vec2 {
    let (a, b) = ((t - DERIV_STEP).max(0.0), (t + DERIV_STEP).min(1.0));
    if b <= a {
        return Vec2::ZERO;
    }
    (edge_point(seg, side, b) - edge_point(seg, side, a)) / (b - a)
}

/// One edge of `seg` as cubic pieces from t = 0 to t = 1.
fn edge(seg: &Seg, side: f64, tolerance: f64, budget: &mut usize) -> Result<Vec<CubicBez>, PathOpError> {
    let mut out = Vec::new();
    // Intervals still to fit, last first, so the pieces come out in order.
    let mut stack = vec![(0.0_f64, 1.0_f64, 0u32)];
    while let Some((t0, t1, depth)) = stack.pop() {
        let dt = t1 - t0;
        let (e0, e1) = (edge_point(seg, side, t0), edge_point(seg, side, t1));
        let piece = CubicBez::new(e0, e0 + edge_deriv(seg, side, t0) * (dt / 3.0), e1 - edge_deriv(seg, side, t1) * (dt / 3.0), e1);
        let off = [0.25, 0.5, 0.75].iter().map(|&u| (piece.eval(u) - edge_point(seg, side, t0 + u * dt)).hypot()).fold(0.0_f64, f64::max);
        if (off > tolerance || !off.is_finite()) && depth < MAX_EDGE_DEPTH {
            let tm = (t0 + t1) / 2.0;
            stack.push((tm, t1, depth + 1));
            stack.push((t0, tm, depth + 1));
            continue;
        }
        *budget = budget.checked_sub(1).ok_or(PathOpError::TooManySegments(MAX_SEGMENTS + 1))?;
        out.push(piece);
    }
    Ok(out)
}

/// The band along one segment, as pieces that cover nothing backwards: where an edge folds over (the
/// curve turns tighter than the width there), the band of each of the curve's [`turn_stretches`],
/// united on its own. `back` leads from the space of the pen to the page.
fn band(seg: &Seg, back: Affine, tolerance: f64, budget: &mut usize) -> Result<Vec<BezPath>, PathOpError> {
    if ![1.0, -1.0].iter().any(|side| folds(seg, *side)) {
        return Ok(strip(seg, tolerance, budget)?.into_iter().map(|p| back * p).collect());
    }
    let mut out = Vec::new();
    for (from, to) in turn_stretches(&seg.c) {
        let part = seg.part(from, to);
        if let Some(p) = strip(&part, tolerance, budget)?.and_then(|p| oriented(back * p)) {
            out.extend(union(&[p])?);
        }
    }
    Ok(out)
}

/// Does an edge of `seg` (`side` as in [`edge_point`]) run backwards anywhere?
fn folds(seg: &Seg, side: f64) -> bool {
    (0..=FOLD_SAMPLES).any(|i| {
        let t = i as f64 / FOLD_SAMPLES as f64;
        tangent(&seg.c, t).is_some_and(|u| edge_deriv(seg, side, t).dot(u) < 0.0)
    })
}

/// The band along one segment: its left edge forward, its right edge back.
fn strip(seg: &Seg, tolerance: f64, budget: &mut usize) -> Result<Option<BezPath>, PathOpError> {
    let near = edge(seg, 1.0, tolerance, budget)?;
    let far = edge(seg, -1.0, tolerance, budget)?;
    let (Some(first), Some(back)) = (near.first(), far.last()) else { return Ok(None) };
    let mut p = BezPath::new();
    p.move_to(first.p0);
    for c in &near {
        p.curve_to(c.p1, c.p2, c.p3);
    }
    p.line_to(back.p3);
    for c in far.iter().rev() {
        p.curve_to(c.p2, c.p1, c.p0);
    }
    p.close_path();
    Ok(Some(p))
}

/// The corner piece where `a` meets `b`, on the outer side of the turn.
fn join(a: &Seg, b: &Seg, kind: Join, tolerance: f64) -> Option<BezPath> {
    let (t_in, t_out) = (tangent(&a.c, 1.0)?, tangent(&b.c, 0.0)?);
    let turn = t_in.cross(t_out);
    if turn.abs() < STRAIGHT && t_in.dot(t_out) > 0.0 {
        return None;
    }
    let k = b.c.p0;
    // A left turn has its outer side on the right.
    let station = b.station(0.0);
    let [left_w, right_w] = station.sides;
    let (side, d) = if turn > 0.0 { (-1.0, right_w) } else { (1.0, left_w) };
    if d <= 0.0 {
        return None;
    }
    let (n_in, n_out) = (turned(left(t_in), station.angle) * side, turned(left(t_out), station.angle) * side);
    let (p, q) = (k + n_in * d, k + n_out * d);
    match kind {
        Join::Bevel => Some(polygon(&[k, p, q])),
        Join::Miter => {
            // With the line across turned, an edge of a curve doesn't run the way the path does: the edges' own directions meet.
            let along = |seg: &Seg, t: f64, path: Vec2| {
                let edge = edge_deriv(seg, side, t);
                // At a retracted handle the path stands still, so only the turning angle would be left in the edge's direction.
                let handle = if t < 0.5 { seg.c.p1 - seg.c.p0 } else { seg.c.p3 - seg.c.p2 };
                if station.angle != 0.0 && handle.hypot() > TANGENT_EPSILON && edge.hypot() > TANGENT_EPSILON && edge.hypot().is_finite() {
                    edge / edge.hypot()
                } else {
                    path
                }
            };
            let (e_in, e_out) = (along(a, 1.0, t_in), along(b, 0.0, t_out));
            let denom = e_in.cross(e_out);
            let u = if denom.abs() > STRAIGHT { (q - p).cross(e_out) / denom } else { f64::NAN };
            let tip = p + e_in * u;
            if u.is_finite() && u >= 0.0 && (tip - k).hypot() <= MITER_LIMIT * d { Some(polygon(&[k, p, tip, q])) } else { Some(polygon(&[k, p, q])) }
        }
        Join::Round | Join::RoundFull => {
            let sweep = turn.atan2(t_in.dot(t_out));
            Some(sector(k, p - k, sweep, tolerance))
        }
    }
}

/// The cap at an end point `k` with direction of travel `t`, `out` pointing away from the path,
/// and the widths there.
fn cap(k: Point, t: Vec2, out: Vec2, station: Station, kind: Cap, tolerance: f64) -> Option<BezPath> {
    let [l, r] = station.sides;
    let h = (l + r) / 2.0;
    if h <= 0.0 {
        return None;
    }
    let n = turned(left(t), station.angle);
    let (a, b) = (k + n * l, k - n * r);
    match kind {
        Cap::Square => Some(polygon(&[a, a + out * h, b + out * h, b])),
        Cap::Round => {
            let centre = k + n * ((l - r) / 2.0);
            let sweep = std::f64::consts::PI.copysign(n.cross(out));
            Some(sector(centre, a - centre, sweep, tolerance))
        }
        Cap::Butt | Cap::RoundInset | Cap::AxisAligned => None,
    }
}

/// The circle sector around `centre` from `centre + u`, turning by `sweep` radians.
fn sector(centre: Point, u: Vec2, sweep: f64, tolerance: f64) -> BezPath {
    let mut p = BezPath::new();
    p.move_to(centre);
    p.line_to(centre + u);
    for c in arc(centre, u, Vec2::new(-u.y, u.x), sweep, tolerance) {
        p.curve_to(c.p1, c.p2, c.p3);
    }
    p.close_path();
    p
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

/// `p` drawn counter-clockwise, or `None` when it has no area or a point is not finite.
fn oriented(p: BezPath) -> Option<BezPath> {
    let area = p.area();
    if !p.is_finite() || !area.is_finite() || area.abs() < MIN_PIECE_AREA {
        return None;
    }
    Some(if area < 0.0 { p.reverse_subpaths() } else { p })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stroke::stroke_outline;

    fn bounds(paths: &[BezPath]) -> (f64, f64, f64, f64) {
        let mut b = paths.first().unwrap().bounding_box();
        for p in paths {
            b = b.union(p.bounding_box());
        }
        (b.x0, b.y0, b.x1, b.y1)
    }

    fn area(paths: &[BezPath]) -> f64 {
        paths.iter().map(|p| p.area()).sum()
    }

    fn open_line() -> BezPath {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((100.0, 0.0));
        p
    }

    #[test]
    fn widths_taper_a_straight_stroke_linearly() {
        // Left of a rightward line is up: 10 above and 10 below at the start, 30 and 0 at the end.
        let out = stroke_outline_widths(&open_line(), &StrokeStyle::new(20.0), &[None, Some([30.0, 0.0])]).unwrap();
        let (x0, y0, x1, y1) = bounds(&out);
        assert!((x0 - 0.0).abs() < 1e-6 && (x1 - 100.0).abs() < 1e-6);
        assert!((y0 + 10.0).abs() < 1e-6 && (y1 - 30.0).abs() < 1e-6, "{y0} {y1}");
        // A trapezoid of parallel sides 20 and 30, 100 long.
        assert!((area(&out) - 2500.0).abs() < 1e-3, "{}", area(&out));
    }

    #[test]
    fn without_node_widths_it_matches_the_uniform_stroke() {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.curve_to((0.0, 100.0), (200.0, 100.0), (200.0, 0.0));
        let style = StrokeStyle::new(30.0);
        let ours = area(&stroke_outline_widths(&p, &style, &[]).unwrap());
        let uniform = area(&stroke_outline(&p, &style).unwrap());
        assert!((ours - uniform).abs() / uniform < 0.005, "{ours} vs {uniform}");
    }

    #[test]
    fn a_curve_tighter_than_its_widths_has_no_hole() {
        // A circle of radius 5 with 20 units on both sides is a disc of radius 25.
        let k = 5.0 * 0.552_284_75;
        let mut p = BezPath::new();
        p.move_to((5.0, 0.0));
        p.curve_to((5.0, k), (k, 5.0), (0.0, 5.0));
        p.curve_to((-k, 5.0), (-5.0, k), (-5.0, 0.0));
        p.curve_to((-5.0, -k), (-k, -5.0), (0.0, -5.0));
        p.curve_to((k, -5.0), (5.0, -k), (5.0, 0.0));
        p.close_path();
        let out = stroke_outline_widths(&p, &StrokeStyle::new(20.0), &[Some([20.0, 20.0]); 5]).unwrap();
        assert!((area(&out) - std::f64::consts::PI * 625.0).abs() < 20.0, "{}", area(&out));
        assert!(out.iter().map(|p| p.winding(Point::new(10.0, 0.0))).sum::<i32>() != 0);
    }

    #[test]
    fn a_closed_square_gets_miter_corners_and_its_own_widths() {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((100.0, 0.0));
        p.line_to((100.0, 100.0));
        p.line_to((0.0, 100.0));
        p.close_path();
        let out = stroke_outline_widths(&p, &StrokeStyle::new(20.0), &[Some([10.0, 10.0]); 4]).unwrap();
        // A frame from −10 to 110 with a hole from 10 to 90.
        assert!((area(&out).abs() - (120.0 * 120.0 - 80.0 * 80.0)).abs() < 1e-3, "{}", area(&out));
        let (x0, y0, x1, y1) = bounds(&out);
        assert!((x0 + 10.0).abs() < 1e-6 && (y0 + 10.0).abs() < 1e-6 && (x1 - 110.0).abs() < 1e-6 && (y1 - 110.0).abs() < 1e-6);
    }

    #[test]
    fn a_level_nib_keeps_its_height_at_a_width_point_when_its_tip_is_stated() {
        let widths = [None, Some([60.0, 60.0])];
        for (tip, want) in [(Tip::Oval, 24.0), (Tip::Plain, 120.0)] {
            let style = StrokeStyle { height: 20.0, tip, ..StrokeStyle::new(100.0) };
            let (_, y0, _, y1) = bounds(&stroke_outline_widths(&open_line(), &style, &widths).unwrap());
            assert!((y1 - y0 - want).abs() < 0.1, "{tip:?}: {y0} {y1}");
        }
    }

    #[test]
    fn bad_widths_are_refused() {
        let style = StrokeStyle::new(20.0);
        assert!(stroke_outline_widths(&open_line(), &style, &[Some([f64::NAN, 1.0])]).is_err());
        assert!(stroke_outline_widths(&open_line(), &style, &[Some([-1.0, 1.0])]).is_err());
        assert!(stroke_outline_widths(&open_line(), &style, &[Some([0.0, 0.0]), Some([0.0, 0.0])]).unwrap().is_empty());
    }
}
