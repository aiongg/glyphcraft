//! Which contour of one drawing corresponds to which of another: the area statistics of a contour,
//! the minimum-cost matching of two lists of them, and whether another order than the stored one
//! matches better. The contour-order audit check and the compatibility query share it.
//!
//! Ported from fontTools 4.66.1 (`varLib/interpolatable.py`, `interpolatableHelpers.py`,
//! `interpolatableTestContourOrder.py`, `pens/statisticsPen.py`), Copyright (c) 2017 Just van Rossum
//! and the fontTools authors, MIT License. fontTools integrates the area moments with generated
//! closed forms; here they are integrated with six-point Gauss–Legendre quadrature, which is exact
//! for the polynomials a cubic segment gives. The minimum-cost matching is the Hungarian method,
//! where fontTools calls SciPy.

use kurbo::{BezPath, PathEl, Point};

use crate::segment::{NodePoint, NodeType};

/// Most contours and components [`better_order`] matches (the matching takes cubic time).
pub const MAX_MATCHED_CONTOURS: usize = 256;

/// The statistics vectors of one shape: of its outline and of its control polygon.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moments {
    pub green: [f64; 6],
    pub control: [f64; 6],
}

/// One segment of a contour, from the end of the one before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Line(Point),
    Quad(Point, Point),
    Cubic(Point, Point, Point),
}

impl Op {
    pub fn end(self) -> Point {
        match self {
            Op::Line(p) | Op::Quad(_, p) | Op::Cubic(_, _, p) => p,
        }
    }

    /// The segment halfway to `other`; `None` when the two are of different kinds.
    pub fn lerp(self, other: Op) -> Option<Op> {
        let m = |a: Point, b: Point| a.midpoint(b);
        match (self, other) {
            (Op::Line(a), Op::Line(b)) => Some(Op::Line(m(a, b))),
            (Op::Quad(a, b), Op::Quad(c, d)) => Some(Op::Quad(m(a, c), m(b, d))),
            (Op::Cubic(a, b, c), Op::Cubic(d, e, f)) => Some(Op::Cubic(m(a, d), m(b, e), m(c, f))),
            _ => None,
        }
    }
}

/// A node list as closed contour: its start point, its segments (the last one ending on the start)
/// and the index of the first on-curve node, `None` for a list without one.
#[derive(Clone, Debug, PartialEq)]
pub struct Contour {
    pub start: Point,
    pub ops: Vec<Op>,
    pub first: Option<usize>,
}

impl Contour {
    pub fn moments(&self) -> Moments {
        let mut stats = Stats::new(self.start);
        for op in &self.ops {
            stats.op(*op);
        }
        stats.close();
        stats.moments()
    }
}

fn quads(offs: &[Point], end: Point, out: &mut Vec<Op>) {
    let mut it = offs.iter().peekable();
    while let Some(&c) = it.next() {
        match it.peek() {
            Some(&&next) => out.push(Op::Quad(c, c.midpoint(next))),
            None => out.push(Op::Quad(c, end)),
        }
    }
}

/// Reads a node list as a closed contour.
pub fn contour(list: &[NodePoint]) -> Contour {
    let n = list.len();
    let mut ops = Vec::new();
    let start;
    let first = list.iter().position(|x| x.kind != NodeType::OffCurve);
    match first {
        Some(first) => {
            start = list.get(first).map_or(Point::ZERO, |x| x.point);
            let mut pending: Vec<Point> = Vec::new();
            for step in 1..=n {
                let Some(node) = list.get((first + step) % n) else { continue };
                let p = node.point;
                match node.kind {
                    NodeType::OffCurve => pending.push(p),
                    NodeType::Line => ops.push(Op::Line(p)),
                    NodeType::Curve => match pending.as_slice() {
                        [] => ops.push(Op::Line(p)),
                        [a] => ops.push(Op::Quad(*a, p)),
                        [a, b] => ops.push(Op::Cubic(*a, *b, p)),
                        more => quads(more, p, &mut ops),
                    },
                    NodeType::QCurve => match pending.as_slice() {
                        [] => ops.push(Op::Line(p)),
                        more => quads(more, p, &mut ops),
                    },
                }
                if node.kind != NodeType::OffCurve {
                    pending.clear();
                }
            }
        }
        None => {
            // A closed quadratic contour without on-curve points starts between its last and
            // first off-curve points.
            let offs: Vec<Point> = list.iter().map(|x| x.point).collect();
            start = match (offs.first(), offs.last()) {
                (Some(a), Some(b)) => b.midpoint(*a),
                _ => Point::ZERO,
            };
            quads(&offs, start, &mut ops);
        }
    }
    Contour { start, ops, first }
}

