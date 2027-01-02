//! Scaling that keeps the strokes.
//!
//! [`keep`], along the medial axis: points that face each other across the ink are the ribs of the strokes' centre line.
//! The drawing is scaled, each rib is given its own length again, square to its stroke, and all nodes settle where that
//! disturbs the drawing least (linear least squares). The white between two strokes keeps a part of what plain scaling
//! leaves. No node is added, removed or reordered.
//!
//! [`blend`], with a second drawing of the same letter: the two are blended and scaled so that upright and level strokes
//! both come out right.
//!
//! The letters of an italic are taken upright first and slanted again afterwards ([`Scaling::slant`]), so that their strokes
//! are measured along the slant and keep its angle.
//!
//! Where the result crosses itself and the drawing did not, both try again with thinner strokes, down to plain scaling;
//! [`keep`] also where an edge comes out bent ([`bent`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use glyphcraft_geom::{Point, Vec2};

/// The largest coordinate taken, in font units.
pub const MAX_COORDINATE: f64 = 1_000_000.0;

/// Why strokes cannot be kept.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("a coordinate is not a number")]
    NotFinite,
    #[error("a coordinate ({0}) is beyond ±{MAX_COORDINATE}")]
    OutOfRange(f64),
    #[error("the paths have {0} nodes, too many to keep their strokes")]
    TooManyNodes(usize),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Line,
    Curve,
    QCurve,
    OffCurve,
}

/// A node, as the model lists them: off-curve nodes come before the on-curve node that ends their segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub point: Point,
    pub kind: NodeKind,
}

impl Node {
    fn on_curve(&self) -> bool {
        self.kind != NodeKind::OffCurve
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contour {
    pub closed: bool,
    pub nodes: Vec<Node>,
}

fn check(v: f64) -> Result<(), Error> {
    if !v.is_finite() {
        return Err(Error::NotFinite);
    }
    if v.abs() > MAX_COORDINATE {
        return Err(Error::OutOfRange(v));
    }
    Ok(())
}

/// Most nodes of one drawing.
pub const MAX_MEDIAL_NODES: usize = 3000;
/// Most multiplications of one factorization.
const MAX_FACTOR_WORK: u64 = 1_500_000_000;
/// Lines a curved piece counts as when crossings are looked for.
const FLAT: usize = 8;
/// Most pairs of lines one crossing test compares.
const CROSSING_WORK: usize = 20_000_000;
/// The least and the most a drawing is scaled by.
pub const SCALES: (f64, f64) = (0.05, 20.0);
/// The part of the asked thickness that each further try gives up.
const STEP: f64 = 0.05;
/// The most a letter leans to the side for one unit up.
const STEEPEST: f64 = 2.0;
/// How near two paths lie to count as touching, in font units.
const TOUCH: f64 = 0.5;
/// The widest gap between two paths, in parts of the em, that may close when strokes are kept: as drawn, and as plain
/// scaling leaves it. A dot that stops just short of its bar is within both; a stencil bridge or an inline is wider as
/// drawn.
const JOINS_DRAWN: f64 = 0.015;
const JOINS_SCALED: f64 = 0.01;
/// A white wider than this as drawn, in parts of the em, is a counter and stays open, also between two paths that may join.
const COUNTER: f64 = 0.05;
/// The least part of a counter, as plain scaling leaves it, that kept strokes leave.
const COUNTER_LEFT: f64 = 0.25;

/// The most an edge may turn, sideways in parts of its length, and how far its end moves by that at least, in parts of
/// the em, to show: any edge, and one that is upright or level.
const EDGE_TURNS: (f64, f64) = (0.12, 0.009);
const SQUARE_TURNS: (f64, f64) = (0.03, 0.004);
/// The most a handle may turn.
const HANDLE_TURNS: f64 = 0.25;

/// How far two handles may be from one line, sideways in parts of their length, for a node that counts as smooth.
const SMOOTH: f64 = 0.035;

/// A closed path that touches no other and has no hollow counts as a dot up to this size, in parts of the em, and while it
/// is no more than this many times longer one way than the other.
const DOT: (f64, f64) = (0.25, 1.7);

/// Ink is that of a stroke seen across when it goes on, square to that, for at least this part of the distance between the two edges.
const SQUARE_TO: f64 = 0.7;
/// In how many places of the distance that is looked for, and from which part of them on all of it is the stroke: near the
/// rounded end of a stroke the ink goes on less.
const THICK_SPOTS: usize = 24;
const ALL_STROKE: f64 = 2.0 / 3.0;
/// The part of its width that a plain upright stroke fills at least, as in a sans I, and the part of its height that a level one
/// does, also where it swings like a tilde: see [`Mark`].
const UPRIGHT_FILLS: f64 = 0.9;
const LEVEL_FILLS: f64 = 0.5;
/// The part of the width of a comma that its head has at least, in how many heights the head is looked for, and how much of a
/// circle around its middle is ink.
const HEAD: f64 = 0.7;
const HEAD_SPOTS: usize = 24;
const HEAD_ROUND: f64 = 0.8;
/// How far to the side of its head, in parts of its width, the tail of a comma is at least. A straight quote goes straight down.
const TAIL_ASIDE: f64 = 0.1;

/// An upright stroke with a [`Hook`]: how far from the side of the drawing its edge may lie, in units, and the part of the height that
/// edge has at least.
const HOOK_EDGE: f64 = 1.0;
const HOOK_HEIGHT: f64 = 0.5;
/// How far from the top or the bottom that edge may end, in thicknesses of the stroke, where the stroke ends by itself: its end may be slanted.
const HOOK_END: f64 = 0.5;
/// What is thicker across than this many times the stroke runs along the tail, from its cut end to the far side of the stroke.
const HOOK_ALONG: f64 = 1.25;
/// A straight level stroke longer than this many times the thickness of the upright one is a bar, as of an L, and no tail.
const HOOK_BAR: f64 = 1.5;
/// How far the tail reaches, in thicknesses of the stroke: up to the first the stroke grows wholly around its middle, and from the second
/// on not at all, as the side of a wide letter stays. Up to the third the end of the tail goes out too, the more the shorter it is: without
/// a tail both sides go out alike.
const HOOK_REACH: (f64, f64) = (3.5, 5.0);
const HOOK_SHORT: f64 = 2.0;

/// Weights of the equations.
const RIB: f64 = 6.0;
/// A rib that crosses more than the stroke.
const BESIDE: f64 = 1.0;
const TURN: f64 = 12.0;
const ALONG: f64 = 0.12;
const REST: f64 = 0.25;
const EDGE: f64 = 60.0;
const TINY: f64 = 8.0;
const HANDLE: f64 = 1.5;
const SERIF: f64 = 8.0;
const WHITE: f64 = 14.0;
/// The whites on the two sides of a stroke shrink by the same factor.
const EVEN: f64 = 3.0;
const SHORT: f64 = 10.0;
/// A node between two straight edges that go on nearly in one line keeps its place along it.
const PLACE: f64 = 12.0;
/// Up to the first turn, in degrees, it does so wholly, and from the second on not at all.
const GOES_ON: (f64, f64) = (15.0, 30.0);
/// A level stroke without white on both sides stays at its height.
const HEIGHT: f64 = 1.0;
/// The part of the white of plain scaling that stays at least.
const ROOM: f64 = 0.55;
/// Most pieces from the edge of a serif to the stroke: a tip, a flank and a bracket, with rounded corners.
const FOOT_PIECES: usize = 5;
/// How far a height of the font may be from the letter's own top or bottom, in parts of the em, for what stands on it to stay.
const EDGES: f64 = 0.05;
/// How far it may be from the top or bottom of a part that lies under or over the rest, as the body of an i under its dot.
const PART_EDGES: f64 = 0.02;
/// The end of a stroke in the ink of another path.
const INSIDE: f64 = 8.0;
/// The thickest stroke, in parts of the em, that another one ends in.
const BURIED: f64 = 0.30;
/// Most passes of the solver.
const PASSES: usize = 9;

/// Shares of the thickness and length before: 1 keeps them.
#[derive(Clone, Copy, Debug)]
pub struct Shares {
    pub upright: f64,
    pub level: f64,
    pub serif_length: f64,
    pub serif_thickness: f64,
}

/// What a scaling is told.
#[derive(Clone, Debug)]
pub struct Scaling {
    pub x: f64,
    pub y: f64,
    pub em: f64,
    /// The heights serifs stand on or hang from: the baseline, x-height and cap height.
    pub heights: Vec<f64>,
    pub shares: Shares,
    /// How far the letter leans to the side for one unit up ([`leaning`]); it leans as much afterwards.
    pub slant: f64,
    /// How thick the upright strokes of the font are, in units. A thicker dot gets as many units heavier or lighter as they do, both
    /// ways, and a thinner one its share. Without it every dot gets its share.
    pub stem: Option<f64>,
}

/// A drawing scaled, as if about (0, 0).
#[derive(Clone, Debug)]
pub struct Kept {
    /// A place for each node, in the order given.
    pub points: Vec<Vec<Point>>,
    /// The part of the asked thickness the strokes got: 1 all of it, 0 none, which is plain scaling.
    pub share: f64,
    /// How much farther than plain scaling puts them the left and the right side are out: only in a drawing of nothing but plain
    /// upright strokes, dots and commas, as a sans I, a period or quotes, and strokes with a tail or a hook, as a sans l or j.
    pub wider: (f64, f64),
}

// ── The drawing ─────────────────────────────────────────────────────────────────────────────────

/// A control point: between two nodes, `w` of the way (an implied point of a quadratic spline), or one node.
#[derive(Clone, Copy)]
struct Ctrl {
    a: usize,
    b: usize,
    w: f64,
}

impl Ctrl {
    fn node(a: usize) -> Self {
        Self { a, b: a, w: 0.0 }
    }

    fn halfway(a: usize, b: usize) -> Self {
        Self { a, b, w: 0.5 }
    }
}

/// A Bézier piece: 2, 3 or 4 control points.
#[derive(Clone)]
struct Piece {
    c: Vec<Ctrl>,
}

/// A point as a sum of nodes.
type Sum = Vec<(usize, f64)>;

fn at(points: &[Point], i: usize) -> Point {
    points.get(i).copied().unwrap_or(Point::ZERO)
}

fn value(points: &[Point], sum: &Sum) -> Point {
    sum.iter().fold(Point::ZERO, |p, &(i, k)| p + at(points, i).to_vec2() * k)
}

fn bernstein(n: usize, t: f64) -> [f64; 4] {
    let u = 1.0 - t;
    match n {
        2 => [u, t, 0.0, 0.0],
        3 => [u * u, 2.0 * u * t, t * t, 0.0],
        _ => [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t],
    }
}

fn derivative(n: usize, t: f64) -> [f64; 4] {
    let u = 1.0 - t;
    match n {
        2 => [-1.0, 1.0, 0.0, 0.0],
        3 => [-2.0 * u, 2.0 * u - 2.0 * t, 2.0 * t, 0.0],
        _ => [-3.0 * u * u, 3.0 * u * u - 6.0 * u * t, 6.0 * u * t - 3.0 * t * t, 3.0 * t * t],
    }
}

impl Piece {
    fn sum(&self, weights: [f64; 4]) -> Sum {
        let mut out = Sum::with_capacity(4);
        for (c, k) in self.c.iter().zip(weights) {
            for (i, k) in [(c.a, k * (1.0 - c.w)), (c.b, k * c.w)] {
                match out.iter_mut().find(|(j, _)| *j == i) {
                    Some((_, sum)) => *sum += k,
                    None if k != 0.0 => out.push((i, k)),
                    None => {}
                }
            }
        }
        out
    }

    fn point(&self, t: f64) -> Sum {
        self.sum(bernstein(self.c.len(), t))
    }

    fn nodes(&self) -> impl Iterator<Item = usize> + '_ {
        self.c.iter().flat_map(|c| [c.a, c.b])
    }

    fn end(&self, points: &[Point], last: bool) -> Point {
        let c = if last { self.c.last() } else { self.c.first() };
        c.map_or(Point::ZERO, |c| at(points, c.a).lerp(at(points, c.b), c.w))
    }
}

struct Drawing {
    points: Vec<Point>,
    /// The pieces of each closed contour.
    contours: Vec<Vec<Piece>>,
    /// Nodes that are on the outline.
    on: Vec<usize>,
    /// Nodes that lie on one another and stay so.
    joined: Vec<(usize, usize)>,
    /// +1 when the ink lies left of the outer contours.
    side: f64,
    /// The pairs of contours of one direction that touch or overlap: one ink, and each a stroke of its own.
    fused: BTreeSet<(usize, usize)>,
    /// The pairs that stop just short of one another and may join: no narrow white between them is held.
    loose: BTreeSet<(usize, usize)>,
}

/// The pieces of a closed contour whose first node is number `base`.
fn pieces(contour: &Contour, base: usize) -> Vec<Piece> {
    let n = contour.nodes.len();
    let on: Vec<usize> = contour.nodes.iter().enumerate().filter(|(_, k)| k.on_curve()).map(|(i, _)| i).collect();
    let mut out = Vec::new();
    if on.is_empty() {
        // A quadratic ring of off-curve nodes only.
        for i in 0..n {
            let (a, b, c) = (base + i, base + (i + 1) % n.max(1), base + (i + 2) % n.max(1));
            out.push(Piece { c: vec![Ctrl::halfway(a, b), Ctrl::node(b), Ctrl::halfway(b, c)] });
        }
        return out;
    }
    for (k, &from) in on.iter().enumerate() {
        let to = on.get((k + 1) % on.len()).copied().unwrap_or(from);
        let mut off = Vec::new();
        let mut i = (from + 1) % n;
        while i != to && off.len() < n {
            off.push(base + i);
            i = (i + 1) % n;
        }
        let (start, end) = (Ctrl::node(base + from), Ctrl::node(base + to));
        let quad = contour.nodes.get(to).is_some_and(|k| k.kind == NodeKind::QCurve);
        match off.as_slice() {
            [] => out.push(Piece { c: vec![start, end] }),
            [a, b] if !quad => out.push(Piece { c: vec![start, Ctrl::node(*a), Ctrl::node(*b), end] }),
            _ => {
                let mut start = start;
                for (j, &c) in off.iter().enumerate() {
                    let stop = off.get(j + 1).map_or(end, |&next| Ctrl::halfway(c, next));
                    out.push(Piece { c: vec![start, Ctrl::node(c), stop] });
                    start = stop;
                }
            }
        }
    }
    out
}

fn drawing(contours: &[Contour]) -> Result<Drawing, Error> {
    let count = contours.iter().map(|c| c.nodes.len()).fold(0, usize::saturating_add);
    if count > MAX_MEDIAL_NODES {
        return Err(Error::TooManyNodes(count));
    }
    let mut d = Drawing {
        points: Vec::with_capacity(count),
        contours: Vec::new(),
        on: Vec::new(),
        joined: Vec::new(),
        side: 1.0,
        fused: BTreeSet::new(),
        loose: BTreeSet::new(),
    };
    let mut widest = 0.0f64;
    for contour in contours {
        let base = d.points.len();
        for (i, node) in contour.nodes.iter().enumerate() {
            check(node.point.x)?;
            check(node.point.y)?;
            d.points.push(node.point);
            if contour.closed && node.on_curve() {
                d.on.push(base + i);
            }
        }
        // Open paths are drawn with no ink of their own: they scale plainly.
        if !contour.closed || contour.nodes.len() < 2 {
            continue;
        }
        let mut list = pieces(contour, base);
        list.retain(|piece| {
            // A line or a curve without length.
            let start = piece.end(&d.points, false);
            let still = piece.c.iter().all(|c| c.w == 0.0 && at(&d.points, c.a).distance(start) <= 0.01);
            if still {
                d.joined.extend(piece.c.iter().zip(piece.c.iter().skip(1)).map(|(a, b)| (a.a, b.a)));
            }
            !still
        });
        let ends: Vec<Point> = list.iter().map(|p| p.end(&d.points, false)).collect();
        let area: f64 = ends.iter().zip(ends.iter().cycle().skip(1)).map(|(a, b)| a.x * b.y - b.x * a.y).sum();
        if area.abs() > widest {
            (widest, d.side) = (area.abs(), if area > 0.0 { 1.0 } else { -1.0 });
        }
        d.contours.push(list);
    }
    d.fused = fused(&d, TOUCH);
    Ok(d)
}

/// The lines of a contour, with each curve cut in [`FLAT`].
fn flattened(d: &Drawing, list: &[Piece]) -> Vec<(Point, Point)> {
    let mut lines = Vec::new();
    for piece in list {
        let steps = if piece.c.len() == 2 { 1 } else { FLAT };
        let mut last = value(&d.points, &piece.point(0.0));
        for i in 1..=steps {
            let next = value(&d.points, &piece.point(i as f64 / steps as f64));
            lines.push((last, next));
            last = next;
        }
    }
    lines
}

fn area(lines: &[(Point, Point)]) -> f64 {
    lines.iter().map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f64>() / 2.0
}

fn bounds_of(lines: &[(Point, Point)]) -> [f64; 4] {
    lines.iter().fold(NO_BOX, |r, (a, _)| [r[0].min(a.x), r[1].min(a.y), r[2].max(a.x), r[3].max(a.y)])
}

const NO_BOX: [f64; 4] = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];

