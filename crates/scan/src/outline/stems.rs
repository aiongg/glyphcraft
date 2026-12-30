//! The nodes joined, lines made exactly upright or level, stems measured and set to a width.

use glyphcraft_geom::{Point, Vec2};

use super::shape::{Join, Segment};

/// Degrees from upright or level within which a line is made exact; twice this for short lines.
const SNAP: f64 = 2.2;
/// Lines shorter than this share of the type height are left as they are.
const SHORTEST_SNAP: f64 = 0.03;
/// Lines shorter than this share of the type height have twice the snap angle.
const SHORT_LINE: f64 = 0.15;
/// Widest stem, as a share of the type height.
const WIDEST_STEM: f64 = 0.3;
/// Least length of each side of a stem, as a share of the type height.
const LEAST_SIDE: f64 = 0.09;
/// Part of the shorter side that the other side must run beside.
const BESIDE: f64 = 0.5;

/// A stem in working pixels, with the lines of its two sides as (contour, segment).
pub(super) struct Found {
    pub upright: bool,
    pub width: f64,
    pub at: f64,
    low: (usize, usize),
    high: (usize, usize),
}

fn along(p: Point, upright: bool) -> (f64, f64) {
    if upright { (p.x, p.y) } else { (p.y, p.x) }
}

fn shift(upright: bool, by: f64) -> Vec2 {
    if upright { Vec2::new(by, 0.0) } else { Vec2::new(0.0, by) }
}

/// Moves the node at the start of segment `i` to `to`, with the handles on both sides.
fn move_node(shape: &mut [Segment], i: usize, to: Point) {
    let n = shape.len();
    if n == 0 {
        return;
    }
    let by = to - shape.get(i % n).map_or(to, |s| s.p0);
    if let Some(s) = shape.get_mut(i % n) {
        s.p0 = to;
        s.c1 += by;
    }
    if let Some(s) = shape.get_mut((i + n - 1) % n) {
        s.p3 = to;
        s.c2 += by;
    }
}

/// Makes the segments of each contour meet in one node each, lines near upright or level exact,
/// and handles next to a line its continuation.
pub(super) fn straighten(shapes: &mut [Vec<Segment>], h: f64) {
    for shape in shapes {
        let n = shape.len();
        if n == 0 {
            continue;
        }
        for i in 0..n {
            let (Some(a), Some(b)) = (shape.get((i + n - 1) % n), shape.get(i)) else { continue };
            let node = match (a.curve, b.curve) {
                (false, true) => a.p3,
                (true, false) => b.p0,
                _ => a.p3.midpoint(b.p0),
            };
            let (from, to) = (node - a.p3, node - b.p0);
            if let Some(a) = shape.get_mut((i + n - 1) % n) {
                a.p3 = node;
                a.c2 += from;
            }
            if let Some(b) = shape.get_mut(i) {
                b.p0 = node;
                b.c1 += to;
            }
        }
        for _ in 0..2 {
            for i in 0..n {
                let Some(s) = shape.get(i).filter(|s| !s.curve) else { continue };
                let (a, b) = (s.p0, s.p3);
                let w = b - a;
                let long = w.hypot();
                if long < SHORTEST_SNAP * h {
                    continue;
                }
                let within = if long > SHORT_LINE * h { SNAP } else { 2.0 * SNAP };
                let angle = w.y.atan2(w.x).to_degrees().rem_euclid(180.0);
                let (mut a2, mut b2) = (a, b);
                if (angle - 90.0).abs() < within {
                    a2.x = (a.x + b.x) / 2.0;
                    b2.x = a2.x;
                } else if angle.min(180.0 - angle) < within {
                    a2.y = (a.y + b.y) / 2.0;
                    b2.y = a2.y;
                } else {
                    continue;
                }
                move_node(shape, i, a2);
                move_node(shape, i + 1, b2);
            }
        }
        for i in 0..n {
            let (Some(before), Some(s), Some(after)) = (shape.get((i + n - 1) % n).cloned(), shape.get(i).cloned(), shape.get((i + 1) % n).cloned())
            else {
                continue;
            };
            if !s.curve {
                continue;
            }
            let continued = |from: Point, node: Point, handle: Point| {
                let d = node - from;
                if d.hypot() > 1e-9 { node + d / d.hypot() * (handle - node).hypot() } else { handle }
            };
            if let Some(out) = shape.get_mut(i) {
                if !before.curve && s.join != Join::Corner {
                    out.c1 = continued(before.p0, s.p0, s.c1);
                }
                if !after.curve && after.join != Join::Corner {
                    out.c2 = continued(after.p3, s.p3, s.c2);
                }
            }
        }
    }
}

/// The stems between two exact lines that run beside each other with ink between them.
pub(super) fn measure(shapes: &[Vec<Segment>], h: f64) -> Vec<Found> {
    let mut out = Vec::new();
    for upright in [true, false] {
        // (place across, from, to, ink on the higher side, contour, segment)
        let mut sides = Vec::new();
        for (c, shape) in shapes.iter().enumerate() {
            for (i, s) in shape.iter().enumerate().filter(|(_, s)| !s.curve) {
                let ((x0, y0), (x1, y1)) = (along(s.p0, upright), along(s.p3, upright));
                if (x1 - x0).abs() > 1e-6 || (y1 - y0).abs() < LEAST_SIDE * h {
                    continue;
                }
                // Ink is on the left of travel: above a line going right, right of a line going down.
                let higher = if upright { y1 < y0 } else { y1 > y0 };
                sides.push((x0, y0.min(y1), y0.max(y1), higher, c, i));
            }
        }
        let beside = |a: &(f64, f64, f64, bool, usize, usize), b: &(f64, f64, f64, bool, usize, usize)| {
            a.2.min(b.2) - a.1.max(b.1) >= BESIDE * (a.2 - a.1).min(b.2 - b.1)
        };
        for low in sides.iter().filter(|s| s.3) {
            let nearest = sides.iter().filter(|s| !s.3 && s.0 > low.0 && beside(low, s)).min_by(|a, b| a.0.total_cmp(&b.0));
            let Some(high) = nearest else { continue };
            // No other side of the same kind lies between them.
            if high.0 - low.0 > WIDEST_STEM * h || sides.iter().any(|s| s.3 && s.0 > low.0 && s.0 < high.0 && beside(high, s)) {
                continue;
            }
            out.push(Found { upright, width: high.0 - low.0, at: (low.0 + high.0) / 2.0, low: (low.4, low.5), high: (high.4, high.5) });
        }
    }
    out
}

/// Gives every stem of a direction the asked width, about its middle.
pub(super) fn set_widths(shapes: &mut [Vec<Segment>], found: &[Found], upright: Option<f64>, level: Option<f64>) {
    let mut moved: Vec<(bool, usize, usize)> = Vec::new();
    for stem in found {
        let Some(width) = (if stem.upright { upright } else { level }) else { continue };
        for ((c, i), by) in [(stem.low, -(width - stem.width) / 2.0), (stem.high, (width - stem.width) / 2.0)] {
            if moved.contains(&(stem.upright, c, i)) {
                continue;
            }
            moved.push((stem.upright, c, i));
            let Some(shape) = shapes.get_mut(c) else { continue };
            let n = shape.len().max(1);
            for node in [i, (i + 1) % n] {
                if let Some(p) = shape.get(node).map(|s| s.p0) {
                    move_node(shape, node, p + shift(stem.upright, by));
                }
            }
        }
    }
}
