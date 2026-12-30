//! One contour to lines and cubics: corners, straight runs, nodes at the extremes, one cubic per
//! piece, and no node the outline does not need.

use glyphcraft_geom::{Point, Vec2};

/// Step between samples of the contour, as a share of the type height.
const STEP_SHARE: f64 = 0.004;
/// The least step, in working pixels.
const LEAST_STEP: f64 = 0.35;
/// Most samples of one contour.
const MOST_SAMPLES: f64 = 4_000.0;
/// Length of the arm on each side of a corner, as a share of the type height: longer ignores
/// more tremble and misses corners close to each other.
const ARM_SHARE: f64 = 0.055;
/// The second, shorter arm, as a share of the type height: it finds the two corners of an end
/// thinner than the long arm, as at a serif.
const SHORT_ARM_SHARE: f64 = 0.021;
/// The least turn, in degrees, the short arms take for a corner: they see more tremble.
const SHORT_TURN: f64 = 58.0;
/// The least turn, in degrees, of each of two short-arm corners that take the place of one the long
/// arms see: larger keeps more rounded inner corners as one.
const SPLIT_TURN: f64 = 68.0;
/// The least arm in pixels of the picture.
const LEAST_ARM_PIXELS: f64 = 1.6;
/// Two corners with no more than this between them, as a share of the type height, and no
/// further than the tolerance from the chord are joined by a line.
const SHORT_EDGE_SHARE: f64 = 0.075;
/// The rounded part at a corner that the arms leave out, as a share of the type height.
const GAP_SHARE: f64 = 0.012;
/// Part of the turn that arms half as long must still see: larger takes fewer round ends for
/// corners.
const SHARP_PART: f64 = 0.66;
/// Furthest the meeting of the two arms may lie from the contour, as a share of the type height.
const CORNER_REACH_SHARE: f64 = 0.022;
/// Samples this close to a corner, as a share of the type height, are not fitted: they are
/// rounded by the blur.
const ROUNDED_SHARE: f64 = 0.022;
/// Least length of a straight run, as a share of the type height.
const LINE_SHARE: f64 = 0.13;
/// A run this much longer than [`LINE_SHARE`] is a line at any angle; shorter ones only near
/// upright or level.
const SLANTED_LINE_FACTOR: f64 = 2.1;
/// Degrees from upright or level that count as near.
const NEAR_AXIS: f64 = 4.0;
/// How far, as a part of the tolerance, samples of a straight run may lie from it.
const LINE_PART: f64 = 1.1;
/// How far, as a part of the tolerance, a straight run may bow to one side: larger makes more
/// shallow curves straight.
const BOW_PART: f64 = 0.3;
/// Part of a span a run must cover for the whole span to be one line.
const WHOLE_PART: f64 = 0.93;
/// How far, as a part of the tolerance, the contour must come back for an extreme to count.
const EXTREME_PART: f64 = 0.35;
/// An extreme closer than this to the end of its piece, as a share of the type height, gets no
/// node of its own.
const EXTREME_MARGIN_SHARE: f64 = 0.018;
/// Two extremes closer than this, as a share of the type height, are one.
const EXTREME_APART_SHARE: f64 = 0.045;
/// Most times one piece is split.
const MOST_SPLITS: usize = 4;

/// How two segments meet at the start of the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Join {
    Corner,
    /// Where a line goes into a curve.
    Tangent,
    /// A node at an extreme; `true` for leftmost or rightmost.
    Extreme(bool),
    /// A node added because one cubic did not fit.
    Split,
}

#[derive(Clone, Debug)]
pub(super) struct Segment {
    pub curve: bool,
    pub p0: Point,
    pub c1: Point,
    pub c2: Point,
    pub p3: Point,
    pub join: Join,
    /// The samples the segment was fitted to, and the directions out of its two ends.
    samples: Vec<Point>,
    u: Vec2,
    v: Vec2,
}

pub(super) struct Spec {
    /// Type height in working pixels.
    pub h: f64,
    /// Working pixels of one pixel of the picture.
    pub pixel: f64,
    pub tolerance: f64,
    pub corners: f64,
}

fn at(points: &[Point], i: usize) -> Point {
    points.get(i).copied().unwrap_or_default()
}