fn around(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// Whether two lines cross or come within `within` of one another.
fn touching((a, b): (Point, Point), (c, d): (Point, Point), within: f64) -> bool {
    let side = |a: Point, b: Point, c: Point| (b - a).cross(c - a);
    let near = |p: Point, a: Point, b: Point| {
        let e = b - a;
        let t = ((p - a).dot(e) / e.hypot2().max(1e-12)).clamp(0.0, 1.0);
        p.distance(a + e * t) <= within
    };
    (side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0) || near(c, a, b) || near(d, a, b) || near(a, c, d) || near(b, c, d)
}

/// The pairs of contours of one direction that come within `within` of one another or overlap. Pairs beyond [`CROSSING_WORK`] compared lines are left out.
fn fused(d: &Drawing, within: f64) -> BTreeSet<(usize, usize)> {
    let all: Vec<Vec<(Point, Point)>> = d.contours.iter().map(|list| flattened(d, list)).collect();
    let boxes: Vec<[f64; 4]> = all.iter().map(|l| bounds_of(l)).collect();
    let areas: Vec<f64> = all.iter().map(|l| area(l)).collect();
    let mut out = BTreeSet::new();
    let mut work = 0usize;
    for (i, (a, (at_a, area_a))) in all.iter().zip(boxes.iter().zip(&areas)).enumerate() {
        for (j, (b, (at_b, area_b))) in all.iter().zip(boxes.iter().zip(&areas)).enumerate().skip(i + 1) {
            let apart = at_a[0] > at_b[2] + within || at_b[0] > at_a[2] + within || at_a[1] > at_b[3] + within || at_b[1] > at_a[3] + within;
            work = work.saturating_add(if apart { 1 } else { a.len().saturating_mul(b.len()) });
            if work > CROSSING_WORK {
                return out;
            }
            if apart || area_a * area_b <= 0.0 {
                continue;
            }
            // One wholly inside the other lies over it too.
            let inside = |from: &[(Point, Point)], of: &[(Point, Point)]| {
                let lines: Vec<Fine> = of.iter().map(|&(a, b)| Fine { piece: 0, t0: 0.0, t1: 0.0, a, b }).collect();
                from.first().is_some_and(|(p, _)| inked(&lines, *p))
            };
            if a.iter().any(|&p| b.iter().any(|&q| touching(p, q, within))) || inside(a, b) || inside(b, a) {
                out.insert((i, j));
            }
        }
    }
    out
}

// ── Ribs ────────────────────────────────────────────────────────────────────────────────────────

/// Two points that face each other: across ink (a rib) or across white.
#[derive(Clone)]
struct Pair {
    piece: usize,
    from: Sum,
    to: Sum,
    /// The direction the distance is measured in, in the scaled drawing.
    dir: Vec2,
    /// The stroke's normal before scaling.
    normal: Vec2,
    /// The distance before: of the rib as drawn, of the white as plainly scaled.
    length: f64,
    /// What a rib crosses beside the stroke, as plainly scaled: the flag in front of a stem, the serif on both sides of it.
    beside: f64,
    other: usize,
}

struct Fine {
    piece: usize,
    t0: f64,
    t1: f64,
    a: Point,
    b: Point,
}

struct Facing {
    ribs: Vec<Pair>,
    whites: Vec<Pair>,
    /// The whites on the two sides of an upright or level stroke, at one place of it.
    between: Vec<(Pair, Pair)>,
}

/// Where the ray from `p` along `dir` meets the line `a`–`b`: the distance and the place on the line.
fn hit(p: Point, dir: Vec2, a: Point, b: Point) -> Option<(f64, f64)> {
    let (e, w) = (b - a, a - p);
    let den = dir.cross(e);
    if den.abs() <= 1e-9 {
        return None;
    }
    let (along, on) = (w.cross(e) / den, w.cross(dir) / den);
    (-1e-6..=1.000_001).contains(&on).then_some((along, on))
}

struct Reach {
    most: f64,
    least: f64,
}

/// Whether `p` lies in the ink.
fn inked(fine: &[Fine], p: Point) -> bool {
    let turns = fine.iter().filter(|f| (f.a.y > p.y) != (f.b.y > p.y)).fold(0i32, |turns, f| {
        let x = f.a.x + (p.y - f.a.y) / (f.b.y - f.a.y) * (f.b.x - f.a.x);
        match (x > p.x, f.b.y > f.a.y) {
            (false, _) => turns,
            (true, true) => turns + 1,
            (true, false) => turns - 1,
        }
    });
    turns != 0
}

/// The ribs and the whites of the drawing. A white between two paths that may join counts from `counter` on.
fn facing(d: &Drawing, flat: &[&Piece], s: Vec2, reach: &Reach, counter: f64, whites: bool) -> Facing {
    let mut fine = Vec::new();
    for (k, piece) in flat.iter().enumerate() {
        let steps: usize = match piece.c.len() {
            2 => 1,
            3 => 16,
            _ => 24,
        };
        let mut last = value(&d.points, &piece.point(0.0));
        for i in 0..steps {
            let (t0, t1) = (i as f64 / steps as f64, (i + 1) as f64 / steps as f64);
            let next = value(&d.points, &piece.point(t1));
            fine.push(Fine { piece: k, t0, t1, a: last, b: next });
            last = next;
        }
    }
    let scaled = |v: Vec2| Vec2::new(v.x * s.x, v.y * s.y);
    // The contour of each piece.
    let contour: Vec<usize> = d.contours.iter().enumerate().flat_map(|(i, list)| list.iter().map(move |_| i)).collect();
    let other_stroke = |k: usize, f: &Fine| {
        let (a, b) = (contour.get(k).copied().unwrap_or(0), contour.get(f.piece).copied().unwrap_or(0));
        d.fused.contains(&(a.min(b), a.max(b)))
    };
    let no_white = |k: usize, f: &Fine, wide: f64| {
        let (a, b) = (contour.get(k).copied().unwrap_or(0), contour.get(f.piece).copied().unwrap_or(0));
        wide <= counter && d.loose.contains(&(a.min(b), a.max(b)))
    };
    // The lines of each contour, which lie together in `fine`.
    let lines: Vec<&[Fine]> = {
        let end = |i: usize| fine.partition_point(|f| contour.get(f.piece).is_some_and(|&c| c < i));
        (0..d.contours.len()).map(|i| fine.get(end(i)..end(i + 1)).unwrap_or(&[])).collect()
    };
    let chord = |k: usize| flat.get(k).map_or(0.0, |piece| piece.end(&d.points, false).distance(piece.end(&d.points, true)));
    // Whether the ink of another path begins where the piece `k` has `p`, seen along `way`, out of its own ink.
    let ends_in_ink = |k: usize, p: Point, way: Vec2| {
        let own = contour.get(k).copied().unwrap_or(0);
        lines.iter().enumerate().any(|(c, lines)| d.fused.contains(&edges(own, c)) && inked(lines, p + way))
    };
    // From one end of a stroke to the other that lies in the stroke it joins: how long it is, not how thick. A branch that
    // kept this length would come out of its stem on the far side.
    let lengthwise = |(k, from): (usize, Point), (other, to): (usize, Point), n: Vec2| {
        let length = from.distance(to);
        !d.fused.is_empty() && chord(k) < length && chord(other) < length && (ends_in_ink(k, from, -n) || ends_in_ink(other, to, n))
    };
    // How much of `length` from `p` along `n` is the thickness of a stroke: where the ink goes on square to it. From the cut end of a
    // flag to the far side of the stem it is on, or from one end of a serif to the other, that is the stem alone. The rest is how
    // long the flag or serif is; kept too, it would push the rest of the letter away.
    let thick = |p: Point, n: Vec2, length: f64| {
        let side = Vec2::new(-n.y, n.x);
        let goes_on = |part: f64| {
            let spot = p + n * (length * part);
            let ink = |way: Vec2| {
                let hits = fine.iter().filter_map(|f| hit(spot, way, f.a, f.b)).map(|(l, _)| l).filter(|l| *l > 0.0 && *l < length);
                // Where another path only runs through the ink, the ink goes on.
                hits.filter(|l| !inked(&fine, spot + way * (l + 1.0))).fold(length, f64::min)
            };
            inked(&fine, spot) && ink(side) + ink(-side) >= SQUARE_TO * length
        };
        if [0.25, 0.5, 0.75].into_iter().all(goes_on) {
            return length;
        }
        let spots = (0..THICK_SPOTS).filter(|i| goes_on((*i as f64 + 0.5) / THICK_SPOTS as f64)).count();
        let part = spots as f64 / THICK_SPOTS as f64;
        if part >= ALL_STROKE { length } else { length * part }
    };
    // How far the line faces against `n`: -1 squarely.
    let opposed = |f: &Fine, n: Vec2| {
        let e = f.b - f.a;
        n.dot(Vec2::new(-e.y, e.x)) * d.side / e.hypot().max(1e-9)
    };
    let mut out = Facing { ribs: Vec::new(), whites: Vec::new(), between: Vec::new() };
    // The edges on the two sides of each white of `out.between`.
    let mut sides = Vec::new();
    for (k, piece) in flat.iter().enumerate() {
        let spots: &[f64] =
            if piece.c.len() == 2 { &[0.03, 0.2, 0.4, 0.6, 0.8, 0.97] } else { &[0.02, 0.14, 0.26, 0.38, 0.5, 0.62, 0.74, 0.86, 0.98] };
        for &t in spots {
            let from = piece.point(t);
            let p = value(&d.points, &from);
            let tangent = value(&d.points, &piece.sum(derivative(piece.c.len(), t))).to_vec2();
            let length = tangent.hypot();
            if length < 1e-6 {
                continue;
            }
            let n = Vec2::new(-tangent.y, tangent.x) * (d.side / length);
            let nearest_from = |p: Point, dir: Vec2, over: f64| {
                let found = fine.iter().filter_map(|f| hit(p, dir, f.a, f.b).filter(|(l, _)| *l > over).map(|(l, on)| (l, on, f)));
                found.min_by(|a, b| a.0.total_cmp(&b.0))
            };
            let nearest = |dir: Vec2, over: f64, to: f64| {
                let found = fine.iter().filter_map(|f| hit(p, dir, f.a, f.b).filter(|(l, _)| *l > over && *l <= to).map(|(l, on)| (l, on, f)));
                found.min_by(|a, b| a.0.total_cmp(&b.0))
            };
            let other = |f: &Fine, on: f64| flat.get(f.piece).map(|q| q.point(f.t0 + on * (f.t1 - f.t0)));
            // A point under another path has no white before it.
            let buried = !d.fused.is_empty() && inked(&fine, p - n);
            if whites
                && !buried
                && let Some((wide, on, f)) = nearest(-n, reach.least * 0.3, reach.most * 1.6)
                && opposed(f, n) <= -0.6
                && !no_white(k, f, wide)
                && let Some(to) = other(f, on)
            {
                let dir = Vec2::new(-n.x / s.x, -n.y / s.y).normalize();
                let gap = dir.dot(scaled(value(&d.points, &to) - p));
                out.whites.push(Pair { piece: k, from: from.clone(), to, dir, normal: n, length: gap, beside: 0.0, other: f.piece });
            }
            let found = fine
                .iter()
                .filter(|f| opposed(f, n) <= -0.88 && !other_stroke(k, f))
                .filter_map(|f| hit(p, n, f.a, f.b).filter(|(l, _)| *l > reach.least && *l <= reach.most).map(|(l, on)| (l, on, f)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((length, on, f)) = found
                && let Some(to) = other(f, on)
                && !lengthwise((k, p), (f.piece, value(&d.points, &to)), n)
            {
                let dir = Vec2::new(n.x / s.x, n.y / s.y).normalize();
                let of_stroke = if whites { thick(p, n, length) } else { length };
                let beside = dir.dot(scaled(value(&d.points, &to) - p)) * (1.0 - of_stroke / length);
                // The white that begins at `from` and goes `way`, up to the next stroke, however far that is.
                let white = |from: &Sum, way: Vec2| {
                    let start = value(&d.points, from);
                    let (far, on, f) = nearest_from(start, way, reach.least * 0.3)?;
                    if opposed(f, -way) > -0.6
                        || no_white(k, f, far)
                        || [1.0, far / 2.0, far - 1.0].into_iter().any(|at| inked(&fine, start + way * at))
                    {
                        return None;
                    }
                    let to = other(f, on)?;
                    let dir = Vec2::new(way.x / s.x, way.y / s.y).normalize();
                    let gap = dir.dot(scaled(value(&d.points, &to) - start));
                    (gap > reach.least).then(|| Pair { piece: k, from: from.clone(), to, dir, normal: n, length: gap, beside: 0.0, other: f.piece })
                };
                if whites
                    && beside == 0.0
                    && (n.x.abs() > 0.9 || n.y.abs() > 0.9)
                    && let Some(mut before) = white(&from, -n)
                    && let Some(after) = white(&to, n)
                {
                    sides.push((edges(k, before.other), edges(f.piece, after.other)));
                    // The pieces of the stroke itself.
                    (before.piece, before.other) = (k, f.piece);
                    out.between.push((before, after));
                }
                out.ribs.push(Pair { piece: k, from, to, dir, normal: n, length: of_stroke, beside, other: f.piece });
            }
        }
    }
    // Where the white on one side of a stroke is held, the one on its other side is too, however wide, and so on along
    // the row: held alone, a narrow counter would take the room of a wide one.
    let near: BTreeSet<(usize, usize)> = out.whites.iter().map(|w| edges(w.piece, w.other)).collect();
    let mut held = near.clone();
    loop {
        let count = held.len();
        for &(before, after) in &sides {
            if held.contains(&before) || held.contains(&after) {
                held.extend([before, after]);
            }
        }
        if held.len() == count {
            break;
        }
    }
    for ((before, after), (at_before, at_after)) in out.between.iter().zip(&sides) {
        for (white, at) in [(before, at_before), (after, at_after)] {
            if held.contains(at) && !near.contains(at) {
                out.whites.push(white.clone());
            }
        }
    }
    out
}

/// Two pieces, whichever comes first.
fn edges(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

fn median(mut v: Vec<f64>, at_share: f64) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    let k = ((v.len().saturating_sub(1)) as f64 * at_share).round() as usize;
    v.get(k).copied()
}

/// How thick the strokes of this drawing are (the middle one and a heavy one), and so how far a rib may reach.
fn measure(d: &Drawing, flat: &[&Piece], em: f64) -> (f64, Reach) {
    let wide = Reach { most: em * 0.30, least: em * 0.004 };
    let lengths: Vec<f64> = facing(d, flat, Vec2::new(1.0, 1.0), &wide, 0.0, false).ribs.iter().map(|r| r.length).collect();
    let middle = median(lengths.clone(), 0.5).unwrap_or(em * 0.08);
    let heavy = median(lengths, 0.9).unwrap_or(em * 0.1);
    (middle, Reach { most: (heavy * 1.5).min(em * 0.30), least: wide.least })
}

// ── Serifs ──────────────────────────────────────────────────────────────────────────────────────

/// One side of a foot, from the end of its level edge at the height `level` to the stroke: the nodes, and how far it reaches
/// and how thick it is. It begins with a low tip, or as a wedge without one, and goes `inward` by a few pieces, straight
/// or curved, until one goes up more than sideways. `up` is 1 for an edge under its ink, -1 for one over it. `at` is the
/// first piece, and the step to the next.
fn foot(d: &Drawing, list: &[Piece], at: (usize, usize), (level, inward, up): (f64, f64, f64), em: f64) -> Option<(BTreeSet<usize>, (f64, f64))> {
    let (first, way) = at;
    let ends = |p: &Piece| (p.end(&d.points, way != 1), p.end(&d.points, way == 1));
    let mut nodes = BTreeSet::new();
    let mut start = None;
    let (mut reach, mut rise, mut tip) = (0.0, 0.0, 0.0);
    for step in 0..=FOOT_PIECES {
        let piece = list.get((first + step * way) % list.len())?;
        let (from, to) = ends(piece);
        let start = *start.get_or_insert(from);
        let (side, height) = ((to.x - from.x) * inward, to.y - from.y);
        let steep = height.abs() > side.abs();
        if steep && reach > em * 0.012 {
            let thick = if tip > em * 0.008 { tip } else { rise };
            let fits = thick > em * 0.008 && reach < em * 0.2 && rise >= tip * 0.9 && height * up > 0.0;
            return fits.then_some((nodes, (reach, thick)));
        }
        if step == 0 && steep {
            tip = height.abs();
        }
        nodes.extend(piece.nodes());
        reach = (to.x - start.x) * inward;
        rise = (to.y - level) * up;
        // Outward by no more than the rounding of a tip.
        if tip >= em * 0.07 || rise >= em * 0.16 || side < -0.02 * em || height * up < -0.02 * em {
            return None;
        }
    }
    None
}

/// The nodes of each foot: a level edge on one of `heights` with, at one end or both, a way back to the stroke ([`foot`]).
fn serifs(d: &Drawing, heights: &[f64], em: f64, sizes: &mut Vec<(f64, f64)>) -> Vec<BTreeSet<usize>> {
    let mut out = Vec::new();
    for list in &d.contours {
        let n = list.len();
        if n < 5 {
            continue;
        }
        let piece = |i: usize| list.get(i % n);
        for i in 0..n {
            let Some(edge) = piece(i).filter(|p| p.c.len() == 2) else { continue };
            let (a, b) = (edge.end(&d.points, false), edge.end(&d.points, true));
            let level = (a.y - b.y).abs() < em * 0.002 && heights.iter().any(|z| (a.y - z).abs() < em * 0.004);
            if !level || (a.x - b.x).abs() > em * 0.7 {
                continue;
            }
            let mut set: BTreeSet<usize> = BTreeSet::new();
            // The ink lies left of the edge, or right.
            let up = (b.x - a.x).signum() * d.side;
            // Backwards from the edge's start, and forwards from its end.
            for (first, way, inward) in [(i + n - 1, n - 1, b.x - a.x), (i + 1, 1, a.x - b.x)] {
                if let Some((nodes, size)) = foot(d, list, (first, way), (a.y, inward.signum(), up), em) {
                    set.extend(nodes);
                    sizes.push(size);
                }
            }
            if !set.is_empty() {
                set.extend(edge.nodes());
                out.push(set);
            }
        }
    }
    out
}

// ── Solving ─────────────────────────────────────────────────────────────────────────────────────

/// One equation, already weighted: the sum of `terms` should be `rhs`. A term's unknown is `2 * node + axis`.
struct Row {
    terms: Vec<(usize, f64)>,
    rhs: f64,
}

fn row(terms: Vec<(usize, f64)>, rhs: f64, weight: f64) -> Row {
    Row { terms: terms.into_iter().map(|(i, k)| (i, k * weight)).collect(), rhs: rhs * weight }
}

fn across(from: &Sum, to: &Sum, dir: Vec2) -> Vec<(usize, f64)> {
    let mut out = Vec::with_capacity((from.len() + to.len()) * 2);
    for (sum, sign) in [(from, -1.0), (to, 1.0)] {
        for &(i, k) in sum {
            out.push((2 * i, sign * dir.x * k));
            out.push((2 * i + 1, sign * dir.y * k));
        }
    }
    out
}

/// The order of the nodes that keeps those of one equation near one another (reverse Cuthill-McKee).
fn order(links: &[BTreeSet<usize>]) -> Vec<usize> {
    let degree = |i: usize| links.get(i).map_or(0, BTreeSet::len);
    let mut starts: Vec<usize> = (0..links.len()).collect();
    starts.sort_by_key(|&i| degree(i));
    let mut seen = vec![false; links.len()];
    let mut out = Vec::with_capacity(links.len());
    let mut queue = VecDeque::new();
    let visit = |seen: &mut Vec<bool>, i: usize| seen.get_mut(i).is_some_and(|s| !std::mem::replace(s, true));
    for start in starts {
        if visit(&mut seen, start) {
            queue.push_back(start);
        }
        while let Some(i) = queue.pop_front() {
            out.push(i);
            let mut next: Vec<usize> = links.get(i).into_iter().flatten().copied().filter(|&j| visit(&mut seen, j)).collect();
            next.sort_by_key(|&j| degree(j));
            queue.extend(next);
        }
    }
    out.reverse();
    out
}

/// The shape of the normal equations: where each unknown goes, and the first column of each line of the matrix.
struct Shape {
    place: Vec<usize>,
    first: Vec<usize>,
}

impl Shape {
    fn new<'a>(nodes: usize, couplings: impl Iterator<Item = &'a [(usize, f64)]>) -> Result<Self, Error> {
        let couplings: Vec<Vec<usize>> = couplings
            .map(|terms| {
                let mut v: Vec<usize> = terms.iter().map(|(i, _)| i / 2).collect();
                v.sort_unstable();
                v.dedup();
                v
            })
            .collect();
        let mut links = vec![BTreeSet::new(); nodes];
        for c in &couplings {
            for &i in c {
                if let Some(l) = links.get_mut(i) {
                    l.extend(c.iter().copied().filter(|&j| j != i));
                }
            }
        }
        let mut place = vec![0; nodes];
        for (at, node) in order(&links).into_iter().enumerate() {
            if let Some(p) = place.get_mut(node) {
                *p = at;
            }
        }
        let mut first: Vec<usize> = (0..nodes * 2).map(|i| i - i % 2).collect();
        for c in &couplings {
            let low = c.iter().filter_map(|&i| place.get(i)).min().copied().unwrap_or(0) * 2;
            for &i in c {
                let at = place.get(i).copied().unwrap_or(0) * 2;
                for line in [at, at + 1] {
                    if let Some(f) = first.get_mut(line) {
                        *f = (*f).min(low);
                    }
                }
            }
        }
        let work = first.iter().enumerate().map(|(i, f)| ((i - (*f).min(i)) as u64).pow(2)).sum::<u64>();
        if work > MAX_FACTOR_WORK {
            return Err(Error::TooManyNodes(nodes));
        }
        Ok(Self { place, first })
    }

    fn unknown(&self, i: usize) -> usize {
        self.place.get(i / 2).map_or(0, |p| p * 2 + i % 2)
    }

    /// The least-squares solution of `rows` (Cholesky on the lines of the matrix from their first column).
    fn solve<'a>(&self, rows: impl Iterator<Item = &'a Row>) -> Option<Vec<Point>> {
        let mut m: Vec<Vec<f64>> = self.first.iter().enumerate().map(|(i, &f)| vec![0.0; i + 1 - f.min(i)]).collect();
        let mut x = vec![0.0; self.first.len()];
        for r in rows {
            let terms: Vec<(usize, f64)> = r.terms.iter().filter(|t| t.1 != 0.0).map(|&(i, k)| (self.unknown(i), k)).collect();
            for &(i, a) in &terms {
                if let Some(v) = x.get_mut(i) {
                    *v += a * r.rhs;
                }
                let low = self.first.get(i).copied().unwrap_or(0);
                for &(j, b) in &terms {
                    if j <= i
                        && let Some(v) = j.checked_sub(low).and_then(|j| m.get_mut(i)?.get_mut(j))
                    {
                        *v += a * b;
                    }
                }
            }
        }
        for i in 0..m.len() {
            let (done, rest) = m.split_at_mut(i);
            let line = rest.first_mut()?;
            let low = self.first.get(i).copied()?.min(i);
            for j in low..=i {
                let other_low = self.first.get(j).copied()?.min(j);
                let from = low.max(other_low);
                let (head, tail) = line.split_at_mut(j - low);
                let cell = tail.first_mut()?;
                let mine = head.get(from - low..)?;
                if j == i {
                    let square = *cell + 1e-9 - mine.iter().map(|v| v * v).sum::<f64>();
                    *cell = square.max(1e-12).sqrt();
                } else {
                    let other = done.get(j)?;
                    let dot: f64 = mine.iter().zip(other.get(from - other_low..)?).map(|(a, b)| a * b).sum();
                    *cell = (*cell - dot) / other.last()?;
                }
            }
            let sum: f64 = line.iter().zip(x.get(low..i)?).map(|(a, b)| a * b).sum();
            let v = x.get_mut(i)?;
            *v = (*v - sum) / line.last()?;
        }
        for i in (0..m.len()).rev() {
            let line = m.get(i)?;
            let low = self.first.get(i).copied()?.min(i);
            let value = *x.get(i)? / line.last()?;
            *x.get_mut(i)? = value;
            for (v, a) in x.get_mut(low..i)?.iter_mut().zip(line) {
                *v -= a * value;
            }
        }
        self.place.iter().map(|&p| Some(Point::new(*x.get(p * 2)?, *x.get(p * 2 + 1)?)).filter(|p| p.x.is_finite() && p.y.is_finite())).collect()
    }
}

/// The ends of strokes that lie in the ink of another path, or of their own where it runs over itself, stay between its edges, as far along as they were: a bar neither
/// comes out of its stem on the far side nor off it.
fn buried(d: &Drawing, em: f64) -> Vec<Row> {
    let mut work = 0usize;
    let own: Vec<BTreeSet<usize>> = d.contours.iter().map(|list| list.iter().flat_map(Piece::nodes).filter(|i| d.on.contains(i)).collect()).collect();
    let mut rows = Vec::new();
    let all: Vec<(Vec<Fine>, &Vec<Piece>)> = d
        .contours
        .iter()
        .map(|list| {
            let cut = |(k, piece): (usize, &Piece)| {
                let steps = if piece.c.len() == 2 { 1 } else { FLAT };
                let place = |i: usize| value(&d.points, &piece.point(i as f64 / steps as f64));
                let (t, piece) = (|i: usize| i as f64 / steps as f64, k);
                (0..steps).map(|i| Fine { piece, t0: t(i), t1: t(i + 1), a: place(i), b: place(i + 1) }).collect::<Vec<_>>()
            };
            (list.iter().enumerate().flat_map(cut).collect(), list)
        })
        .collect();
    let pairs = d.fused.iter().flat_map(|&(a, b)| [(a, b), (b, a)]).chain((0..d.contours.len()).map(|i| (i, i)));
    for (inner, outer) in pairs {
        let (Some(nodes), Some((fine, list))) = (own.get(inner), all.get(outer)) else { continue };
        work = work.saturating_add(nodes.len().saturating_mul(fine.len()));
        if work > CROSSING_WORK {
            return rows;
        }
        for &i in nodes {
            let p = at(&d.points, i);
            let around = [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)];
            if !around.into_iter().all(|(x, y)| inked(fine, p + Vec2::new(x, y))) {
                continue;
            }
            // The lines that meet in the node are no walls of it.
            let own = |f: &Fine| inner == outer && list.get(f.piece).is_some_and(|piece| piece.nodes().any(|j| j == i));
            for (k, dir) in [(0, Vec2::new(1.0, 0.0)), (1, Vec2::new(0.0, 1.0))] {
                let wall = |dir: Vec2| {
                    let hits =
                        fine.iter().filter(|f| !own(f)).filter_map(|f| hit(p, dir, f.a, f.b).filter(|(l, _)| *l >= 0.0).map(|(l, on)| (l, on, f)));
                    let (far, on, f) = hits.min_by(|a, b| a.0.total_cmp(&b.0))?;
                    Some((far, list.get(f.piece)?.point(f.t0 + on * (f.t1 - f.t0))))
                };
                let Some(((before, low), (after, high))) = wall(-dir).zip(wall(dir)) else { continue };
                // Across the stroke it ends in, not along it.
                if before + after > BURIED * em || before + after < 1.0 {
                    continue;
                }
                let part = before / (before + after);
                let mut terms = vec![(2 * i + k, 1.0)];
                terms.extend(low.iter().map(|&(j, w)| (2 * j + k, -w * (1.0 - part))));
                terms.extend(high.iter().map(|&(j, w)| (2 * j + k, -w * part)));
                rows.push(row(terms, 0.0, INSIDE));
            }
        }
    }
    rows
}