/// The statistics of a drawn outline (a component's), all its contours together.
pub fn outline_moments(outline: Option<&BezPath>) -> Moments {
    let mut stats = Stats::empty();
    let mut started = false;
    for el in outline.into_iter().flat_map(|b| b.elements()) {
        match *el {
            PathEl::MoveTo(p) => {
                if started {
                    stats.close();
                }
                stats.move_to(p);
                started = true;
            }
            PathEl::LineTo(p) => stats.op(Op::Line(p)),
            PathEl::QuadTo(a, p) => stats.op(Op::Quad(a, p)),
            PathEl::CurveTo(a, b, p) => stats.op(Op::Cubic(a, b, p)),
            PathEl::ClosePath => {
                stats.close();
                started = false;
            }
        }
    }
    if started {
        stats.close();
    }
    stats.moments()
}

// ---------------------------------------------------------------------------
// Contour statistics (statisticsPen.py)

/// Six-point Gauss–Legendre nodes and weights on 0…1: exact for polynomials up to degree 11,
/// and the moment integrands of a cubic segment are of degree 11 at most.
const GAUSS: [(f64, f64); 6] = [
    (0.033_765_242_898_423_975, 0.085_662_246_189_585_17),
    (0.169_395_306_766_867_74, 0.180_380_786_524_069_3),
    (0.380_690_406_958_401_5, 0.233_956_967_286_345_53),
    (0.619_309_593_041_598_5, 0.233_956_967_286_345_53),
    (0.830_604_693_233_132_3, 0.180_380_786_524_069_3),
    (0.966_234_757_101_576, 0.085_662_246_189_585_17),
];

/// The area moments of the closed contours drawn so far (Green's theorem: each is the integral of
/// a function of x and y times dx along the outline, with the sign that makes counter-clockwise
/// areas positive), and the control points for the control-polygon statistics.
pub struct Stats {
    area: f64,
    mx: f64,
    my: f64,
    mxx: f64,
    mxy: f64,
    myy: f64,
    start: Point,
    current: Point,
    control: Vec<Point>,
}

impl Stats {
    /// Statistics of one contour that begins at `start`.
    pub fn new(start: Point) -> Self {
        Self { area: 0.0, mx: 0.0, my: 0.0, mxx: 0.0, mxy: 0.0, myy: 0.0, start, current: start, control: vec![start] }
    }

    /// Statistics of an outline whose contours each begin with [`Stats::move_to`].
    pub fn empty() -> Self {
        Self { control: Vec::new(), ..Self::new(Point::ZERO) }
    }

    pub fn move_to(&mut self, p: Point) {
        self.start = p;
        self.current = p;
        self.control.push(p);
    }

    /// Adds a segment to the current contour.
    pub fn op(&mut self, op: Op) {
        let p0 = self.current;
        match op {
            Op::Line(p) => {
                self.cubic(p0, p0.lerp(p, 1.0 / 3.0), p0.lerp(p, 2.0 / 3.0), p);
                self.control.push(p);
            }
            Op::Quad(c, p) => {
                self.cubic(p0, p0.lerp(c, 2.0 / 3.0), p.lerp(c, 2.0 / 3.0), p);
                self.control.extend([c, p]);
            }
            Op::Cubic(a, b, p) => {
                self.cubic(p0, a, b, p);
                self.control.extend([a, b, p]);
            }
        }
        self.current = op.end();
    }

    /// Closes the current contour with a straight segment where it is open.
    pub fn close(&mut self) {
        if self.current != self.start {
            self.op(Op::Line(self.start));
        }
    }

    fn cubic(&mut self, p0: Point, p1: Point, p2: Point, p3: Point) {
        for (t, w) in GAUSS {
            let mt = 1.0 - t;
            let (b0, b1, b2, b3) = (mt * mt * mt, 3.0 * mt * mt * t, 3.0 * mt * t * t, t * t * t);
            let x = b0 * p0.x + b1 * p1.x + b2 * p2.x + b3 * p3.x;
            let y = b0 * p0.y + b1 * p1.y + b2 * p2.y + b3 * p3.y;
            let dx = 3.0 * (mt * mt * (p1.x - p0.x) + 2.0 * mt * t * (p2.x - p1.x) + t * t * (p3.x - p2.x));
            let f = -w * dx;
            self.area += f * y;
            self.mx += f * x * y;
            self.my += f * y * y / 2.0;
            self.mxx += f * x * x * y;
            self.mxy += f * x * y * y / 2.0;
            self.myy += f * y * y * y / 3.0;
        }
    }