fn round(points: &[Point], i: isize) -> Point {
    at(points, i.rem_euclid(points.len().max(1) as isize) as usize)
}

fn unit(v: Vec2) -> Vec2 {
    let l = v.hypot();
    if l > 1e-9 { v / l } else { Vec2::new(1.0, 0.0) }
}

fn angle_between(a: Vec2, b: Vec2) -> f64 {
    a.cross(b).atan2(a.dot(b)).abs().to_degrees()
}

fn length(points: &[Point]) -> f64 {
    points.windows(2).map(|w| (at(w, 1) - at(w, 0)).hypot()).sum()
}

/// Points evenly `step` apart along the open polyline, its ends kept.
fn even(points: &[Point], step: f64) -> Vec<Point> {
    let mut out: Vec<Point> = points.first().copied().into_iter().collect();
    for w in points.windows(2) {
        let (a, b) = (at(w, 0), at(w, 1));
        let k = ((b - a).hypot() / step).round().max(1.0) as usize;
        out.extend((1..=k.min(100_000)).map(|j| a + (b - a) * (j as f64 / k.min(100_000) as f64)));
    }
    out
}

/// The middle and the main direction of the points.
fn axis(points: &[Point]) -> (Point, Vec2) {
    let n = points.len().max(1) as f64;
    let (sx, sy) = points.iter().fold((0.0, 0.0), |(x, y), p| (x + p.x, y + p.y));
    let middle = Point::new(sx / n, sy / n);
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for p in points {
        let d = *p - middle;
        xx += d.x * d.x;
        xy += d.x * d.y;
        yy += d.y * d.y;
    }
    let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    (middle, Vec2::new(angle.cos(), angle.sin()))
}

/// The segments of the closed contour, in order.
pub(super) fn fit(contour: &[Point], spec: &Spec) -> Vec<Segment> {
    let mut closed = contour.to_vec();
    closed.extend(contour.first().copied());
    let around = length(&closed);
    let step = (STEP_SHARE * spec.h).max(LEAST_STEP).max(around / MOST_SAMPLES);
    let mut points = even(&closed, step);
    points.pop();
    if points.len() < 8 {
        return Vec::new();
    }
    let corners = corners(&points, step, spec);
    let n = points.len();
    let mut segments = Vec::new();
    if corners.is_empty() {
        // Round all over: start at the lowest point, which is an extreme.
        let lowest = (0..n).min_by(|&a, &b| at(&points, a).y.total_cmp(&at(&points, b).y)).unwrap_or(0);
        let span: Vec<Point> = (0..=n).map(|i| round(&points, (lowest + i) as isize)).collect();
        span_segments(&span, step, spec, true, &mut segments);
    } else {
        for (j, &(a, from, _)) in corners.iter().enumerate() {
            let (b, to) = corners.get(j + 1).map(|c| (c.0, c.1)).unwrap_or_else(|| corners.first().map_or((a, from), |c| (c.0 + n, c.1)));
            let b = if b <= a { b + n } else { b };
            let mut span: Vec<Point> = (a..=b).map(|i| round(&points, i as isize)).collect();
            if let Some(p) = span.first_mut() {
                *p = from;
            }
            if let Some(p) = span.last_mut() {
                *p = to;
            }
            let chord = line(from, to, Join::Corner);
            let off = |p: &Point| (*p - from).cross(chord.u).abs();
            if length(&span) < SHORT_EDGE_SHARE * spec.h && span.iter().all(|p| off(p) <= spec.tolerance) {
                segments.push(chord);
                continue;
            }
            // Leave out the rounded part next to each corner.
            let r = (ROUNDED_SHARE * spec.h).min(0.25 * length(&span));
            let last = span.len().saturating_sub(1);
            let kept: Vec<Point> = span
                .iter()
                .enumerate()
                .filter(|&(i, p)| i == 0 || i == last || ((*p - from).hypot() > r && (*p - to).hypot() > r))
                .map(|(_, p)| *p)
                .collect();
            let kept = if kept.len() > 5 { even(&kept, step) } else { even(&span, step) };
            span_segments(&kept, step, spec, false, &mut segments);
        }
    }
    merge(&mut segments, spec);
    segments
}

/// A corner: the sample, the place and the turn in degrees.
type Corner = (usize, Point, f64);