/// Each node between two straight edges in nearly the same direction stays as far along from the one neighbour to the other as it
/// was. Else it could slide down a stem that gets thicker, to where a slanted edge above it meets the stem's new side at the
/// angle it had.
fn in_place(d: &Drawing, s: Vec2, serif: impl Fn(&Piece) -> bool) -> Vec<Row> {
    let mut rows = Vec::new();
    for list in &d.contours {
        for (before, after) in list.iter().zip(list.iter().cycle().skip(1)) {
            let (Some(from), Some(node), Some(to)) = (before.c.first(), after.c.first(), after.c.get(1)) else { continue };
            if before.c.len() != 2 || after.c.len() != 2 || serif(before) || serif(after) {
                continue;
            }
            let place = |c: &Ctrl| {
                let p = at(&d.points, c.a);
                Point::new(p.x * s.x, p.y * s.y)
            };
            let (first, second, whole) = (place(node) - place(from), place(to) - place(node), place(to) - place(from));
            let turn = first.cross(second).atan2(first.dot(second)).abs().to_degrees();
            let length = whole.hypot();
            if length < 1e-6 || turn >= GOES_ON.1 {
                continue;
            }
            let firm = ((GOES_ON.1 - turn) / (GOES_ON.1 - GOES_ON.0)).min(1.0);
            let along = whole / length;
            let part = along.dot(first) / length;
            let terms = [(node, 1.0), (from, part - 1.0), (to, -part)];
            let terms = terms.into_iter().flat_map(|(c, k)| [(2 * c.a, along.x * k), (2 * c.a + 1, along.y * k)]).collect();
            rows.push(row(terms, 0.0, PLACE * firm));
        }
    }
    rows
}

/// What a part of a drawing that stands by itself is when it is one plain stroke. Such a stroke is the whole of the drawing's
/// box, or one side of it, so the box does not hold its edges: it gets its share around its own middle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    /// As of an i, a period or a colon.
    Dot,
    /// A head with a tail, as a comma or a curly quote, and how wide the head is. It is drawn anew, as much larger as its head.
    Comma(f64),
    /// A sans I, a bar, a straight quote, the body of an i.
    Upright,
    /// A hyphen, a dash, each bar of an equal sign, a tilde.
    Level,
    /// An l, j, r or k of a sans: see [`Hook`].
    Hook(Hook),
}

/// One upright stroke that makes up the left or the right side, and a tail or a hook beside it. That side is the edge of a stroke, so it
/// goes out as the stroke gets heavier.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hook {
    /// Whether the stroke is the left side.
    left: bool,
    /// How thick it is.
    stem: f64,
    /// How far the tail reaches beyond it, in parts of its thickness.
    reach: f64,
    /// The height of its lower and of its upper end, where that is a level edge.
    ends: [Option<f64>; 2],
}

impl Hook {
    /// How far the left and the right side go out from where plain scaling by `scale` puts them, with `share` of the stroke kept.
    fn out(&self, scale: f64, share: f64) -> (f64, f64) {
        let half = 0.5 * self.stem * (share - scale);
        let (all, none) = HOOK_REACH;
        let stroke = half * ((none - self.reach) / (none - all)).clamp(0.0, 1.0);
        let tail = half * (1.0 - self.reach / HOOK_SHORT).max(0.0);
        if self.left { (stroke, tail) } else { (tail, stroke) }
    }
}

/// The paths that touch or lie in one another.
struct Part {
    nodes: BTreeSet<usize>,
    /// Left, bottom, right, top.
    bounds: [f64; 4],
    mark: Option<Mark>,
}

impl Part {
    /// Whether it stands on the baseline, or goes below it a little as round dots do.
    fn on_baseline(&self, em: f64) -> bool {
        self.bounds[1].abs() < PART_EDGES * em
    }
}

struct Marks<'a> {
    parts: Vec<Part>,
    /// Whether every part is a dot, a comma or an upright stroke, with a hook or without: then the left and right side of the drawing are
    /// those of strokes.
    sideways: bool,
    /// The nodes whose height the box does not hold.
    unheld: BTreeSet<usize>,
    /// The nodes of the dots and commas, which [`drawn_anew`] places.
    anew: BTreeSet<usize>,
    /// The ribs whose middle stays, and on which axis.
    middles: Vec<(&'a Pair, usize)>,
    /// The ribs, by number, that run along the tail of a hook: how long it is, not how thick.
    along: BTreeSet<usize>,
}