    /// [`Stats::vectors`] as [`Moments`].
    pub fn moments(&self) -> Moments {
        let (green, control) = self.vectors();
        Moments { green, control }
    }

    /// The statistics vectors of the outline and of its control polygon
    /// (`contour_vector_from_stats`).
    pub fn vectors(&self) -> ([f64; 6], [f64; 6]) {
        let green = if self.area.abs() < 1e-12 {
            [0.0; 6]
        } else {
            let a = self.area;
            let (mean_x, mean_y) = (self.mx / a, self.my / a);
            let var_x = self.mxx / a - mean_x * mean_x;
            let var_y = self.myy / a - mean_y * mean_y;
            let cov = self.mxy / a - mean_x * mean_y;
            vector(a, mean_x, mean_y, var_x, var_y, cov)
        };
        let nodes = &self.control;
        let n = nodes.len();
        let control = if n == 0 {
            [0.0; 6]
        } else {
            let next = nodes.iter().cycle().skip(1);
            let area = nodes.iter().zip(next).map(|(p, q)| p.x * q.y - q.x * p.y).sum::<f64>() / 2.0;
            let count = n as f64;
            let (sx, sy) = nodes.iter().fold((0.0, 0.0), |(x, y), p| (x + p.x, y + p.y));
            let (var_x, var_y, cov) = if n > 1 {
                let sxx: f64 = nodes.iter().map(|p| p.x * p.x).sum();
                let syy: f64 = nodes.iter().map(|p| p.y * p.y).sum();
                let sxy: f64 = nodes.iter().map(|p| p.x * p.y).sum();
                ((sxx - sx * sx / count) / (count - 1.0), (syy - sy * sy / count) / (count - 1.0), (sxy - sx * sy / count) / (count - 1.0))
            } else {
                (0.0, 0.0, 0.0)
            };
            vector(area, sx / count, sy / count, var_x, var_y, cov)
        };
        (finite_or_zero(green), finite_or_zero(control))
    }
}

fn finite_or_zero(v: [f64; 6]) -> [f64; 6] {
    if v.iter().all(|x| x.is_finite()) { v } else { [0.0; 6] }
}

/// `StatisticsBase._update` followed by `contour_vector_from_stats`.
fn vector(area: f64, mean_x: f64, mean_y: f64, var_x: f64, var_y: f64, cov: f64) -> [f64; 6] {
    let (sd_x, sd_y) = (var_x.abs().sqrt(), var_y.abs().sqrt());
    let correlation = if sd_x * sd_y == 0.0 { 0.0 } else { (cov / (sd_x * sd_y)).clamp(-1.0, 1.0) };
    let correlation = if correlation.abs() > 1e-3 { correlation } else { 0.0 };
    let size = area.abs().sqrt();
    [size.copysign(area), mean_x, mean_y, sd_x * 2.0, sd_y * 2.0, correlation * size]
}

// ---------------------------------------------------------------------------
// The contour-order test (interpolatableTestContourOrder.py)

fn cost_matrix(m0: &[[f64; 6]], m1: &[[f64; 6]]) -> Vec<Vec<f64>> {
    m0.iter().map(|a| m1.iter().map(|b| a.iter().zip(b).map(|(x, y)| (y - x) * (y - x)).sum()).collect()).collect()
}

fn cell(g: &[Vec<f64>], i: usize, j: usize) -> f64 {
    g.get(i).and_then(|r| r.get(j)).copied().unwrap_or(f64::INFINITY)
}