/// The corners in order: those the long arms see, and where the
/// short arms see two or more in the reach of one of them (or one far from all), those instead.
fn corners(points: &[Point], step: f64, spec: &Spec) -> Vec<Corner> {
    let n = points.len();
    let least = LEAST_ARM_PIXELS * spec.pixel;
    let long = (ARM_SHARE * spec.h).max(least);
    let mut out = corners_of(points, step, spec, long, spec.corners);
    let fine = corners_of(points, step, spec, (SHORT_ARM_SHARE * spec.h).max(least), spec.corners.max(SHORT_TURN));
    let reach = long / step;
    let near = |a: usize, b: usize| {
        let d = a.abs_diff(b) % n.max(1);
        (d.min(n - d) as f64) < reach
    };
    for c in out.clone() {
        let inside: Vec<Corner> = fine.iter().copied().filter(|f| near(f.0, c.0) && f.2 >= SPLIT_TURN).collect();
        if inside.len() >= 2 {
            out.retain(|o| o.0 != c.0);
            out.extend(inside.into_iter().filter(|f| !out.iter().any(|o| o.0 == f.0)).collect::<Vec<_>>());
        }
    }
    let apart: Vec<Corner> = fine.iter().copied().filter(|f| !out.iter().any(|o| near(f.0, o.0))).collect();
    out.extend(apart);
    out.sort_by_key(|c| c.0);
    out.dedup_by_key(|c| c.0);
    out
}

fn corners_of(points: &[Point], step: f64, spec: &Spec, length: f64, turn: f64) -> Vec<Corner> {
    let n = points.len();
    let mut k = ((length / step) as usize).max(3);
    let gap = ((GAP_SHARE * spec.h / step).min(k as f64 * 0.25) as usize).max(1);
    if n < 4 * k {
        k = (n / 8).max(2);
    }
    let arm = |i: usize, sign: isize| {
        let q: Vec<Point> = (gap..=gap + k).map(|j| round(points, i as isize + sign * j as isize)).collect();
        let (middle, mut direction) = axis(&q);
        if direction.dot(at(&q, q.len().saturating_sub(1)) - at(&q, 0)) < 0.0 {
            direction = -direction;
        }
        (middle, direction)
    };
    let turns: Vec<f64> = (0..n).map(|i| 180.0 - angle_between(arm(i, 1).1, arm(i, -1).1)).collect();
    let mut order: Vec<usize> = (0..n).filter(|&i| turns.get(i).is_some_and(|&t| t >= turn)).collect();
    order.sort_by(|&a, &b| turns.get(b).copied().unwrap_or(0.0).total_cmp(&turns.get(a).copied().unwrap_or(0.0)));
    let mut chosen: Vec<usize> = Vec::new();
    for i in order {
        let apart = |&j: &usize| {
            let d = i.abs_diff(j);
            d.min(n - d) as f64 > 0.8 * k as f64
        };
        if !chosen.iter().all(apart) {
            continue;
        }
        // A round end turns as much, but slowly: short arms must see most of the turn too.
        let short = (k / 2).max(2) as isize;
        let ahead = round(points, i as isize + short) - round(points, i as isize + 1);
        let behind = round(points, i as isize - short) - round(points, i as isize - 1);
        if 180.0 - angle_between(ahead, behind) > SHARP_PART * turns.get(i).copied().unwrap_or(180.0) {
            chosen.push(i);
        }
    }
    chosen.sort_unstable();
    chosen
        .into_iter()
        .map(|i| {
            let ((m1, u), (m2, v)) = (arm(i, 1), arm(i, -1));
            let cross = u.cross(v);
            let mut place = at(points, i);
            if cross.abs() > 0.3 {
                let meet = m1 + u * ((m2 - m1).cross(v) / cross);
                if (meet - place).hypot() < CORNER_REACH_SHARE * spec.h {
                    place = meet;
                }
            }
            (i, place, turns.get(i).copied().unwrap_or(0.0))
        })
        .collect()
}