impl Marks<'_> {
    /// Whether the box of the drawing does not hold the node `i` on the axis `k`.
    fn free(&self, i: usize, k: usize) -> bool {
        self.anew.contains(&i) || if k == 0 { self.sideways } else { self.unheld.contains(&i) }
    }

    /// Where the left and the right side of each part with a hook go, for its nodes on the outline, with `share` of the upright strokes kept.
    fn sides(&self, d: &Drawing, scale: f64, share: f64) -> BTreeMap<usize, (f64, f64)> {
        let mut out = BTreeMap::new();
        for part in self.parts.iter().filter(|_| self.sideways) {
            if let Some(Mark::Hook(hook)) = part.mark {
                let by = hook.out(scale, share);
                let to = (part.bounds[0] * scale - by.0, part.bounds[2] * scale + by.1);
                out.extend(d.on.iter().filter(|i| part.nodes.contains(i)).map(|&i| (i, to)));
            }
        }
        out
    }

    /// Whether the edge `way` from the node `i` is the cut end of a plain stroke: as long as the stroke is thick.
    fn cut_end(&self, i: usize, way: Vec2) -> bool {
        self.parts.iter().filter(|part| part.nodes.contains(&i)).any(|part| match part.mark {
            Some(Mark::Upright) => way.x.abs() > way.y.abs(),
            Some(Mark::Level) => way.y.abs() > way.x.abs(),
            _ => false,
        })
    }
}

/// How wide the head of a comma is: the widest place of the path, with a circle of ink around its middle. `None` for a path
/// without one, as a slanted stroke.
fn head(lines: &[(Point, Point)], [left, bottom, right, top]: [f64; 4]) -> Option<f64> {
    let fine: Vec<Fine> = lines.iter().map(|&(a, b)| Fine { piece: 0, t0: 0.0, t1: 0.0, a, b }).collect();
    let chord = |i: usize| {
        let y = bottom + (top - bottom) * (i as f64 + 0.5) / HEAD_SPOTS as f64;
        let mut at: Vec<f64> =
            lines.iter().filter(|(a, b)| (a.y > y) != (b.y > y)).map(|(a, b)| a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x)).collect();
        at.sort_by(f64::total_cmp);
        match at.as_slice() {
            [a, b] => Some((b - a, Point::new((a + b) / 2.0, y))),
            _ => None,
        }
    };
    let chords: Vec<(f64, Point)> = (0..HEAD_SPOTS).filter_map(chord).collect();
    let widest = chords.iter().map(|c| c.0).fold(0.0, f64::max);
    let round = |middle: Point| {
        let way = |i: usize| Vec2::from_angle(i as f64 * std::f64::consts::FRAC_PI_4) * (0.5 * HEAD_ROUND * widest);
        (0..8).all(|i| inked(&fine, middle + way(i)))
    };
    // The head is as wide as that in more than one place.
    let found = chords.iter().any(|(wide, middle)| *wide > 0.95 * widest && round(*middle));
    let (from, to) = chords.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, (_, middle)| (b.0.min(middle.x), b.1.max(middle.x)));
    (found && widest >= HEAD * (right - left) && to - from >= TAIL_ASIDE * widest).then_some(widest)
}

/// The hook of the part that `lists` are the paths of and `ribs` the ribs, if it is one upright stroke with a tail. `line` gives how
/// far a straight piece goes sideways, and 0 for a curve.
fn hook(d: &Drawing, lists: &[&Vec<Piece>], ribs: &[&Pair], [left, bottom, right, top]: [f64; 4], line: impl Fn(usize) -> f64) -> Option<Hook> {
    let across = |r: &Pair| {
        let (a, b) = (value(&d.points, &r.from).x, value(&d.points, &r.to).x);
        (a.min(b), a.max(b))
    };
    let upright: Vec<(f64, f64)> = ribs.iter().filter(|r| r.normal.x.abs() > 0.9 && r.beside == 0.0).map(|r| across(r)).collect();
    let straight = lists.iter().copied().flatten().filter(|piece| piece.c.len() == 2);
    let lines: Vec<(Point, Point)> = straight.map(|piece| (piece.end(&d.points, false), piece.end(&d.points, true))).collect();
    [true, false].into_iter().find_map(|at_left| {
        let side = if at_left { left } else { right };
        let on_side = |x: f64| (x - side).abs() < HOOK_EDGE;
        // The straight edge on that side, from its lower to its upper end.
        let edge = lines.iter().filter(|(a, b)| on_side(a.x) && on_side(b.x));
        let (from, to) = edge.fold((f64::INFINITY, f64::NEG_INFINITY), |y, (a, b)| (y.0.min(a.y).min(b.y), y.1.max(a.y).max(b.y)));
        if to - from < HOOK_HEIGHT * (top - bottom) {
            return None;
        }
        let thick = upright.iter().filter(|(a, b)| on_side(if at_left { *a } else { *b })).map(|(a, b)| b - a).collect();
        let stem = median(thick, 0.5).filter(|stem| *stem > 0.0)?;
        // Whether the stroke ends by itself below and above. One on the right that stands on its own foot is a 1: figures keep one width.
        let free = (from - bottom < HOOK_END * stem, top - to < HOOK_END * stem);
        if !(free.0 || free.1) || (!at_left && free.0) {
            return None;
        }
        let (low, high) = if at_left { (left, left + stem) } else { (right - stem, right) };
        let one = upright.iter().all(|&(a, b)| a < high && b > low);
        let bar = ribs.iter().any(|r| r.normal.y.abs() > 0.9 && line(r.piece).min(line(r.other)) > HOOK_BAR * stem);
        let level = |y: f64| {
            let meets = |p: &Point| on_side(p.x) && (p.y - y).abs() < 0.5;
            lines.iter().any(|(a, b)| (a.y - b.y).abs() < 0.5 && (meets(a) || meets(b)))
        };
        let ends = [(free.0, from), (free.1, to)].map(|(free, y)| (free && level(y)).then_some(y));
        (one && !bar).then_some(Hook { left: at_left, stem, reach: (right - left) / stem - 1.0, ends })
    })
}

/// The parts of `d`, and what each of them is.
fn marks<'a>(
    d: &Drawing,
    flat: &[&Piece],
    ribs: &'a [Pair],
    (dots, feet): (&[BTreeSet<usize>], &[BTreeSet<usize>]),
    heights: &[f64],
    em: f64,
) -> Marks<'a> {
    let lines: Vec<Vec<(Point, Point)>> = d.contours.iter().map(|list| flattened(d, list)).collect();
    let boxes: Vec<[f64; 4]> = lines.iter().map(|l| bounds_of(l)).collect();
    let areas: Vec<f64> = lines.iter().map(|l| area(l) * d.side).collect();
    // The part of each path: a white is one with the path around it.
    let mut part: Vec<usize> = (0..lines.len()).collect();
    let mut join = |a: usize, b: usize| {
        if let (Some(&a), Some(&b)) = (part.get(a), part.get(b)) {
            part.iter_mut().filter(|p| **p == b).for_each(|p| *p = a);
        }
    };
    d.fused.iter().for_each(|&(a, b)| join(a, b));
    let inks: Vec<(usize, &[f64; 4])> = boxes.iter().enumerate().filter(|(i, _)| areas.get(*i).is_some_and(|a| *a > 0.0)).collect();
    for (white, b) in boxes.iter().enumerate().filter(|(i, _)| areas.get(*i).is_some_and(|a| *a <= 0.0)) {
        for (ink, a) in &inks {
            if a[0] <= b[0] && a[1] <= b[1] && a[2] >= b[2] && a[3] >= b[3] {
                join(*ink, white);
            }
        }
    }
    let whole = boxes.iter().fold(NO_BOX, |a, b| around(a, *b));
    let high_enough = |[left, bottom, right, top]: [f64; 4]| top - bottom > DOT.1 * (right - left);
    let mut parts = Vec::new();
    let mut middles = Vec::new();
    let mut along = BTreeSet::new();
    let mut unheld = BTreeSet::new();
    let mut anew = BTreeSet::new();
    let several = part.iter().any(|p| Some(p) != part.first());
    for id in 0..lines.len() {
        let own: Vec<usize> = part.iter().enumerate().filter(|(_, p)| **p == id).map(|(i, _)| i).collect();
        if own.is_empty() {
            continue;
        }
        let nodes: BTreeSet<usize> = own.iter().filter_map(|&i| d.contours.get(i)).flatten().flat_map(Piece::nodes).collect();
        let bounds = own.iter().filter_map(|&i| boxes.get(i)).fold(NO_BOX, |a, b| around(a, *b));
        let [left, bottom, right, top] = bounds;
        let (wide, high) = (right - left, top - bottom);
        let ours: Vec<&Pair> = ribs.iter().filter(|r| flat.get(r.piece).is_some_and(|piece| piece.nodes().all(|i| nodes.contains(&i)))).collect();
        let upright: Vec<&Pair> = ours.iter().copied().filter(|r| r.normal.x.abs() > 0.9 && r.length >= UPRIGHT_FILLS * wide).collect();
        let level: Vec<&Pair> = ours.iter().copied().filter(|r| r.normal.y.abs() > 0.9 && r.length >= LEVEL_FILLS * high).collect();
        let one = own.len() == 1;
        let comma = || {
            let small = wide.max(high) <= DOT.0 * em && high > wide;
            own.first().filter(|_| one && small).and_then(|&i| head(lines.get(i)?, bounds))
        };
        let lists: Vec<&Vec<Piece>> = own.iter().filter_map(|&i| d.contours.get(i)).collect();
        let line = |k: usize| {
            let piece = flat.get(k).filter(|piece| piece.c.len() == 2);
            piece.map_or(0.0, |piece| (piece.end(&d.points, true).x - piece.end(&d.points, false).x).abs())
        };
        // Along a short tail the ink goes on for nearly the whole width, as in a plain stroke.
        let tail = hook(d, &lists, &ours, bounds, line).filter(|hook| hook.reach > 1.0 / UPRIGHT_FILLS - 1.0 && hook.reach < HOOK_REACH.1);
        let mut part = Part { nodes, bounds, mark: None };
        part.mark = if feet.iter().any(|foot| foot.iter().any(|i| part.nodes.contains(i))) {
            tail.map(Mark::Hook)
        } else if one && dots.iter().any(|dot| dot.iter().all(|i| part.nodes.contains(i))) {
            Some(Mark::Dot)
        } else if let Some(head) = comma() {
            Some(Mark::Comma(head))
        } else if !upright.is_empty() && tail.is_none() && (high_enough(bounds) || high_enough(whole)) {
            Some(Mark::Upright)
        } else if !level.is_empty() && wide > DOT.1 * high {
            Some(Mark::Level)
        } else {
            tail.map(Mark::Hook)
        };
        match part.mark {
            Some(Mark::Dot | Mark::Comma(_)) => anew.extend(part.nodes.iter().copied()),
            // One of several bars stays on the baseline, or under the height it reaches, as those of a Xi.
            Some(Mark::Level) if !(several && (bottom.abs() < 1.0 || heights.iter().any(|z| *z > 0.0 && (top - z).abs() < 1.0))) => {
                unheld.extend(part.nodes.iter().copied());
                middles.extend(level.into_iter().map(|r| (r, 1)));
            }
            Some(Mark::Upright) => middles.extend(upright.into_iter().map(|r| (r, 0))),
            Some(Mark::Hook(hook)) => along.extend(ribs.iter().enumerate().filter_map(|(k, r)| {
                let own = flat.get(r.piece).is_some_and(|piece| piece.nodes().all(|i| part.nodes.contains(&i)));
                (own && r.normal.x.abs() > r.normal.y.abs() && r.length > HOOK_ALONG * hook.stem).then_some(k)
            })),
            _ => {}
        }
        parts.push(part);
    }
    let sideways =
        !parts.is_empty() && parts.iter().all(|part| matches!(part.mark, Some(Mark::Dot | Mark::Comma(_) | Mark::Upright | Mark::Hook(_))));
    middles.retain(|(_, k)| *k == 1 || sideways);
    if !sideways {
        along.clear();
    }
    Marks { parts, sideways, unheld, anew, middles, along }
}