/// The minimum-cost perfect matching of a square cost matrix (the Hungarian method with
/// potentials): `matching[row]` is the column. `None` when a cost is not finite.
pub fn min_cost_matching(g: &[Vec<f64>]) -> Option<Vec<usize>> {
    let n = g.len();
    if g.iter().any(|r| r.len() != n || r.iter().any(|v| !v.is_finite())) {
        return None;
    }
    // 1-based, column 0 is the virtual start.
    let mut u = vec![0.0f64; n + 1];
    let mut v = vec![0.0f64; n + 1];
    let mut p = vec![0usize; n + 1];
    let mut way = vec![0usize; n + 1];
    for i in 1..=n {
        *p.get_mut(0)? = i;
        let mut j0 = 0usize;
        let mut minv = vec![f64::INFINITY; n + 1];
        let mut used = vec![false; n + 1];
        // Each round adds one column to the tree, so at most n + 1 rounds.
        let mut rounds = 0;
        loop {
            rounds += 1;
            if rounds > n + 1 {
                return None;
            }
            *used.get_mut(j0)? = true;
            let i0 = *p.get(j0)?;
            let row = i0.checked_sub(1)?;
            let mut delta = f64::INFINITY;
            let mut j1 = 0usize;
            for j in 1..=n {
                if *used.get(j)? {
                    continue;
                }
                let cur = cell(g, row, j - 1) - u.get(i0)? - v.get(j)?;
                if cur < *minv.get(j)? {
                    *minv.get_mut(j)? = cur;
                    *way.get_mut(j)? = j0;
                }
                if *minv.get(j)? < delta {
                    delta = *minv.get(j)?;
                    j1 = j;
                }
            }
            if j1 == 0 {
                return None;
            }
            for j in 0..=n {
                if *used.get(j)? {
                    let row = *p.get(j)?;
                    *u.get_mut(row)? += delta;
                    *v.get_mut(j)? -= delta;
                } else {
                    *minv.get_mut(j)? -= delta;
                }
            }
            j0 = j1;
            if *p.get(j0)? == 0 {
                break;
            }
        }
        for _ in 0..=n {
            let j1 = *way.get(j0)?;
            *p.get_mut(j0)? = *p.get(j1)?;
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }
    let mut matching = vec![0usize; n];
    for j in 1..=n {
        let row = *p.get(j)?;
        *matching.get_mut(row.checked_sub(1)?)? = j - 1;
    }
    Some(matching)
}

/// The best matching, its cost and the cost of keeping the stored order (`matching_for_vectors`).
fn matching_for(m0: &[[f64; 6]], m1: &[[f64; 6]]) -> Option<(Vec<usize>, f64, f64)> {
    let g = cost_matrix(m0, m1);
    let matching = min_cost_matching(&g)?;
    let cost = matching.iter().enumerate().map(|(i, &j)| cell(&g, i, j)).sum();
    let identity = (0..g.len()).map(|i| cell(&g, i, i)).sum();
    Some((matching, cost, identity))
}

/// How well two outlines' shapes correspond in their stored order: the score (1 when no other order
/// is better, below 1 the lower the better another order is) and, when another order is cheaper, the
/// matching: `matching[i]` is the shape of `g1` that pairs with shape `i` of `g0`. Lists of different
/// lengths, of fewer than two or of more than [`MAX_MATCHED_CONTOURS`] shapes score 1.
pub fn better_order(g0: &[Moments], g1: &[Moments]) -> (f64, Option<Vec<usize>>) {
    let n = g0.len();
    if n <= 1 || n > MAX_MATCHED_CONTOURS || g1.len() != n {
        return (1.0, None);
    }
    let control0: Vec<[f64; 6]> = g0.iter().map(|x| x.control).collect();
    let control1: Vec<[f64; 6]> = g1.iter().map(|x| x.control).collect();
    let green0: Vec<[f64; 6]> = g0.iter().map(|x| x.green).collect();
    let green1: Vec<[f64; 6]> = g1.iter().map(|x| x.green).collect();
    let Some((m_control, cost_control, id_control)) = matching_for(&control0, &control1) else { return (1.0, None) };
    if cost_control == id_control {
        return (1.0, None);
    }
    let Some((m_green, cost_green, id_green)) = matching_for(&green0, &green1) else { return (1.0, None) };
    if cost_green == id_green {
        return (1.0, None);
    }
    // Contours that only run the other way are the start-point test's business.
    let flipped = |v: &[[f64; 6]]| -> Vec<[f64; 6]> {
        v.iter()
            .map(|x| {
                let mut y = *x;
                y[0] = -y[0];
                y
            })
            .collect()
    };
    if matching_for(&control0, &flipped(&control1)).is_some_and(|(_, c, i)| c == i) {
        return (1.0, None);
    }
    if matching_for(&green0, &flipped(&green1)).is_some_and(|(_, c, i)| c == i) {
        return (1.0, None);
    }
    let (matching, cost, identity) =
        if cost_control * id_green < cost_green * id_control { (m_control, cost_control, id_control) } else { (m_green, cost_green, id_green) };
    let score = if identity != 0.0 { cost / identity } else { 1.0 };
    (score, Some(matching))
}