/// Whether the points lie on one straight line: none further than `off` from it, and no bow to
/// one side larger than `bow`.
fn is_straight(points: &[Point], off: f64, bow: f64) -> bool {
    let (middle, direction) = axis(points);
    let normal = Vec2::new(-direction.y, direction.x);
    let half = points.iter().map(|p| (*p - middle).dot(direction).abs()).fold(1e-9, f64::max);
    // Fit `offset = a + b t + c t²` with t from -1 to 1: c is the bow.
    let (mut s0, mut s1, mut s2, mut s3, mut s4) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut d0, mut d1, mut d2) = (0.0, 0.0, 0.0);
    for p in points {
        let d = (*p - middle).dot(normal);
        if d.abs() > off {
            return false;
        }
        let t = (*p - middle).dot(direction) / half;
        let t2 = t * t;
        s0 += 1.0;
        s1 += t;
        s2 += t2;
        s3 += t2 * t;
        s4 += t2 * t2;
        d0 += d;
        d1 += d * t;
        d2 += d * t2;
    }
    let det = s0 * (s2 * s4 - s3 * s3) - s1 * (s1 * s4 - s3 * s2) + s2 * (s1 * s3 - s2 * s2);
    if det.abs() < 1e-9 {
        return true;
    }
    let c = (s0 * (s2 * d2 - d1 * s3) - s1 * (s1 * d2 - d1 * s2) + d0 * (s1 * s3 - s2 * s2)) / det;
    c.abs() <= bow
}

/// The longest straight run within `points[from..=to]`, at least `least` samples long.
fn longest_run(points: &[Point], from: usize, to: usize, least: usize, off: f64, bow: f64) -> Option<(usize, usize)> {
    let least = least.max(4);
    let straight = |i: usize, j: usize| points.get(i..=j).is_some_and(|p| is_straight(p, off, bow));
    let mut best: Option<(usize, usize)> = None;
    let mut i = from;
    while i + least <= to {
        let mut lo = i + least;
        if straight(i, lo) {
            if straight(i, to) {
                lo = to;
            } else {
                let mut hi = to;
                while hi - lo > 1 {
                    let middle = (lo + hi) / 2;
                    if straight(i, middle) {
                        lo = middle;
                    } else {
                        hi = middle;
                    }
                }
            }
            if best.is_none_or(|(a, b)| lo - i > b - a) {
                best = Some((i, lo));
            }
        }
        i += (least / 6).max(1);
    }
    best
}

fn line(a: Point, b: Point, join: Join) -> Segment {
    let u = unit(b - a);
    Segment { curve: false, p0: a, c1: a, c2: b, p3: b, join, samples: vec![a, b], u, v: -u }
}