/// The places of the nodes of `d` scaled by `s`, with `shares` of the strokes kept. The strokes of `marks` stay around their middle, and
/// its dots and commas where they are `placed`.
#[allow(clippy::too_many_arguments)]
fn settle(
    d: &Drawing,
    flat: &[&Piece],
    found: &Facing,
    feet: &[BTreeSet<usize>],
    s: Vec2,
    short: f64,
    shares: Shares,
    (standing, marks, placed, em): (&BTreeSet<usize>, &Marks, &[Point], f64),
) -> Result<Vec<Point>, Error> {
    let plain: Vec<Point> = d.points.iter().map(|p| Point::new(p.x * s.x, p.y * s.y)).collect();
    let serif = |piece: &Piece| feet.iter().any(|f| piece.nodes().all(|i| f.contains(&i)));
    let is_serif = |k: usize| flat.get(k).is_some_and(|p| serif(p));
    let mut rows = Vec::new();
    // The pieces of the strokes that have white on both sides: their height follows from the whites.
    let between: BTreeSet<usize> = found.between.iter().flat_map(|(stroke, _)| [stroke.piece, stroke.other]).collect();
    for (_, r) in found.ribs.iter().enumerate().filter(|(k, _)| !marks.along.contains(k)) {
        let mut k = shares.upright * r.normal.x * r.normal.x + shares.level * r.normal.y * r.normal.y;
        let foot = is_serif(r.piece) || is_serif(r.other);
        if foot {
            if r.normal.y.abs() <= 0.7 {
                continue;
            }
            k = shares.serif_thickness;
        }
        rows.push(row(across(&r.from, &r.to, r.dir), k * r.length + r.beside, if r.beside > 0.0 { BESIDE } else { RIB }));
        if !foot && r.beside == 0.0 && r.normal.y.abs() > 0.9 && !between.contains(&r.piece) && !between.contains(&r.other) {
            let terms = r.from.iter().chain(&r.to).map(|&(i, k)| (2 * i + 1, 0.5 * k)).collect();
            rows.push(row(terms, 0.5 * s.y * (value(&d.points, &r.from).y + value(&d.points, &r.to).y), HEIGHT));
        }
    }
    // below' / below = above' / above, in units of the mean of the two.
    for (before, after) in &found.between {
        if is_serif(before.piece) || is_serif(before.other) {
            continue;
        }
        let mean = 0.5 * (before.length + after.length);
        let mut terms = Vec::new();
        for (white, sign) in [(before, 1.0), (after, -1.0)] {
            terms.extend(across(&white.from, &white.to, white.dir).into_iter().map(|(i, k)| (i, sign * mean / white.length * k)));
        }
        rows.push(row(terms, 0.0, EVEN));
    }
    // The legs of every control polygon keep their direction, and their length less firmly.
    let mut legs = Vec::new();
    for piece in flat {
        let cubic = piece.c.len() == 4;
        for (k, pair) in piece.c.windows(2).enumerate() {
            let [a, b] = pair else { continue };
            let (from, to): (Sum, Sum) = (Piece { c: vec![*a] }.sum([1.0, 0.0, 0.0, 0.0]), Piece { c: vec![*b] }.sum([1.0, 0.0, 0.0, 0.0]));
            let e = value(&d.points, &to) - value(&d.points, &from);
            let f = Vec2::new(e.x * s.x, e.y * s.y);
            let length = f.hypot();
            if length < 1e-6 {
                continue;
            }
            if serif(piece) {
                if e.y.abs() < 1.0 && piece.c.len() == 2 {
                    rows.push(row(across(&from, &to, Vec2::new(0.0, 1.0)), 0.0, SERIF));
                } else {
                    rows.push(row(across(&from, &to, Vec2::new(1.0, 0.0)), e.x * shares.serif_length, SERIF));
                    rows.push(row(across(&from, &to, Vec2::new(0.0, 1.0)), e.y * shares.serif_thickness, SERIF));
                }
                continue;
            }
            let u = f / length;
            rows.push(row(across(&from, &to, Vec2::new(-u.y, u.x)), 0.0, TURN));
            let weight = match piece.c.len() {
                2 if e.hypot() > 0.5 * short || marks.cut_end(a.a, e) => ALONG,
                2 => TINY,
                _ if cubic && k == 1 => ALONG,
                _ => HANDLE,
            };
            rows.push(row(across(&from, &to, u), length, weight));
            legs.push((from, to, u, length));
        }
    }
    for &(a, b) in &d.joined {
        let (a, b) = (vec![(a, 1.0)], vec![(b, 1.0)]);
        rows.push(row(across(&a, &b, Vec2::new(1.0, 0.0)), 0.0, EDGE));
        rows.push(row(across(&a, &b, Vec2::new(0.0, 1.0)), 0.0, EDGE));
    }
    for (i, p) in plain.iter().enumerate() {
        rows.push(row(vec![(2 * i, 1.0)], p.x, REST));
        rows.push(row(vec![(2 * i + 1, 1.0)], p.y, REST));
    }
    // The outline's box stays where plain scaling puts it.
    let axis = |p: Point, k: usize| if k == 0 { p.x } else { p.y };
    let mut bounds = [(f64::INFINITY, f64::NEG_INFINITY); 2];
    for (k, b) in bounds.iter_mut().enumerate() {
        for &i in &d.on {
            let v = axis(at(&d.points, i), k);
            *b = (b.0.min(v), b.1.max(v));
        }
    }
    for &(r, axis_of) in &marks.middles {
        let terms = r.from.iter().chain(&r.to).map(|&(i, k)| (2 * i + axis_of, 0.5 * k)).collect();
        rows.push(row(terms, 0.5 * (axis(value(&plain, &r.from), axis_of) + axis(value(&plain, &r.to), axis_of)), EDGE));
    }
    for &i in &marks.anew {
        let to = at(placed, i);
        rows.extend([row(vec![(2 * i, 1.0)], to.x, EDGE), row(vec![(2 * i + 1, 1.0)], to.y, EDGE)]);
    }
    // The sides of a stroke with a hook go out as it gets heavier, and nothing else goes past them.
    let sides = marks.sides(d, s.x, shares.upright);
    for part in &marks.parts {
        let Some(Mark::Hook(hook)) = part.mark else { continue };
        for &i in &part.nodes {
            let Some(&(left, right)) = sides.get(&i) else { continue };
            let p = at(&d.points, i);
            let (on_left, on_right) = ((p.x - part.bounds[0]).abs() < HOOK_EDGE, (p.x - part.bounds[2]).abs() < HOOK_EDGE);
            if on_left || on_right {
                rows.push(row(vec![(2 * i, 1.0)], if on_left { left } else { right }, EDGE));
            }
            // Where the stroke ends, it still does, also a little under the height of its hook.
            if (if hook.left { on_left } else { on_right }) && hook.ends.into_iter().flatten().any(|y| (p.y - y).abs() < 0.5) {
                rows.push(row(vec![(2 * i + 1, 1.0)], at(&plain, i).y, EDGE));
            }
        }
    }
    for (k, (low, high)) in bounds.iter().enumerate() {
        for &i in d.on.iter().filter(|i| !marks.free(**i, k)) {
            let v = axis(at(&d.points, i), k);
            if v - low < 0.5 || high - v < 0.5 {
                rows.push(row(vec![(2 * i + k, 1.0)], axis(at(&plain, i), k), EDGE));
            }
            if k == 1 && v.abs() < 1.0 {
                rows.push(row(vec![(2 * i + 1, 1.0)], 0.0, EDGE));
            }
        }
    }
    rows.extend(standing.iter().filter(|i| !marks.free(**i, 1)).map(|&i| row(vec![(2 * i + 1, 1.0)], at(&plain, i).y, EDGE)));
    rows.extend(buried(d, em));
    rows.extend(in_place(d, s, serif));
    let whites: Vec<Row> = found.whites.iter().map(|w| row(across(&w.from, &w.to, w.dir), ROOM * w.length, WHITE)).collect();
    let shape = Shape::new(d.points.len(), rows.iter().chain(&whites).map(|r| r.terms.as_slice()))?;
    let mut held = BTreeSet::new();
    let mut short_legs = BTreeSet::new();
    let mut outside = BTreeSet::new();
    let mut x = plain.clone();
    for _ in 0..PASSES {
        let held_rows = held.iter().filter_map(|&i: &usize| whites.get(i));
        let kept: Vec<Row> = short_legs
            .iter()
            .filter_map(|&i: &usize| legs.get(i))
            .map(|(from, to, u, length)| row(across(from, to, *u), 0.6 * length, SHORT))
            .chain(outside.iter().filter_map(|&(i, k, high): &(usize, usize, bool)| {
                let (low, top) = match sides.get(&i).filter(|_| k == 0) {
                    Some(sides) => *sides,
                    None => bounds.get(k).map(|(low, top)| if k == 0 { (low * s.x, top * s.x) } else { (low * s.y, top * s.y) })?,
                };
                Some(row(vec![(2 * i + k, 1.0)], if high { top } else { low }, EDGE))
            }))
            .collect();
        x = shape.solve(rows.iter().chain(held_rows).chain(&kept)).ok_or_else(|| Error::Invalid("the strokes cannot be solved".into()))?;
        let before = (held.len(), short_legs.len(), outside.len());
        for (i, w) in found.whites.iter().enumerate() {
            if w.length > 0.0 && w.dir.dot(value(&x, &w.to) - value(&x, &w.from)) < ROOM * w.length * 0.98 {
                held.insert(i);
            }
        }
        for (i, (from, to, u, length)) in legs.iter().enumerate() {
            if u.dot(value(&x, to) - value(&x, from)) < 0.3 * length {
                short_legs.insert(i);
            }
        }
        for (k, (low, high)) in bounds.iter().enumerate() {
            let scale = if k == 0 { s.x } else { s.y };
            for &i in d.on.iter().filter(|i| !marks.free(**i, k)) {
                let v = axis(at(&x, i), k);
                if v < low * scale - 1.0 {
                    outside.insert((i, k, false));
                }
                if v > high * scale + 1.0 {
                    outside.insert((i, k, true));
                }
            }
        }
        for (&i, (left, right)) in &sides {
            let v = at(&x, i).x;
            if v < left - 1.0 {
                outside.insert((i, 0, false));
            }
            if v > right + 1.0 {
                outside.insert((i, 0, true));
            }
        }
        if before == (held.len(), short_legs.len(), outside.len()) {
            break;
        }
    }
    Ok(x)
}

/// The nodes that keep their height: what stands on one of `heights` at the letter's top or bottom, also where a horn or a
/// curve goes beyond, and the same for the parts of the letter that lie one over the other. There the edge nearest to the
/// height stays with it: the top of the body of an i, not the bottom of its dot.
fn standing(d: &Drawing, heights: &[f64], em: f64) -> BTreeSet<usize> {
    let on: BTreeSet<usize> = d.on.iter().copied().collect();
    // The parts from the bottom up: how far each reaches, and its nodes. Paths beside one another are one part.
    let mut parts: Vec<(f64, f64, Vec<usize>)> = Vec::new();
    let mut paths: Vec<(f64, f64, Vec<usize>)> = Vec::new();
    for list in &d.contours {
        let nodes: Vec<usize> = list.iter().flat_map(Piece::nodes).filter(|i| on.contains(i)).collect();
        let ys = nodes.iter().map(|&i| at(&d.points, i).y);
        let (bottom, top) = ys.fold((f64::INFINITY, f64::NEG_INFINITY), |b, y| (b.0.min(y), b.1.max(y)));
        if bottom <= top {
            paths.push((bottom, top, nodes));
        }
    }
    paths.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (bottom, top, nodes) in paths {
        match parts.last_mut().filter(|part| bottom <= part.1) {
            Some(part) => {
                part.1 = part.1.max(top);
                part.2.extend(nodes);
            }
            None => parts.push((bottom, top, nodes)),
        }
    }
    let (Some(bottom), Some(top)) = (parts.first().map(|p| p.0), parts.last().map(|p| p.1)) else { return BTreeSet::new() };
    let level = |i: usize, z: f64| (at(&d.points, i).y - z).abs() < 0.5;
    let mut out = BTreeSet::new();
    for &z in heights {
        if (z - top).abs() < EDGES * em || (z - bottom).abs() < EDGES * em {
            out.extend(d.on.iter().copied().filter(|&i| level(i, z)));
        }
        let edges = parts.iter().flat_map(|(bottom, top, nodes)| [(*bottom, nodes), (*top, nodes)]);
        if parts.len() > 1
            && let Some((edge, nodes)) = edges.min_by(|a, b| (a.0 - z).abs().total_cmp(&(b.0 - z).abs()))
            && (edge - z).abs() < PART_EDGES * em
        {
            out.extend(nodes.iter().copied().filter(|&i| level(i, z) || level(i, edge)));
        }
    }
    out
}

/// Makes the edges that were level or upright exactly so again: their nodes take one height or place, that of `plain` where
/// one of them is `held` there, with their handles. Nodes that lay on one another do too.
fn square(d: &Drawing, held: impl Fn(usize, usize) -> bool, plain: &[Point], x: &mut [Point]) {
    let axis = |p: Point, k: usize| if k == 0 { p.x } else { p.y };
    for k in [0, 1] {
        // The nodes of edges that go on from one another in one line.
        let mut lines: Vec<Vec<usize>> = Vec::new();
        for list in &d.contours {
            let first = lines.len();
            for piece in list {
                let [a, b] = piece.c.as_slice() else { continue };
                if (axis(at(&d.points, a.a), k) - axis(at(&d.points, b.a), k)).abs() >= 0.5 {
                    continue;
                }
                match lines.get_mut(first..).and_then(|l| l.last_mut()).filter(|line| line.last() == Some(&a.a)) {
                    Some(line) => line.push(b.a),
                    None => lines.push(vec![a.a, b.a]),
                }
            }
            // The last edge may go on into the first.
            if lines.len() > first + 1
                && let Some(start) = lines.get(first).and_then(|line| line.first()).copied()
                && lines.last().and_then(|line| line.last()) == Some(&start)
                && let Some(end) = lines.pop()
                && let Some(line) = lines.get_mut(first)
            {
                line.extend(end);
            }
        }
        for &(a, b) in &d.joined {
            let mut whole = vec![a, b];
            lines.retain_mut(|line| {
                let meets = line.contains(&a) || line.contains(&b);
                if meets {
                    whole.append(line);
                }
                !meets
            });
            lines.push(whole);
        }
        let mut moves: Vec<(usize, f64)> = Vec::new();
        for line in &lines {
            let fixed = line.iter().find(|&&i| held(i, k)).map(|&i| axis(at(plain, i), k));
            let to = fixed.unwrap_or_else(|| line.iter().map(|&i| axis(at(x, i), k)).sum::<f64>() / line.len().max(1) as f64);
            moves.extend(line.iter().map(|&i| (i, to - axis(at(x, i), k))));
        }
        moves.sort_by_key(|m| m.0);
        moves.dedup_by_key(|m| m.0);
        let by = |i: usize| moves.binary_search_by_key(&i, |m| m.0).ok().and_then(|at| moves.get(at)).map_or(0.0, |m| m.1);
        let mut shifts = moves.clone();
        for piece in d.contours.iter().flatten() {
            if let [a, b, c, e] = piece.c.as_slice() {
                shifts.extend([(b.a, by(a.a)), (c.a, by(e.a))]);
            }
        }
        for (i, by) in shifts {
            if let Some(p) = x.get_mut(i) {
                *(if k == 0 { &mut p.x } else { &mut p.y }) += by;
            }
        }
    }
}

/// Lays the two handles of each smooth node in one line again, or its one handle in the line it goes on from. Their lengths
/// stay.
fn smooth(d: &Drawing, x: &mut [Point]) {
    // The leg of a piece that begins in its first or last node: the node, the other end, and whether that is a handle.
    let leg = |piece: &Piece, last: bool| {
        let n = piece.c.len();
        let (node, end) = if last { (piece.c.last()?, piece.c.get(n.checked_sub(2)?)?) } else { (piece.c.first()?, piece.c.get(1)?) };
        // The handle of a quadratic piece belongs to both its nodes.
        (n != 3).then_some((node.a, end.a, n == 4))
    };
    for list in &d.contours {
        for (before, after) in list.iter().zip(list.iter().cycle().skip(1)) {
            let Some(((node, a, a_moves), (_, b, b_moves))) = leg(before, true).zip(leg(after, false)) else { continue };
            let (drawn_in, drawn_out) = (at(&d.points, node) - at(&d.points, a), at(&d.points, b) - at(&d.points, node));
            let (long_in, long_out) = (drawn_in.hypot(), drawn_out.hypot());
            if !(a_moves || b_moves) || long_in < 0.5 || long_out < 0.5 || drawn_in.dot(drawn_out) <= 0.0 {
                continue;
            }
            if drawn_in.cross(drawn_out).abs() > SMOOTH * long_in * long_out {
                continue;
            }
            let p = at(x, node);
            let (now_in, now_out) = (p - at(x, a), at(x, b) - p);
            let way = match (a_moves, b_moves) {
                // A level or upright one stays so.
                (true, true) if drawn_in.y.abs().max(drawn_out.y.abs()) < 0.5 => Vec2::new(drawn_in.x.signum(), 0.0),
                (true, true) if drawn_in.x.abs().max(drawn_out.x.abs()) < 0.5 => Vec2::new(0.0, drawn_in.y.signum()),
                (true, true) => now_in + now_out,
                (true, false) => now_out,
                _ => now_in,
            };
            if way.hypot() < 1e-6 || way.dot(now_in) <= 0.0 || way.dot(now_out) <= 0.0 {
                continue;
            }
            let way = way / way.hypot();
            for (moves, i, to) in [(a_moves, a, p - way * now_in.hypot()), (b_moves, b, p + way * now_out.hypot())] {
                if moves && let Some(place) = x.get_mut(i) {
                    *place = to;
                }
            }
        }
    }
}

/// Whether a side of a control polygon turns or runs backwards in `after`, against `d` scaled by `s`: a bump or a kink.
/// What is drawn `anew` to a size of its own, serifs and dots, does not count.
fn bent(d: &Drawing, flat: &[&Piece], anew: &[BTreeSet<usize>], s: Vec2, em: f64, after: &[Point]) -> bool {
    let place = |points: &[Point], c: &Ctrl| at(points, c.a).lerp(at(points, c.b), c.w);
    let on: BTreeSet<usize> = d.on.iter().copied().collect();
    let turned = |a: &Ctrl, b: &Ctrl| {
        let drawn = place(&d.points, b) - place(&d.points, a);
        let plain = Vec2::new(drawn.x * s.x, drawn.y * s.y);
        let now = place(after, b) - place(after, a);
        let length = plain.hypot();
        if length < 1e-6 {
            return false;
        }
        let (along, side) = (plain.dot(now) / length, plain.cross(now).abs() / length);
        let square = drawn.x.abs().min(drawn.y.abs()) < 0.5;
        let handle = [a, b].iter().any(|c| c.w > 0.0 || !on.contains(&c.a));
        let (most, seen) = if square { SQUARE_TURNS } else { (if handle { HANDLE_TURNS } else { EDGE_TURNS.0 }, EDGE_TURNS.1) };
        (side > seen * em && side > most * along) || along < -seen * em
    };
    let serif = |piece: &Piece| anew.iter().any(|f| piece.nodes().all(|i| f.contains(&i)));
    flat.iter().filter(|piece| !serif(piece)).any(|piece| piece.c.windows(2).any(|pair| matches!(pair, [a, b] if turned(a, b))))
}

/// The nodes of each dot, as of an i or a colon: see [`DOT`].
fn dots(d: &Drawing, em: f64) -> Vec<BTreeSet<usize>> {
    let alone = |k: usize| !d.fused.iter().any(|&(a, b)| a == k || b == k);
    let round = |list: &[Piece]| {
        let corners: Vec<Point> = list.iter().flat_map(|p| p.c.iter().skip(1)).map(|c| at(&d.points, c.a).lerp(at(&d.points, c.b), c.w)).collect();
        let next = |k: usize| corners.iter().cycle().skip(k).take(corners.len());
        // No side of the control polygon turns against the others by more than rounding does.
        let turns = corners.iter().zip(next(1)).zip(next(2)).map(|((a, b), c)| (*b - *a).cross(*c - *b) * d.side);
        let hollow = turns.fold(0.0, |most: f64, turn| most.max(-turn)) > 1e-4 * em * em;
        let [left, bottom, right, top] = bounds_of(&flattened(d, list));
        let (wide, high) = (right - left, top - bottom);
        // A slanted stroke, as an acute accent, is long along the one diagonal and short along the other.
        let diagonal = |sign: f64| {
            let (low, high) = corners.iter().map(|p| p.x + sign * p.y).fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(v), b.1.max(v)));
            high - low
        };
        let (up, down) = (diagonal(1.0), diagonal(-1.0));
        let leans = up.max(down) > DOT.1 * up.min(down);
        !hollow && !leans && wide.min(high) > 0.0 && wide.max(high) <= DOT.0 * em && wide.max(high) <= DOT.1 * wide.min(high)
    };
    let found = d.contours.iter().enumerate().filter(|(k, list)| alone(*k) && round(list));
    found.map(|(_, list)| list.iter().flat_map(Piece::nodes).collect()).collect()
}

/// `plain` with each dot and comma in its own form and the size `shares` asks for. Sideways it stays around its place in `plain`, with no more
/// room than the letter has there. What is on the baseline gets higher from there, a comma above it hangs from its top as a quote
/// does, and any other dot stays around its middle.
fn drawn_anew(d: &Drawing, marks: &Marks, plain: &[Point], s: Vec2, shares: Vec2, (em, stem): (f64, Option<f64>)) -> Vec<Point> {
    // The part of the scaling that is the same both ways: a dot stays as round as it was.
    let both = s.x.max(s.y).min(1.0).max(s.x.min(s.y));
    let mut x = plain.to_vec();
    let axis = |p: Point, k: usize| if k == 0 { p.x } else { p.y };
    for (k, share) in [(0, shares.x), (1, shares.y)] {
        let span = |points: &[Point], of: &dyn Fn(usize) -> bool| {
            let places = d.on.iter().filter(|i| of(**i)).map(|&i| axis(at(points, i), k));
            places.fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(v), b.1.max(v)))
        };
        let (low, high) = span(plain, &|_| true);
        let sized = |size: f64| match stem {
            Some(stem) => size * both + (shares.x - both) * size.min(stem),
            None => size * share,
        };
        for part in &marks.parts {
            let (from, to) = span(&d.points, &|i| part.nodes.contains(&i));
            let (plain_from, plain_to) = span(plain, &|i| part.nodes.contains(&i));
            let size = to - from;
            if !size.is_finite() || size <= 0.0 || high <= low {
                continue;
            }
            let asked = match part.mark {
                Some(Mark::Dot) => sized(size),
                // Its head gets heavier as a dot does, and the tail is as long as plain scaling makes it.
                Some(Mark::Comma(head)) => {
                    let head = head.min(size);
                    sized(head) + (size - head) * (plain_to - plain_from) / size
                }
                _ => continue,
            };
            let middle = (plain_from + plain_to) / 2.0;
            let comma = part.mark != Some(Mark::Dot);
            let (now, start) = if k == 1 {
                let below = comma && part.bounds[1] < 0.0 && part.bounds[3] > PART_EDGES * em;
                let start = if part.on_baseline(em) || below {
                    plain_from
                } else if comma {
                    plain_to - asked
                } else {
                    middle - asked / 2.0
                };
                (asked, start)
            } else if marks.sideways {
                (asked, middle - asked / 2.0)
            } else {
                // Where the letter ends with the dot, it still does.
                let (first, last) = (plain_from - low < 0.5, high - plain_to < 0.5);
                let now = if first && last { high - low } else { asked.min(high - low) };
                let start = if first {
                    low
                } else if last {
                    high - now
                } else {
                    (middle - now / 2.0).min(high - now).max(low)
                };
                (now, start)
            };
            for &i in &part.nodes {
                if let Some(to) = x.get_mut(i) {
                    *(if k == 0 { &mut to.x } else { &mut to.y }) = start + (axis(at(&d.points, i), k) - from) * now / size;
                }
            }
        }
    }
    x
}

/// Whether a counter is all but closed in `after`.
fn closed(d: &Drawing, whites: &[Pair], s: Vec2, em: f64, after: &[Point]) -> bool {
    whites.iter().any(|w| {
        let across = value(&d.points, &w.to) - value(&d.points, &w.from);
        // Not one that is measured askew to the way its two points lie: they may pass one another and stay apart.
        let square = w.length > 0.9 * Vec2::new(across.x * s.x, across.y * s.y).hypot();
        let left = w.dir.dot(value(after, &w.to) - value(after, &w.from));
        square && across.hypot() > COUNTER * em && left < COUNTER_LEFT * w.length
    })
}

// ── What is offered ─────────────────────────────────────────────────────────────────────────────

fn placed(contours: &[Contour], points: &[Point]) -> Vec<Contour> {
    let mut next = points.iter();
    contours
        .iter()
        .map(|c| {
            let mut c = c.clone();
            for node in &mut c.nodes {
                if let Some(p) = next.next() {
                    node.point = *p;
                }
            }
            c
        })
        .collect()
}

fn kept(contours: &[Contour], share: f64) -> Kept {
    Kept { points: contours.iter().map(|c| c.nodes.iter().map(|n| n.point).collect()).collect(), share, wider: (0.0, 0.0) }
}

fn check_scaling(s: &Scaling) -> Result<(), Error> {
    let ok = |v: f64| v.is_finite() && (SCALES.0..=SCALES.1).contains(&v);
    let h = s.shares;
    if !(ok(s.x) && ok(s.y) && s.em.is_finite() && s.em > 0.0) {
        return Err(Error::Invalid(format!("strokes are kept at scales from {} to {} times", SCALES.0, SCALES.1)));
    }
    if !(s.slant.is_finite() && s.slant.abs() <= STEEPEST) {
        return Err(Error::Invalid("the slant is too large".into()));
    }
    if ![h.upright, h.level, h.serif_length, h.serif_thickness].into_iter().all(ok) {
        return Err(Error::Invalid(format!("a share is from {} to {}", SCALES.0, SCALES.1)));
    }
    Ok(())
}

/// The pairs of closed contours (or one with itself) whose outlines run across each other; `None` when there is too much to
/// compare.
fn crossings(contours: &[Contour]) -> Result<Option<BTreeSet<(usize, usize)>>, Error> {
    struct Line {
        contour: usize,
        a: Point,
        b: Point,
    }
    let d = drawing(contours)?;
    let mut lines = Vec::new();
    for (contour, list) in d.contours.iter().enumerate() {
        for piece in list {
            let steps = if piece.c.len() == 2 { 1 } else { FLAT };
            let mut last = value(&d.points, &piece.point(0.0));
            for i in 1..=steps {
                let next = value(&d.points, &piece.point(i as f64 / steps as f64));
                lines.push(Line { contour, a: last, b: next });
                last = next;
            }
        }
    }
    lines.sort_by(|a, b| a.a.x.min(a.b.x).total_cmp(&b.a.x.min(b.b.x)));
    // Ends that only meet do not cross.
    let cross = |p: &Line, q: &Line| {
        let side = |a: Point, b: Point, c: Point| (b - a).cross(c - a);
        side(p.a, p.b, q.a) * side(p.a, p.b, q.b) < -1e-6 && side(q.a, q.b, p.a) * side(q.a, q.b, p.b) < -1e-6
    };
    let mut out = BTreeSet::new();
    let mut work = 0usize;
    for (i, p) in lines.iter().enumerate() {
        let right = p.a.x.max(p.b.x);
        for q in lines.iter().skip(i + 1).take_while(|q| q.a.x.min(q.b.x) <= right) {
            work += 1;
            if work > CROSSING_WORK {
                return Ok(None);
            }
            if cross(p, q) {
                out.insert((p.contour.min(q.contour), p.contour.max(q.contour)));
            }
        }
    }
    Ok(Some(out))
}

/// The pairs of paths that are one ink, or all but: see [`JOINS_DRAWN`].
fn joins(drawn: &Drawing, scaled: &Drawing, em: f64) -> BTreeSet<(usize, usize)> {
    let mut out = fused(drawn, JOINS_DRAWN * em);
    let near = fused(scaled, JOINS_SCALED * em);
    out.retain(|pair| near.contains(pair));
    out
}

/// The first of the tries `make(part)`, from all of the asked change down, that comes out and does not cross itself
/// where the plainly scaled drawing does not; else the plain one.
fn untangled(
    plain: Vec<Contour>,
    drawn: &Drawing,
    em: f64,
    plain_share: Vec2,
    asked: Vec2,
    mut make: impl FnMut(Vec2) -> Result<Option<Vec<Contour>>, Error>,
) -> Result<Kept, Error> {
    let had = crossings(&plain)?;
    // Paths that are one ink, or all but, may run across each other.
    let joins = joins(drawn, &drawing(&plain)?, em);
    let mut part = 1.0;
    let mut tried: Vec<Vec2> = Vec::new();
    while part > 0.0 {
        // Nearer to plain scaling than asked, never past it: the level strokes alone, the upright ones alone, then both.
        let less = |asked: f64, plain: f64, part: f64| if asked > plain { (asked * part).max(plain) } else { plain + (asked - plain) * part };
        for (upright, level) in [(1.0, part), (part, 1.0), (part, part)] {
            let now = Vec2::new(less(asked.x, plain_share.x, upright), less(asked.y, plain_share.y, level));
            if tried.contains(&now) {
                continue;
            }
            tried.push(now);
            let Some(after) = make(now)? else { continue };
            let new = match (&had, crossings(&after)?) {
                (Some(had), Some(has)) => has.iter().any(|pair| !had.contains(pair) && !joins.contains(pair)),
                // Too much to compare: the drawing is taken as it comes out.
                _ => false,
            };
            if !new {
                return Ok(kept(&after, part));
            }
        }
        part -= STEP;
    }
    Ok(kept(&plain, 0.0))
}

/// `contours` with every point moved sideways by `slant` of its height.
fn slanted(contours: &[Contour], slant: f64) -> Vec<Contour> {
    let mut out = contours.to_vec();
    out.iter_mut().flat_map(|c| &mut c.nodes).for_each(|n| n.point.x += slant * n.point.y);
    out
}

/// How much of the slant of its font the drawing has: all of it, or none where its straight strokes are upright.
pub fn leaning(contours: &[Contour], slant: f64) -> f64 {
    if slant == 0.0 || !slant.is_finite() || slant.abs() > STEEPEST {
        return 0.0;
    }
    let (mut upright, mut leaning) = (0.0, 0.0);
    for c in contours {
        let before = c.nodes.iter().cycle().skip(c.nodes.len().saturating_sub(1));
        for (from, to) in before.zip(&c.nodes) {
            let way = to.point - from.point;
            if to.kind != NodeKind::Line || !from.on_curve() || way.y == 0.0 {
                continue;
            }
            let side = way.x / way.y;
            if side.abs() < 0.01 {
                upright += way.y.abs();
            } else if (side - slant).abs() < 0.25 * slant.abs() {
                leaning += way.y.abs();
            }
        }
    }
    if upright > leaning { 0.0 } else { slant }
}

/// What `make` gives for the upright form of the drawings, slanted again.
fn upright(scaling: &Scaling, make: impl FnOnce(&Scaling) -> Result<Kept, Error>) -> Result<Kept, Error> {
    let mut kept = make(&Scaling { slant: 0.0, ..scaling.clone() })?;
    kept.points.iter_mut().flatten().for_each(|p| p.x += scaling.slant * p.y);
    Ok(kept)
}

/// `contours` scaled about (0, 0) with their strokes kept, along the medial axis.
pub fn keep(contours: &[Contour], scaling: &Scaling) -> Result<Kept, Error> {
    check_scaling(scaling)?;
    if scaling.slant != 0.0 {
        return upright(scaling, |plain| keep(&slanted(contours, -scaling.slant), plain));
    }
    let mut d = drawing(contours)?;
    let s = Vec2::new(scaling.x, scaling.y);
    let plain_points: Vec<Point> = d.points.iter().map(|p| Point::new(p.x * s.x, p.y * s.y)).collect();
    let plain = placed(contours, &plain_points);
    let mut loose = joins(&d, &drawing(&plain)?, scaling.em);
    loose.retain(|pair| !d.fused.contains(pair));
    d.loose = loose;
    let flat: Vec<&Piece> = d.contours.iter().flatten().collect();
    let (short, reach) = measure(&d, &flat, scaling.em);
    let found = facing(&d, &flat, s, &reach, COUNTER * scaling.em, true);
    if found.ribs.is_empty() {
        // Shapes without strokes.
        return Ok(kept(&plain, 1.0));
    }
    let feet = serifs(&d, &scaling.heights, scaling.em, &mut Vec::new());
    let shares = scaling.shares;
    let dots = dots(&d, scaling.em);
    let marks = marks(&d, &flat, &found.ribs, (&dots, &feet), &scaling.heights, scaling.em);
    let dotted = marks.parts.iter().filter(|part| matches!(part.mark, Some(Mark::Dot | Mark::Comma(_))));
    // Drawn anew to a size of their own.
    let redrawn: Vec<BTreeSet<usize>> = feet.iter().cloned().chain(dotted.map(|part| part.nodes.clone())).collect();
    let (bottom, top) = d.on.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, &i| (b.0.min(at(&d.points, i).y), b.1.max(at(&d.points, i).y)));
    let (left, right) = d.on.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, &i| (b.0.min(at(&d.points, i).x), b.1.max(at(&d.points, i).x)));
    let near = |a: f64, b: f64| (a - b).abs() < 0.5;
    let standing = standing(&d, &scaling.heights, scaling.em);
    let held = |i: usize, k: usize| {
        let p = at(&d.points, i);
        if marks.free(i, k) {
            return false;
        }
        if k == 0 {
            return near(p.x, left) || near(p.x, right);
        }
        near(p.y, 0.0) || near(p.y, bottom) || near(p.y, top) || standing.contains(&i)
    };
    let mut kept = untangled(plain, &d, scaling.em, s, Vec2::new(shares.upright, shares.level), |now| {
        let shares = Shares { upright: now.x, level: now.y, ..shares };
        let anew = drawn_anew(&d, &marks, &plain_points, s, now, (scaling.em, scaling.stem.filter(|stem| stem.is_finite() && *stem > 0.0)));
        let mut points = settle(&d, &flat, &found, &feet, s, short, shares, (&standing, &marks, &anew, scaling.em))?;
        for &i in &marks.anew {
            if let Some(to) = points.get_mut(i) {
                *to = at(&anew, i);
            }
        }
        if closed(&d, &found.whites, s, scaling.em, &points) || bent(&d, &flat, &redrawn, s, scaling.em, &points) {
            return Ok(None);
        }
        square(&d, held, &plain_points, &mut points);
        smooth(&d, &mut points);
        Ok(Some(placed(contours, &points)))
    })?;
    if marks.sideways {
        let places = contours.iter().zip(&kept.points).filter(|(c, _)| c.closed).flat_map(|(c, points)| c.nodes.iter().zip(points));
        let (from, to) =
            places.filter(|(node, _)| node.on_curve()).fold((f64::INFINITY, f64::NEG_INFINITY), |b, (_, p)| (b.0.min(p.x), b.1.max(p.x)));
        kept.wider = Some((s.x * left - from, to - s.x * right)).filter(|by| by.0.is_finite() && by.1.is_finite()).unwrap_or_default();
    }
    Ok(kept)
}

/// The middle one of `values`, each counted as long as its `weight`.
fn weighed(mut values: Vec<(f64, f64)>) -> Option<f64> {
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = values.iter().map(|v| v.1).sum::<f64>() / 2.0;
    let mut sum = 0.0;
    let middle = values.iter().find(|v| {
        sum += v.1;
        sum >= half
    });
    middle.map(|v| v.0)
}

/// The upright strokes, the level ones, and those of the level ones that are bars, in the one drawing and the other.
struct Thickness {
    upright: Option<(f64, f64)>,
    level: Option<(f64, f64)>,
    bar: Option<(f64, f64)>,
}

/// How thick the upright and level strokes of `d` are, and of `other`, between the same points. A stroke counts by the
/// length of its edges, so that the many short ends of serifs do not pass for strokes.
fn thickness(d: &Drawing, other: &[Point], em: f64) -> Thickness {
    let flat: Vec<&Piece> = d.contours.iter().flatten().collect();
    let (_, reach) = measure(d, &flat, em);
    let found = facing(d, &flat, Vec2::new(1.0, 1.0), &reach, 0.0, false);
    let long = |k: usize| flat.get(k).map_or(0.0, |p| p.end(&d.points, false).distance(p.end(&d.points, true)));
    let straight = |k: usize| flat.get(k).is_some_and(|p| p.c.len() == 2);
    let of = |wanted: &dyn Fn(&Pair) -> bool| {
        let ribs = found.ribs.iter().filter(|r| wanted(r));
        let (a, b): (Vec<_>, Vec<_>) =
            ribs.map(|r| ((r.length, long(r.piece)), (r.normal.dot(value(other, &r.to) - value(other, &r.from)), long(r.piece)))).unzip();
        weighed(a).zip(weighed(b))
    };
    Thickness {
        upright: of(&|r| r.normal.x.abs() > 0.9),
        level: of(&|r| r.normal.y.abs() > 0.9),
        bar: of(&|r| r.normal.y.abs() > 0.99 && straight(r.piece) && straight(r.other)),
    }
}