/// The segments of one span between two corners (`closed`: a contour without corners, which
/// starts at its lowest point).
fn span_segments(q: &[Point], step: f64, spec: &Spec, closed: bool, out: &mut Vec<Segment>) {
    let m = q.len().saturating_sub(1);
    if m == 0 {
        return;
    }
    let first = out.len();
    let tol = spec.tolerance;
    let start_join = if closed { Join::Extreme(false) } else { Join::Corner };
    let least_line = LINE_SHARE * spec.h;
    // Straight runs, longest first.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let chord = (at(q, m) - at(q, 0)).hypot();
    if !closed
        && (m < 4
            || (chord > 0.9 * length(q)
                && longest_run(q, 0, m, (WHOLE_PART * m as f64) as usize, tol * LINE_PART * 1.6, tol * BOW_PART * 1.6).is_some()))
    {
        runs.push((0, m));
    } else {
        let mut todo = vec![(0, m)];
        while let Some((a, b)) = todo.pop() {
            if ((b - a) as f64) * step < least_line {
                continue;
            }
            let Some((mut i, mut j)) = longest_run(q, a, b, (least_line / step) as usize, tol * LINE_PART, tol * BOW_PART) else { continue };
            let w = at(q, j) - at(q, i);
            let angle = w.y.atan2(w.x).abs().to_degrees() % 90.0;
            let near = angle.min(90.0 - angle) < NEAR_AXIS;
            if w.hypot() <= least_line * if near { 1.0 } else { SLANTED_LINE_FACTOR } {
                continue;
            }
            i = if i - a > 3 { i + 1 } else { a };
            j = if b - j > 3 { j - 1 } else { b };
            runs.push((i, j));
            todo.push((a, i));
            todo.push((j, b));
        }
        runs.sort_unstable();
    }
    // The curves between the runs.
    let mut items: Vec<(bool, usize, usize)> = Vec::new();
    let mut done = 0;
    for &(i, j) in runs.iter().chain([(m, m)].iter()) {
        if i > done {
            items.push((false, done, i));
        }
        if j > i {
            items.push((true, i, j));
        }
        done = done.max(j);
    }
    let direction_of = |&(_, i, j): &(bool, usize, usize)| {
        let p = q.get(i..=j).unwrap_or(q);
        let (_, mut d) = axis(p);
        if d.dot(at(q, j) - at(q, i)) < 0.0 {
            d = -d;
        }
        d
    };
    let line_item = |k: Option<usize>| k.and_then(|k| items.get(k)).filter(|item| item.0);
    for (k, item) in items.iter().enumerate() {
        let &(is_line, i, j) = item;
        if is_line {
            let (middle, _) = axis(q.get(i..=j).unwrap_or(q));
            let d = direction_of(item);
            let on = |p: Point| middle + d * (p - middle).dot(d);
            let join = if i > 0 { Join::Tangent } else { start_join };
            out.push(line(on(at(q, i)), on(at(q, j)), join));
            continue;
        }
        let x = q.get(i..=j).unwrap_or(q);
        let before = line_item(k.checked_sub(1)).map(direction_of);
        let after = line_item(Some(k + 1)).map(direction_of);
        let level_at = |a: usize, b: usize| Vec2::new(if at(x, b).x < at(x, a).x { -1.0 } else { 1.0 }, 0.0);
        let end = x.len().saturating_sub(1);
        let start = before.or_else(|| (closed && i == 0).then(|| level_at(0, end.min(5))));
        let finish = after.map(|d| -d).or_else(|| (closed && j == m).then(|| -level_at(end.saturating_sub(5), end)));
        let join = match (i > 0, before.is_some()) {
            (false, _) => start_join,
            (true, true) => Join::Tangent,
            (true, false) => Join::Split,
        };
        let mut pieces: Vec<(usize, Option<Vec2>, Join)> = vec![(0, start, join)];
        for (t, sideways) in extremes(x, step, spec) {
            let along = |v: f64| if v < 0.0 { -1.0 } else { 1.0 };
            let (a, b) = (at(x, t.saturating_sub(6)), at(x, (t + 6).min(end)));
            let d = if sideways { Vec2::new(0.0, along(b.y - a.y)) } else { Vec2::new(along(b.x - a.x), 0.0) };
            pieces.push((t, Some(d), Join::Extreme(sideways)));
        }
        for (p, &(t0, d0, join)) in pieces.iter().enumerate() {
            let (t1, d1) = pieces.get(p + 1).map_or((end, finish), |&(t, d, _)| (t, d.map(|d| -d)));
            add_curve(x.get(t0..=t1).unwrap_or(x), d0, d1, join, spec, step, 0, out);
        }
    }
    // The first segment of a span starts at a corner.
    if let Some(s) = out.get_mut(first) {
        s.join = start_join;
    }
}

/// Where the piece turns back in x (`true`) or y: the middle of the flat part.
fn extremes(x: &[Point], step: f64, spec: &Spec) -> Vec<(usize, bool)> {
    let n = x.len();
    let smooth: Vec<Point> = (0..n)
        .map(|i| {
            let (mut sx, mut sy, mut sw) = (0.0, 0.0, 0.0);
            for j in i.saturating_sub(6)..(i + 7).min(n) {
                let d = (j as f64 - i as f64) / 2.0;
                let w = (-0.5 * d * d).exp();
                sx += w * at(x, j).x;
                sy += w * at(x, j).y;
                sw += w;
            }
            Point::new(sx / sw, sy / sw)
        })
        .collect();
    let mut found = Vec::new();
    for sideways in [true, false] {
        let v: Vec<f64> = smooth.iter().map(|p| if sideways { p.x } else { p.y }).collect();
        let value = |i: usize| v.get(i).copied().unwrap_or(0.0);
        let back = EXTREME_PART * spec.tolerance;
        let (mut high, mut low, mut way) = (0, 0, 0);
        for t in 0..v.len() {
            if value(t) > value(high) {
                high = t;
            }
            if value(t) < value(low) {
                low = t;
            }
            let turned = if way >= 0 && value(high) - value(t) > back {
                way = -1;
                Some((high, 1.0))
            } else if way <= 0 && value(t) - value(low) > back {
                way = 1;
                Some((low, -1.0))
            } else {
                None
            };
            let Some((peak, sign)) = turned else { continue };
            (high, low) = (t, t);
            if peak == 0 {
                continue;
            }
            let flat = |i: usize| sign * (value(peak) - value(i)) < 0.12 * spec.tolerance;
            let mut a = peak;
            while a > 0 && flat(a - 1) {
                a -= 1;
            }
            let mut b = peak;
            while b + 1 < v.len() && flat(b + 1) {
                b += 1;
            }
            found.push(((a + b) / 2, sideways));
        }
    }
    let margin = EXTREME_MARGIN_SHARE * spec.h / step;
    found.retain(|&(t, _)| t as f64 > margin && (n.saturating_sub(1 + t)) as f64 > margin);
    found.sort_unstable();
    found.dedup_by(|next, kept| ((next.0 - kept.0) as f64) * step < EXTREME_APART_SHARE * spec.h);
    found
}