/// How thick the strokes of a drawing are, and how far its serifs reach and how thick they are, in units.
#[derive(Clone, Copy, Debug, Default)]
pub struct Measured {
    pub upright: Option<f64>,
    pub level: Option<f64>,
    /// The level strokes between two straight edges alone: a bar, not the top or bottom of a bowl.
    pub bar: Option<f64>,
    /// Length and thickness; `None` without serifs at one of the heights.
    pub serif: Option<(f64, f64)>,
}

/// [`Measured`] of the closed `contours`, with serifs looked for at `heights`; empty for a drawing that can't be measured.
pub fn measured(contours: &[Contour], em: f64, heights: &[f64]) -> Measured {
    let Some(d) = (em.is_finite() && em > 0.0).then(|| drawing(contours).ok()).flatten() else { return Measured::default() };
    let Thickness { upright, level, bar } = thickness(&d, &d.points, em);
    let mut sizes = Vec::new();
    serifs(&d, heights, em, &mut sizes);
    let middle = |of: fn(&(f64, f64)) -> f64| median(sizes.iter().map(of).collect(), 0.5);
    Measured { upright: upright.map(|s| s.0), level: level.map(|s| s.0), bar: bar.map(|s| s.0), serif: middle(|s| s.0).zip(middle(|s| s.1)) }
}

/// The other drawing of the same letter, and the letter whose height and strokes set the vertical scale (a capital H)
/// in both drawings.
pub struct Second<'a> {
    pub drawing: &'a [Contour],
    pub height: Option<(&'a [Contour], &'a [Contour])>,
}

fn same_nodes(a: &[Contour], b: &[Contour]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.closed == b.closed && a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(a, b)| a.kind == b.kind))
}

/// The part of the way to the other drawing, and the scale, that give the size `size * scale` and the stroke
/// `stroke * share`.
fn fit(size: (f64, f64), stroke: (f64, f64), scale: f64, share: f64) -> Option<(f64, f64)> {
    let q = share * stroke.0 / (scale * size.0);
    let den = (stroke.1 - stroke.0) - q * (size.1 - size.0);
    if (stroke.1 - stroke.0).abs() < 0.02 * stroke.0.abs() || den.abs() < 1e-9 {
        return None;
    }
    let t = (q * size.0 - stroke.0) / den;
    let blended = size.0 + t * (size.1 - size.0);
    (t.is_finite() && (-1.5..=1.5).contains(&t) && blended > 1e-6).then(|| (t, scale * size.0 / blended))
}

/// `contours` blended with a second drawing and scaled about (0, 0), so that the strokes are `scaling.shares` of what
/// they were. The serif shares do not apply: serifs go as the two drawings have them.
pub fn blend(contours: &[Contour], second: &Second, scaling: &Scaling) -> Result<Kept, Error> {
    check_scaling(scaling)?;
    if scaling.slant != 0.0 {
        let back = |c: &[Contour]| slanted(c, -scaling.slant);
        let (other, height) = (back(second.drawing), second.height.map(|(a, b)| (back(a), back(b))));
        let height = height.as_ref().map(|(a, b)| (a.as_slice(), b.as_slice()));
        return upright(scaling, |plain| blend(&back(contours), &Second { drawing: &other, height }, plain));
    }
    let no = |why: &str| Error::Invalid(why.into());
    if !same_nodes(contours, second.drawing) {
        return Err(no("the drawings of the two masters do not match"));
    }
    let (d, o) = (drawing(contours)?, drawing(second.drawing)?);
    // Without a reference letter, this one sets its own height.
    let (cap, cap_other) = match second.height {
        Some((a, b)) if same_nodes(a, b) => (drawing(a)?, drawing(b)?),
        _ => (drawing(contours)?, drawing(second.drawing)?),
    };
    let left = |d: &Drawing| d.on.iter().map(|&i| at(&d.points, i).x).fold(f64::INFINITY, f64::min);
    let right = |d: &Drawing| d.on.iter().map(|&i| at(&d.points, i).x).fold(f64::NEG_INFINITY, f64::max);
    let top = |d: &Drawing| d.on.iter().map(|&i| at(&d.points, i).y).fold(f64::NEG_INFINITY, f64::max);
    let (l0, l1) = (left(&d), left(&o));
    let widths = (right(&d) - l0, right(&o) - l1);
    let heights = (top(&cap), top(&cap_other));
    if !(widths.0 > 0.0 && widths.1 > 0.0 && heights.0 > 0.0 && heights.1 > 0.0) {
        return Err(no("there is no letter to measure"));
    }
    let Thickness { mut upright, mut level, .. } = thickness(&d, &o.points, scaling.em);
    let Thickness { upright: cap_upright, level: cap_level, .. } = thickness(&cap, &cap_other.points, scaling.em);
    upright = upright.or(cap_upright).or(level).or(cap_level);
    level = cap_level.or(level).or(upright);
    let (Some(upright), Some(level)) = (upright, level) else { return Err(no("there is no stroke to measure")) };
    let s = Vec2::new(scaling.x, scaling.y);
    let start = |x: f64| s.x * x;
    let plain_points: Vec<Point> = d.points.iter().map(|p| Point::new(p.x * s.x, p.y * s.y)).collect();
    let asked = Vec2::new(scaling.shares.upright, scaling.shares.level);
    untangled(placed(contours, &plain_points), &d, scaling.em, s, asked, |now| {
        let (Some((tx, sx)), Some((ty, sy))) = (fit(widths, upright, s.x, now.x), fit(heights, level, s.y, now.y)) else {
            return Err(no("the strokes of the two masters are too much alike for this size"));
        };
        let left = l0 + tx * (l1 - l0);
        let points: Vec<Point> = d
            .points
            .iter()
            .zip(&o.points)
            .map(|(p, q)| Point::new(start(l0) + sx * (p.x + tx * (q.x - p.x) - left), sy * (p.y + ty * (q.y - p.y))))
            .collect();
        Ok(Some(placed(contours, &points)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_geom::BezPath;

    fn scaling(x: f64, y: f64) -> Scaling {
        let shares = Shares { upright: 1.0, level: 1.0, serif_length: 1.0, serif_thickness: 1.0 };
        Scaling { x, y, em: 1000.0, heights: vec![0.0, 700.0], shares, slant: 0.0, stem: None }
    }

    fn drawn(svg: &str) -> Vec<Contour> {
        let node = |point, kind| Node { point, kind };
        let mut out: Vec<Contour> = Vec::new();
        for el in BezPath::from_svg(svg).unwrap().elements() {
            if let glyphcraft_geom::PathEl::MoveTo(p) = *el {
                out.push(Contour { closed: false, nodes: vec![node(p, NodeKind::Line)] });
                continue;
            }
            let c = out.last_mut().unwrap();
            match *el {
                glyphcraft_geom::PathEl::LineTo(p) => c.nodes.push(node(p, NodeKind::Line)),
                glyphcraft_geom::PathEl::CurveTo(a, b, p) => {
                    c.nodes.extend([node(a, NodeKind::OffCurve), node(b, NodeKind::OffCurve), node(p, NodeKind::Curve)]);
                }
                glyphcraft_geom::PathEl::ClosePath => {
                    c.closed = true;
                    // A last segment that ends on the start is the closing one.
                    if c.nodes.len() > 1 && c.nodes.last().map(|n| n.point) == c.nodes.first().map(|n| n.point) {
                        let last = c.nodes.pop().unwrap();
                        c.nodes.first_mut().unwrap().kind = last.kind;
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The thickness square to the stroke whose edges are the lines from node `a` and from node `b`.
    fn between(c: &[Point], a: (usize, usize), b: usize) -> f64 {
        let e = (at(c, a.1) - at(c, a.0)).normalize();
        e.cross(at(c, b) - at(c, a.0)).abs()
    }

    #[test]
    fn the_diagonal_of_an_a_keeps_its_thickness() {
        // Left leg 0→1→2, inner edge 6→5; the counter and the crossbar.
        let a = drawn("M0 0 L250 700 L350 700 L600 0 L500 0 L440 180 L160 180 L100 0 Z M195 280 L405 280 L300 580 Z");
        let kept = keep(&a, &scaling(0.8, 0.75)).unwrap();
        assert_eq!(kept.share, 1.0);
        assert_eq!(kept.points[0].len(), a[0].nodes.len());
        let before: Vec<Point> = a[0].nodes.iter().map(|n| n.point).collect();
        // The outer left edge 0→1 and the counter's left corner.
        let was = between(&before, (0, 1), 7);
        let now = between(&kept.points[0], (0, 1), 7);
        assert!((was - now).abs() <= 2.0, "{was} {now}");
    }

    #[test]
    fn the_middle_of_an_s_keeps_its_thickness() {
        let s = drawn(
            "M50 100 C100 40 170 0 260 0 C400 0 470 80 470 190 C470 320 360 360 270 390 C190 415 160 440 160 500 C160 560 210 610 280 610 C340 610 390 590 430 550 L470 620 C420 670 350 700 270 700 C140 700 60 620 60 510 C60 390 150 350 250 320 C330 295 370 260 370 190 C370 130 330 90 260 90 C190 90 130 120 90 170 Z",
        );
        let kept = keep(&s, &scaling(0.8, 0.75)).unwrap();
        assert_eq!(kept.points[0].len(), s[0].nodes.len());
        // Across the spine: the node at (270, 390) faces the lower curve.
        let spine = |p: &[Point]| {
            let d = drawing(&placed(&s, p)).unwrap();
            let flat: Vec<&Piece> = d.contours.iter().flatten().collect();
            let spot = flat.iter().find(|piece| piece.end(&d.points, false) == at(p, 9)).unwrap();
            let p0 = value(&d.points, &spot.point(0.02));
            let t = value(&d.points, &spot.sum(derivative(spot.c.len(), 0.02))).to_vec2().normalize();
            let n = Vec2::new(-t.y, t.x) * d.side;
            let mut best = f64::INFINITY;
            for piece in &flat {
                for i in 0..32 {
                    let a = value(&d.points, &piece.point(i as f64 / 32.0));
                    let b = value(&d.points, &piece.point((i + 1) as f64 / 32.0));
                    if let Some((l, _)) = hit(p0, n, a, b)
                        && l > 5.0
                    {
                        best = best.min(l);
                    }
                }
            }
            best
        };
        let before: Vec<Point> = s[0].nodes.iter().map(|n| n.point).collect();
        let (was, now) = (spine(&before), spine(&kept.points[0]));
        assert!((was - now).abs() <= 2.0, "{was} {now}");
    }

    #[test]
    fn whites_shrink_alike_and_a_single_bar_keeps_its_height() {
        let rects = |list: &[[f64; 4]]| {
            let one = |[x0, y0, x1, y1]: &[f64; 4]| format!("M{x0} {y0} L{x1} {y0} L{x1} {y1} L{x0} {y1} Z ");
            drawn(&list.iter().map(one).collect::<String>())
        };
        // Each letter, and its whites as pairs of nodes (4 to a rectangle) on one axis.
        let sun: &[[f64; 4]] =
            &[[100., 0., 180., 900.], [620., 0., 700., 900.], [180., 820., 620., 900.], [180., 500., 620., 560.], [180., 100., 620., 160.]];
        let eye: &[[f64; 4]] = &[
            [100., 0., 180., 900.],
            [620., 0., 700., 900.],
            [180., 820., 620., 900.],
            [180., 600., 620., 660.],
            [180., 360., 620., 420.],
            [180., 100., 620., 160.],
        ];
        let field: &[[f64; 4]] = &[
            [50., 0., 130., 800.],
            [350., 0., 430., 800.],
            [750., 0., 830., 800.],
            [50., 720., 830., 800.],
            [50., 450., 830., 510.],
            [50., 0., 830., 80.],
        ];
        let e: &[[f64; 4]] = &[[0., 0., 100., 700.], [100., 640., 500., 700.], [100., 420., 450., 480.], [100., 0., 500., 60.]];
        let m: &[[f64; 4]] = &[[0., 0., 90., 500.], [300., 0., 390., 500.], [700., 0., 790., 500.], [90., 440., 700., 500.]];
        // (lower or left edge, upper or right edge) of each white.
        let cases: &[(&str, &[[f64; 4]], usize, &[(usize, usize)])] = &[
            ("日", sun, 1, &[(18, 12), (14, 8)]),
            ("目", eye, 1, &[(22, 16), (18, 12), (14, 8)]),
            ("田 upright", field, 0, &[(1, 4), (5, 8)]),
            ("田 level", field, 1, &[(22, 16), (18, 12)]),
            ("E", e, 1, &[(14, 8), (10, 4)]),
            ("m", m, 0, &[(1, 4), (5, 8)]),
        ];
        for share in [0.6, 0.45] {
            for &(name, list, axis, whites) in cases {
                let letter = rects(list);
                let s = if axis == 0 { scaling(share, 1.0) } else { scaling(1.0, share) };
                let kept = keep(&letter, &s).unwrap();
                let get = |p: Point| if axis == 0 { p.x } else { p.y };
                let node = |i: usize| (letter[i / 4].nodes[i % 4].point, kept.points[i / 4][i % 4]);
                let gaps: Vec<(f64, f64)> = whites.iter().map(|&(a, b)| (get(node(b).0) - get(node(a).0), get(node(b).1) - get(node(a).1))).collect();
                let factor = gaps.iter().map(|g| g.1).sum::<f64>() / gaps.iter().map(|g| g.0).sum::<f64>();
                assert!(gaps.iter().all(|g| (g.1 - factor * g.0).abs() <= 2.0), "{name} at {share}: {gaps:?}");
            }
            // H and t as one outline each, with the nodes at the two ends of one side of the bar.
            let h = drawn("M0 0 L100 0 L100 320 L500 320 L500 0 L600 0 L600 700 L500 700 L500 390 L100 390 L100 700 L0 700 Z");
            let t = drawn("M200 0 L290 0 L290 440 L450 440 L450 500 L290 500 L290 650 L200 650 L200 500 L100 500 L100 440 L200 440 Z");
            for (letter, below, above) in [(h, 3, 8), (t, 3, 4)] {
                let kept = keep(&letter, &scaling(1.0, share)).unwrap();
                let was = share * 0.5 * (letter[0].nodes[below].point.y + letter[0].nodes[above].point.y);
                let now = 0.5 * (kept.points[0][below].y + kept.points[0][above].y);
                assert!((was - now).abs() <= 2.0, "{was} {now} at {share}");
            }
        }
    }

    #[test]
    fn a_t_of_two_rectangles_keeps_its_bar() {
        let t = drawn("M200 0 L290 0 L290 650 L200 650 Z M100 440 L450 440 L450 500 L100 500 Z");
        let kept = keep(&t, &scaling(0.8, 0.6)).unwrap();
        assert_eq!(kept.share, 1.0);
        let bar = &kept.points[1];
        assert!((bar[2].y - bar[1].y - 60.0).abs() <= 2.0, "{bar:?}");
        assert!((0.5 * (bar[1].y + bar[2].y) - 0.6 * 470.0).abs() <= 2.0, "{bar:?}");
    }

    #[test]
    fn a_short_branch_gets_shorter_and_ends_in_its_stem() {
        // A stem and a branch that ends in it, from the left and from below.
        for (svg, by, k) in [
            ("M509 -76 L592 -76 L592 812 L509 812 Z M297 385 L531 385 L531 455 L297 455 Z", (0.52, 0.72), 0),
            ("M80 509 L840 509 L840 592 L80 592 Z M420 297 L500 297 L500 531 L420 531 Z", (0.8, 0.52), 1),
        ] {
            let share = |scale: f64| 0.7 + 0.3 * scale;
            let shares = Shares { upright: share(by.0), level: share(by.1), serif_length: 1.0, serif_thickness: 1.0 };
            let kept = keep(&drawn(svg), &Scaling { shares, ..scaling(by.0, by.1) }).unwrap();
            let reach = |path: usize| {
                let along = kept.points[path].iter().map(|p| if k == 0 { p.x } else { p.y });
                along.fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(v), b.1.max(v)))
            };
            let (stem, branch) = (reach(0), reach(1));
            assert!(stem.0 < branch.1 && branch.1 < stem.1 - 20.0, "{stem:?} {branch:?}");
            assert!((stem.1 - stem.0 - 83.0 * share(0.52)).abs() <= 3.0, "{stem:?}");
        }
    }

    #[test]
    fn a_tree_of_four_paths_keeps_its_stem() {
        // The stem, the bar across it and the two legs that start on it.
        let tree = drawn(
            "M430 0 L510 0 L510 840 L430 840 Z M80 560 L900 560 L900 630 L80 630 Z M440 600 L470 560 C390 390 230 230 90 140 L60 190 C190 280 350 450 440 600 Z M500 600 L470 560 C560 390 720 230 870 140 L900 190 C760 280 600 450 500 600 Z",
        );
        let kept = keep(&tree, &scaling(0.68, 1.0)).unwrap();
        assert_eq!(kept.share, 1.0);
        let stem = &kept.points[0];
        assert!((stem[1].x - stem[0].x - 80.0).abs() <= 2.0, "{stem:?}");
    }

    #[test]
    fn an_italic_stem_keeps_its_thickness_and_its_angle() {
        // An H of 80-unit stems that leans 12 degrees.
        let slant = 12f64.to_radians().tan();
        let h = drawn("M0 0 L80 0 L80 320 L420 320 L420 0 L500 0 L500 700 L420 700 L420 390 L80 390 L80 700 L0 700 Z");
        let italic = slanted(&h, slant);
        assert_eq!((leaning(&italic, slant), leaning(&h, slant)), (slant, 0.0));
        let kept = keep(&italic, &Scaling { slant, ..scaling(0.7, 0.8) }).unwrap();
        assert_eq!((kept.share, kept.points[0].len()), (1.0, h[0].nodes.len()));
        let points = &kept.points[0];
        // The left edge of the left stem 0→11, and its foot's other end 1.
        let thick = between(points, (0, 11), 1);
        assert!((thick - 80.0 * 12f64.to_radians().cos()).abs() <= 2.0, "{thick}");
        let edge = at(points, 11) - at(points, 0);
        assert!((edge.x / edge.y - slant).abs() < 0.01 && (edge.y - 560.0).abs() < 1.0, "{edge:?}");
    }

    #[test]
    fn a_foot_is_a_slab_a_bracket_or_a_wedge() {
        let sizes = |svg: &str| {
            let mut sizes = Vec::new();
            serifs(&drawing(&drawn(svg)).unwrap(), &[0.0, 700.0], 1000.0, &mut sizes);
            sizes.iter().map(|(a, b)| (a.round(), b.round())).collect::<Vec<_>>()
        };
        // An I without a head: its stem from 100 to 180.
        let slab = "M40 0 L240 0 L240 30 L180 30 L180 600 L100 600 L100 30 L40 30 Z";
        assert_eq!(sizes(slab), [(60.0, 30.0), (60.0, 30.0)]);
        let bracket = "M40 0 L240 0 L240 20 L220 22 C200 24 180 30 180 60 L180 600 L100 600 L100 60 C100 30 80 24 60 22 L40 20 Z";
        assert_eq!(sizes(bracket).len(), 2);
        let wedge = "M40 0 L240 0 L180 40 L180 600 L100 600 L100 40 Z";
        assert_eq!(sizes(wedge), [(60.0, 40.0), (60.0, 40.0)]);
        // Rounded corners of a stem are no feet.
        assert!(sizes("M120 0 L160 0 C171 0 180 9 180 20 L180 600 L100 600 L100 20 C100 9 109 0 120 0 Z").is_empty());
    }

    #[test]
    fn the_node_below_a_slanted_top_keeps_its_height_in_every_weight() {
        // An l, thin and bold: node 8 lies between its slanted top and the right side of the stem.
        for l in [
            "M39 0 L39 24 L122 32 L122 688 L15 704 L15 723 L156 742 L165 742 L160 696 L160 32 L243 24 L243 0 Z",
            "M34 0 L34 48 L117 68 L117 628 L8 668 L8 707 L205 742 L226 742 L216 639 L216 68 L295 48 L295 0 Z",
        ] {
            let l = drawn(l);
            let shares = Shares { upright: 1.3, level: 1.3, serif_length: 1.0, serif_thickness: 1.0 };
            let kept = keep(&l, &Scaling { shares, ..scaling(1.0, 1.0) }).unwrap();
            let (was, now) = (l[0].nodes[8].point.y, kept.points[0][8].y);
            assert!((was - now).abs() <= 5.0, "{was} {now}");
            assert_eq!(kept.points[0][8].x, kept.points[0][9].x);
        }
    }

    #[test]
    fn the_body_of_an_i_stays_at_the_x_height() {
        let i = drawn(
            "M34 0 L34 48 L117 68 L117 400 L8 440 L8 477 L205 512 L226 512 L216 409 L216 68 L295 48 L295 0 Z M90 600 L220 600 L220 730 L90 730 Z",
        );
        for share in [1.3, 0.8] {
            let shares = Shares { upright: share, level: share, serif_length: 1.0, serif_thickness: 1.0 };
            let kept = keep(&i, &Scaling { shares, heights: vec![0.0, 500.0, 700.0], ..scaling(1.0, 1.0) }).unwrap();
            let top = kept.points[0].iter().map(|p| p.y).fold(0.0, f64::max);
            assert!((top - 512.0).abs() <= 1.0, "{share}: {top}");
            assert!(kept.points[1].iter().all(|p| p.y > top), "{share}");
        }
    }

    #[test]
    fn a_very_heavy_letter_stays_square_and_its_bars_stay_in_the_stem() {
        // An E of four paths whose strokes leave little white, its bars begun deep in the stem.
        let e = drawn(
            "M0 0 L330 0 L330 700 L0 700 Z M200 510 L600 510 L600 700 L200 700 Z \
             M200 280 L560 280 L560 430 L200 430 Z M200 0 L600 0 L600 190 L200 190 Z",
        );
        let kept = keep(&e, &scaling(0.7, 0.7)).unwrap();
        for (path, points) in e.iter().zip(&kept.points) {
            for (i, j) in [(0, 1), (1, 2), (2, 3), (3, 0)] {
                let (was, now) = (path.nodes[j].point - path.nodes[i].point, points[j] - points[i]);
                assert!((was.x == 0.0 && now.x.abs() < 0.01) || (was.y == 0.0 && now.y.abs() < 0.01), "{now:?}");
                assert!(was.dot(now) > 0.0, "an edge runs backwards: {now:?}");
            }
        }
        let (left, right) = (kept.points[0][0].x, kept.points[0][1].x);
        assert!(kept.points[1..].iter().all(|bar| left < bar[0].x && bar[0].x < right && bar[1].x > right));
    }

    #[test]
    fn the_stems_of_a_heavy_h_stay_apart_when_only_their_feet_nearly_touch() {
        // Two stems with slab feet, the feet 10 units apart, and the bar: three paths.
        let h = drawn(
            "M0 0 L445 0 L445 90 L370 90 L370 610 L445 610 L445 700 L0 700 L0 610 L75 610 L75 90 L0 90 Z \
             M455 0 L900 0 L900 90 L825 90 L825 610 L900 610 L900 700 L455 700 L455 610 L530 610 L530 90 L455 90 Z \
             M200 300 L700 300 L700 400 L200 400 Z",
        );
        let kept = keep(&h, &scaling(0.5, 1.0)).unwrap();
        // The right edge of the left stem and the left edge of the right one: 80 apart in plain scaling.
        let white = kept.points[1][9].x - kept.points[0][3].x;
        assert!(white > 20.0, "{white}");
    }

    #[test]
    fn the_dot_of_a_narrow_i_stays_round() {
        let i = drawn(
            "M0 0 L300 0 L300 60 L180 60 L180 500 L120 500 L120 60 L0 60 Z \
             M80 640 C80 601 111 570 150 570 C189 570 220 601 220 640 C220 679 189 710 150 710 C111 710 80 679 80 640 Z",
        );
        let kept = keep(&i, &scaling(0.7, 1.0)).unwrap();
        assert!(kept.share > 0.99, "{}", kept.share);
        let of = |axis: fn(&Point) -> f64| {
            let places: Vec<f64> = kept.points[1].iter().map(axis).collect();
            places.iter().copied().fold(f64::MIN, f64::max) - places.iter().copied().fold(f64::MAX, f64::min)
        };
        assert!((of(|p| p.x) - 140.0).abs() < 0.5 && (of(|p| p.y) - 140.0).abs() < 0.5);
    }

    /// Strokes of 83 and 79 %, in a superior of 65 by 60 %.
    fn small(svg: &str) -> Kept {
        let mut small = scaling(0.65, 0.6);
        (small.shares.upright, small.shares.level) = (0.83, 0.79);
        keep(&drawn(svg), &small).unwrap()
    }

    #[test]
    fn a_plain_bar_gets_its_stroke_around_its_middle() {
        let kept = small("M100 0 L180 0 L180 700 L100 700 Z");
        let (left, right) = (kept.points[0][0].x, kept.points[0][1].x);
        assert!((right - left - 66.4).abs() < 0.5 && ((left + right) / 2.0 - 91.0).abs() < 0.5, "{left} {right}");
        assert!((kept.wider.0 - 7.2).abs() < 0.5 && (kept.wider.1 - 7.2).abs() < 0.5, "{:?}", kept.wider);
    }

    /// The box of a mark is its stroke, and is not held: each bar stays around its middle, a dot on the baseline stays there, any other
    /// around its middle, and a comma's tail keeps its length.
    #[test]
    fn marks_get_heavier_around_their_place() {
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| format!("M{x0} {y0} L{x1} {y0} L{x1} {y1} L{x0} {y1} Z ");
        let (dot, high_dot) = (rect(60., 0., 160., 100.), rect(60., 400., 160., 500.));
        let comma = "M60 0 L100 0 L70 -120 L110 -120 L160 0 L160 100 L60 100 Z ";
        // Each box after strokes of 150 %: left, bottom, right, top of every path.
        let cases: [(&str, String, &[[f64; 4]]); 10] = [
            ("hyphen", rect(50., 250., 350., 330.), &[[50., 230., 350., 350.]]),
            ("underscore", rect(0., -130., 500., -50.), &[[0., -150., 500., -30.]]),
            ("equal", rect(50., 200., 550., 260.) + &rect(50., 400., 550., 460.), &[[50., 185., 550., 275.], [50., 385., 550., 475.]]),
            (
                "Xi",
                rect(50., 0., 550., 80.) + &rect(80., 310., 520., 390.) + &rect(50., 620., 550., 700.),
                &[[50., 0., 550., 120.], [80., 290., 520., 410.], [50., 580., 550., 700.]],
            ),
            ("period", dot.clone(), &[[40., 0., 180., 140.]]),
            ("bullet", rect(50., 250., 250., 450.), &[[30., 230., 270., 470.]]),
            ("colon", dot.clone() + &high_dot, &[[40., 0., 180., 140.], [40., 380., 180., 520.]]),
            ("comma", comma.to_owned(), &[[40., -120., 180., 140.]]),
            ("i", rect(70., 0., 150., 500.) + &rect(60., 600., 160., 700.), &[[50., 0., 170., 500.], [40., 580., 180., 720.]]),
            ("quotes", rect(60., 450., 140., 700.) + &rect(260., 450., 340., 700.), &[[40., 450., 160., 700.], [240., 450., 360., 700.]]),
        ];
        let mut heavier = scaling(1.0, 1.0);
        (heavier.shares.upright, heavier.shares.level) = (1.5, 1.5);
        heavier.heights = vec![0.0, 500.0, 700.0];
        heavier.stem = Some(80.0);
        for (name, svg, boxes) in cases {
            let kept = keep(&drawn(&svg), &heavier).unwrap();
            assert_eq!(kept.points.len(), boxes.len());
            for (points, wanted) in kept.points.iter().zip(boxes) {
                let got = points.iter().fold(NO_BOX, |b, p| around(b, [p.x, p.y, p.x, p.y]));
                assert!(got.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1.0), "{name}: {got:?}, not {wanted:?}");
            }
        }
    }

    /// An l with a tail gets all of its weight: the stem around its middle, and a tail that is as thick as asked up to its cut end, which goes out
    /// by less than the stem does.
    #[test]
    fn an_l_with_a_tail_gets_its_stroke() {
        let l = "M60 700 L60 110 C60 40 100 0 160 0 C175 0 190 2 200 5 L192 82 C188 81 182 80 176 80 C152 80 140 92 140 120 L140 700 Z";
        // The stem is 80 wide around 100, and the tail reaches .75 of that beyond it: its end goes out by 5 / 8 of what the stem does.
        for (share, left, right, end) in [(1.5, 40.0, 160.0, 212.5), (0.4, 84.0, 116.0, 185.0)] {
            let mut weight = scaling(1.0, 1.0);
            (weight.shares.upright, weight.shares.level) = (share, share);
            let kept = keep(&drawn(l), &weight).unwrap();
            let p = &kept.points[0];
            assert_eq!(kept.share, 1.0, "nothing is given up");
            let far = p.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
            let (stem, cut) = ((p[0].x, p[p.len() - 1].x), (p[8] - p[7]).hypot());
            assert!((stem.0 - left).abs() < 1.0 && (stem.1 - right).abs() < 1.0 && (far - end).abs() < 1.0, "{share}: {stem:?} {far}");
            assert!((cut - share * 77.0).abs() < 8.0, "{share}: the tail ends {cut} thick");
            assert!((kept.wider.0 - (60.0 - left)).abs() < 1.0 && (kept.wider.1 - (end - 200.0)).abs() < 1.0, "{:?}", kept.wider);
        }
    }

    /// At a fifth of the thickness the rounded corners take up more than the end of the bar: it gets as thin as they let it.
    #[test]
    fn a_bar_with_rounded_corners_gets_lighter() {
        let bar = "M60 0 L340 0 C346 0 350 4 350 10 L350 55 C350 61 346 65 340 65 L60 65 C54 65 50 61 50 55 L50 10 C50 4 54 0 60 0 Z";
        let mut lighter = scaling(1.0, 1.0);
        (lighter.shares.upright, lighter.shares.level) = (0.2, 0.2);
        let kept = keep(&drawn(bar), &lighter).unwrap();
        let b = kept.points[0].iter().fold(NO_BOX, |b, p| around(b, [p.x, p.y, p.x, p.y]));
        assert!(b[3] - b[1] < 40.0 && (b[1] + b[3] - 65.0).abs() < 1.0, "{b:?}");
    }

    /// From the cut end of the flag to the far side of the stem is no stroke: kept as one, it takes the flat top's place.
    #[test]
    fn the_flat_top_of_a_one_stays_beside_its_flag() {
        let one = small("M208 0 L288 0 L288 660 L218 660 L18 541 L39 468 L208 560 Z");
        let p = &one.points[0];
        let (stem, top) = (p[1].x - p[0].x, p[2].x - p[3].x);
        assert!((stem - 66.4).abs() < 1.0 && top > 0.5 * stem, "{stem} {top}");
    }

    #[test]
    fn the_white_of_a_four_shrinks_no_more_than_the_four() {
        // One path that crosses itself: its white lies between the nodes 8, the left end of the bar's top edge, and 11, in the stem.
        let four = small("M468 0 L468 717 L328 717 L30 301 L30 214 L612 214 L643 317 L533 302 L74 302 L92 268 L396 670 L365 665 L365 0 Z");
        let p = &four.points[0];
        let (wide, high) = (p[11].x - p[8].x, p[11].y - p[8].y);
        assert!(wide > 0.9 * 0.65 * 291.0 && high > 0.9 * 0.6 * 363.0, "{wide} {high}");
    }

    #[test]
    fn hostile_drawings_give_an_error_or_stay() {
        let mut nan = drawn("M0 0 L100 0 L100 700 L0 700 Z");
        nan[0].nodes[0].point.x = f64::NAN;
        assert!(keep(&nan, &scaling(0.8, 0.8)).is_err());
        assert!(keep(&drawn("M0 0 L100 0 L100 700 Z"), &scaling(0.0, 1.0)).is_err());
        let many = vec![Contour { closed: true, nodes: vec![Node { point: Point::ZERO, kind: NodeKind::Line }; MAX_MEDIAL_NODES + 1] }];
        assert!(keep(&many, &scaling(0.8, 0.8)).is_err());
        for svg in ["M0 0 L100 0", "M5 5 L5 5 L5 5 Z", "M0 0 L300 300 L300 0 L0 300 Z"] {
            let c = drawn(svg);
            let kept = keep(&c, &scaling(0.8, 0.8)).unwrap();
            assert_eq!(kept.points[0].len(), c[0].nodes.len(), "{svg}");
            assert!(kept.points[0].iter().all(|p| p.x.is_finite() && p.y.is_finite()), "{svg}");
        }
        assert!(keep(&[], &scaling(0.8, 0.8)).unwrap().points.is_empty());
    }
}