/// The direction the samples leave their first point in (`end`: their last one, looking back).
fn leaving(q: &[Point], end: bool, step: f64, spec: &Spec) -> Vec2 {
    let n = q.len();
    let k = ((n as f64 * 0.18) as usize + 1).min((0.06 * spec.h / step) as usize + 1).clamp(3, n.saturating_sub(1).max(3));
    let nth = |i: usize| if end { at(q, n.saturating_sub(1 + i)) } else { at(q, i) };
    let sum = (1..=k.min(n.saturating_sub(1))).fold(Vec2::ZERO, |sum, i| sum + unit(nth(i) - nth(0)));
    unit(sum)
}

/// One cubic through the ends of the samples with the given directions, and its largest
/// distance from them with the sample where it is.
fn cubic(q: &[Point], u: Vec2, v: Vec2) -> (Point, Point, f64, usize) {
    let (a, b) = (at(q, 0), at(q, q.len().saturating_sub(1)));
    let total = length(q).max(1e-9);
    let chord = (b - a).hypot();
    let mut run = 0.0;
    let mut previous = a;
    let mut t: Vec<f64> = q
        .iter()
        .map(|&p| {
            run += (p - previous).hypot();
            previous = p;
            run / total
        })
        .collect();
    let (mut c1, mut c2) = (a + u * (total / 3.0), b + v * (total / 3.0));
    let point = |c1: Point, c2: Point, t: f64| {
        let s = 1.0 - t;
        (a.to_vec2() * (s * s * s) + c1.to_vec2() * (3.0 * s * s * t) + c2.to_vec2() * (3.0 * s * t * t) + b.to_vec2() * (t * t * t)).to_point()
    };
    for _ in 0..12 {
        // Least squares for the two handle lengths.
        let (mut xx, mut xy, mut yy, mut xr, mut yr) = (1e-6, 0.0, 1e-6, 1e-6 * total / 3.0, 1e-6 * total / 3.0);
        for (p, &t) in q.iter().zip(&t) {
            let s = 1.0 - t;
            let (b1, b2) = (3.0 * s * s * t, 3.0 * s * t * t);
            let rest = *p - point(a, b, t);
            xx += b1 * b1 * u.dot(u);
            xy += b1 * b2 * u.dot(v);
            yy += b2 * b2 * v.dot(v);
            xr += b1 * u.dot(rest);
            yr += b2 * v.dot(rest);
        }
        let det = xx * yy - xy * xy;
        let (mut l1, mut l2) = if det.abs() > 1e-12 { ((xr * yy - xy * yr) / det, (xx * yr - xr * xy) / det) } else { (total / 3.0, total / 3.0) };
        l1 = l1.clamp(0.08 * chord, 1.1 * chord.max(total / 2.0));
        l2 = l2.clamp(0.08 * chord, 1.1 * chord.max(total / 2.0));
        (c1, c2) = (a + u * l1, b + v * l2);
        // Move each sample's place on the curve towards the nearest.
        let mut least = 0.0;
        for (p, t) in q.iter().zip(t.iter_mut()) {
            let s = 1.0 - *t;
            let d = (c1 - a) * (3.0 * s * s) + (c2 - c1) * (6.0 * s * *t) + (b - c2) * (3.0 * *t * *t);
            let off = point(c1, c2, *t) - *p;
            *t = (*t - off.dot(d) / (d.dot(d) + 1e-9)).clamp(least, 1.0);
            least = *t;
        }
        if let Some(t) = t.first_mut() {
            *t = 0.0;
        }
        if let Some(t) = t.last_mut() {
            *t = 1.0;
        }
    }
    let (mut worst, mut where_) = (0.0, 0);
    for (i, (p, &t)) in q.iter().zip(&t).enumerate() {
        let e = (point(c1, c2, t) - *p).hypot();
        if e > worst {
            (worst, where_) = (e, i);
        }
    }
    (c1, c2, worst, where_)
}

/// `y` as one cubic, or as several where one does not fit.
#[allow(clippy::too_many_arguments)]
fn add_curve(y: &[Point], u: Option<Vec2>, v: Option<Vec2>, join: Join, spec: &Spec, step: f64, depth: usize, out: &mut Vec<Segment>) {
    let n = y.len();
    let (a, b) = (at(y, 0), at(y, n.saturating_sub(1)));
    if n < 4 || length(y) < 0.012 * spec.h {
        if (b - a).hypot() > 1e-6 {
            out.push(line(a, b, join));
        }
        return;
    }
    let du = u.unwrap_or_else(|| leaving(y, false, step, spec));
    let dv = v.unwrap_or_else(|| leaving(y, true, step, spec));
    let (c1, c2, error, worst) = cubic(y, du, dv);
    let allowed = spec.tolerance * if depth == 0 { 1.0 } else { 1.3 };
    if error <= allowed || depth >= MOST_SPLITS || n < 16 {
        out.push(Segment { curve: true, p0: a, c1, c2, p3: b, join, samples: y.to_vec(), u: du, v: dv });
        return;
    }
    let k = worst.clamp(n / 4, n * 3 / 4);
    let w = ((0.03 * spec.h / step) as usize).max(3);
    let through = unit(at(y, (k + w).min(n - 1)) - at(y, k.saturating_sub(w)));
    add_curve(y.get(..=k).unwrap_or(y), u, Some(-through), join, spec, step, depth + 1, out);
    add_curve(y.get(k..).unwrap_or(y), Some(through), v, Join::Split, spec, step, depth + 1, out);
}

/// `a` then `b` as one segment, where the outline does not need the node between them.
fn joined(a: &Segment, b: &Segment, spec: &Spec) -> Option<Segment> {
    if b.join == Join::Corner {
        return None;
    }
    if !a.curve && !b.curve {
        let straight = angle_between(a.u, b.u) < 3.0;
        return straight.then(|| line(a.p0, b.p3, a.join));
    }
    if !(a.curve && b.curve) {
        return None;
    }
    let mut samples = a.samples.clone();
    samples.extend(b.samples.iter().skip(1).copied());
    let (c1, c2, error, _) = cubic(&samples, a.u, b.v);
    let allowed = match b.join {
        Join::Split => spec.tolerance,
        // A node at an extreme goes only where the outline barely comes back from it.
        Join::Extreme(sideways) => {
            let along = |p: Point| if sideways { p.x } else { p.y };
            let (from, here, to) = (along(a.p0), along(b.p0), along(b.p3));
            let stands_out = (here - from.max(to)).max(from.min(to) - here);
            if stands_out > 0.6 * spec.tolerance {
                return None;
            }
            0.9 * spec.tolerance
        }
        _ => return None,
    };
    (error <= allowed).then(|| Segment { curve: true, p0: a.p0, c1, c2, p3: b.p3, join: a.join, samples, u: a.u, v: b.v })
}

fn merge(segments: &mut Vec<Segment>, spec: &Spec) {
    let mut i = 1;
    while i < segments.len() {
        match (segments.get(i - 1), segments.get(i)) {
            (Some(a), Some(b)) => match joined(a, b, spec) {
                Some(one) => {
                    if let Some(a) = segments.get_mut(i - 1) {
                        *a = one;
                    }
                    segments.remove(i);
                }
                None => i += 1,
            },
            _ => i += 1,
        }
    }
}
