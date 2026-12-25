//! Where the stems of an outline end at a height, and the nodes a serif or a stroke end sits on there.
//!
//! An end is where a straight stem ([`crate::stems`]), upright or leaning, is closed by one level edge: the foot of `n`, the
//! head of `l`. It has two corners, one on each side of the stem.
//!
//! - **Whole**: both sides of the stem end on the level edge.
//! - **Half**: the level edge runs on into a crossbar, as at the foot of `E`. Only the outer corner is one.
//! - A level edge that belongs to two strokes (the point of `V`, the joined heads of `N`) ends neither of them
//!   ([`NoEnd::Joined`]).
//! - A side that leaves the stem before the height and reaches the level edge by a short way of its own has a drawing there: a
//!   serif, a rounded or a cut corner ([`EndCorner::drawn`]). At a half end only what goes outward from the stem is one: the end
//!   of the bar of `Z` lies inside the line of the diagonal.
//!
//! The ends are found on the joined shape ([`crate::stems::joined`]) and looked up in the outline as it is drawn, by the place
//! of the node and the directions of both its sides. A corner that only comes about where two contours cross has no node
//! ([`NoEnd::Overlap`]).
//!
//! What is an end in one master is found by its nodes in the others: [`seat`] says whether they make a corner there too.

use glyphcraft_geom::{BezPath, Line, ParamCurve, PathSeg, Point, Vec2};

use crate::contour::Ring;
use crate::stem_filters::{Loaded, load, path_seg};
use crate::stems::{self, Found, Ink, Side, StemDirection, StemOptions, key};
use crate::{Contour, PathOpError};

/// Both sides of a stem run on from its end for at least this many times its width. Those of the dot of an `i`, of the bar
/// of a `T` and of the arm of an `E` do not; those of an `i` in a very heavy weight do.
pub const LEAST_LENGTH: f64 = 1.3;
/// They run on for at least this share of the em, whatever the width: the dots of light weights are taller than wide.
const LEAST_HEIGHT: f64 = 0.2;
/// The two sides run beside each other in one piece for at least this many times the width of the stem.
const LEAST_BESIDE: f64 = 0.4;
/// How far a stem may lean, in degrees from upright.
pub const MOST_LEAN: f64 = 60.0;
/// How far a level edge may be from level, in degrees.
pub const LEVEL_DEGREES: f64 = 2.0;
/// How far a level edge may be from level however short it is, in font units.
pub const LEVEL_SLACK: f64 = 1.0;
/// How far a drawing at the end of a stem reaches up the stem, as a share of the em.
pub const DRAWING_DEPTH: f64 = 0.2;
/// How far it reaches sideways from the stem, and how far when it is thin there: less than half as thick, at
/// [`DRAWING_REACH`] from the stem, as the stem is wide. The bar of a `T` in a narrow face reaches as far as the serifs of a
/// wide one, and is thicker.
pub const DRAWING_REACH: f64 = 0.1;
pub const THIN_DRAWING_REACH: f64 = 0.2;
/// Most on-curve nodes it has.
const DRAWING_NODES: usize = 12;
/// Widest stem, as a share of the em.
const WIDEST: f64 = 1.0;
/// A straight part this close to the line of a stem's side, in font units, belongs to that side.
const ON_LINE: f64 = 1.0;
/// How far along the two sides of a corner the ink is tested, and how far beside them, in font units.
const ALONG: f64 = 2.0;
const BESIDE: f64 = 0.5;
/// How many points between a stem and its end are tested for ink.
const SAMPLES: u32 = 8;
/// Two sides whose directions differ by less than this sine are the same.
const SAME_WAY: f64 = 0.02;

/// Which ends are looked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EndOptions {
    /// The level edge lies between these two, in font units.
    pub low: f64,
    pub high: f64,
    /// The upper ends of stems; else the lower ones.
    pub head: bool,
    /// Units per em.
    pub em: f64,
    /// How many of the contours, the first ones, have nodes to sit on. The others are ink all the same: what a glyph draws
    /// with components.
    pub own: usize,
}

/// Why a stem has no end at the height, or no corner that a shape can sit on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NoEnd {
    /// Nothing reaches the height.
    Nothing,
    /// A level edge is there, but no straight stem ends on it.
    NoStem,
    /// The outline is round there.
    Round,
    /// The stem is cut at an angle.
    Slanted,
    /// Another stroke joins the stem there.
    Joined,
    /// The corner has no node of its own: it is where two contours cross.
    Overlap,
    /// The corner is on a contour that is no [`EndOptions::own`].
    Part,
    /// The path runs clockwise around the ink.
    Direction,
}

/// One corner at the end of a stem, on the outline as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EndCorner {
    pub contour: usize,
    /// The node on the level edge, an index into the contour's nodes.
    pub node: usize,
    /// The level edge begins at `node` in the direction of the path; else it ends there.
    pub leaves: bool,
    /// The node where a drawing of its own leaves the side of the stem. `None` for a plain corner, where that is `node`.
    pub drawn: Option<usize>,
}

/// The end of one stem.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StemEnd {
    pub left: Option<EndCorner>,
    pub right: Option<EndCorner>,
    /// Both sides of the stem end on the same level edge.
    pub whole: bool,
    /// Why one corner is missing although the level edge closes the stem.
    pub lacks: Option<NoEnd>,
    /// The width of the stem, measured at right angles to it.
    pub width: f64,
}

/// What [`stem_ends`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ends {
    /// From left to right.
    pub ends: Vec<StemEnd>,
    /// Why others have none; without an end, at least one reason.
    pub missed: Vec<NoEnd>,
}

/// The way from one on-curve node of a ring to the next one, in either direction.
struct Way {
    to: usize,
    /// The node that ends the segment in the direction of the path: the segment's own index.
    segment: usize,
    pieces: Vec<PathSeg>,
}

impl Way {
    fn new(ring: &Ring, from: usize, forward: bool) -> Option<Way> {
        let segment = if forward { ring.next(from)? } else { from };
        let to = if forward { segment } else { ring.prev(from)? };
        let mut pieces: Vec<PathSeg> = ring.seg(segment)?.pieces().iter().map(path_seg).collect();
        if !forward {
            pieces.reverse();
            for piece in &mut pieces {
                *piece = piece.reverse();
            }
        }
        Some(Way { to, segment, pieces })
    }

    /// The straight line it is; `None` for a curve and for a way of no length.
    fn line(&self) -> Option<Line> {
        let [piece] = self.pieces.as_slice() else { return None };
        let line = Line::new(piece.start(), piece.end());
        (stems::straight(piece) && line.p0.distance(line.p1) > 1e-6).then_some(line)
    }

    /// The direction it sets out in.
    fn direction(&self) -> Option<Vec2> {
        stems::tangent(self.pieces.first()?, 0.0)
    }
}

fn point(ring: &Ring, j: usize) -> Option<Point> {
    ring.nodes.get(j).map(|r| r.node.point)
}

fn is_level(line: &Line) -> bool {
    let d = line.p1 - line.p0;
    d.x.abs() > 1e-6 && d.y.abs() <= (d.hypot() * LEVEL_DEGREES.to_radians().sin()).max(LEVEL_SLACK) && d.y.abs() < d.x.abs()
}

fn is_steep(d: Vec2) -> bool {
    d.y.abs() >= d.hypot() * MOST_LEAN.to_radians().cos() && d.y != 0.0
}

/// A level edge: straight level segments in a row.
struct Run {
    start: usize,
    end: usize,
    segments: Vec<usize>,
    /// The sign of x along it, from `start` on.
    toward: f64,
    /// Its first segment.
    first: Line,
    first_end: usize,
}

/// The level edge that begins at node `from` of `ring`.
fn run(ring: &Ring, from: usize, forward: bool) -> Result<Run, NoEnd> {
    let way = Way::new(ring, from, forward).ok_or(NoEnd::NoStem)?;
    let first = way.line().ok_or(NoEnd::Round)?;
    if !is_level(&first) {
        return Err(NoEnd::Slanted);
    }
    let toward = (first.p1.x - first.p0.x).signum();
    let mut out = Run { start: from, end: way.to, segments: vec![way.segment], toward, first, first_end: way.to };
    for _ in 1..ring.len() {
        let Some(way) = Way::new(ring, out.end, forward) else { break };
        match way.line() {
            Some(line) if is_level(&line) && (line.p1.x - line.p0.x).signum() == toward && way.to != from => {
                out.end = way.to;
                out.segments.push(way.segment);
            }
            _ => break,
        }
    }
    Ok(out)
}

/// What one side of a stem comes to at the height.
struct Terminal {
    contour: usize,
    run: Run,
    /// The nodes from the side of the stem to the level edge: one for a plain corner.
    way: Vec<usize>,
    /// The direction from there up or down the stem, away from the end.
    stem: Vec2,
    /// The level edge is reached outside the line of the stem's side.
    outward: bool,
    /// Set where it is reached beyond the other side: the way crosses the whole stem, as the bottom of `J` does, and is no
    /// drawing at a corner. The reason is that of the stem.
    across: Option<NoEnd>,
}

/// The x of the line through `line` at height `y`; the line is not level.
fn x_at(line: &Line, y: f64) -> f64 {
    let d = line.p1 - line.p0;
    if d.y == 0.0 { line.p0.x } else { line.p0.x + d.x * (y - line.p0.y) / d.y }
}

/// The ends that the stems of `contours` have at a height. Nodes are looked for in closed contours only. The work is drawn
/// from `work`, which is left at 0 when it does not suffice; what was found until then is returned.
pub fn stem_ends(contours: &[Contour], options: &EndOptions, work: &mut usize) -> Result<Ends, PathOpError> {
    let real = load(contours)?;
    let mut out = Ends::default();
    let sane = [options.low, options.high, options.em].iter().all(|v| v.is_finite()) && options.low <= options.high && options.em > 0.0;
    let within = |y: f64| (options.low..=options.high).contains(&y);
    // A contour of off-curve nodes alone has no ring.
    let blob = |c: &Contour| {
        let side = |s: f64| c.nodes.iter().any(|n| (n.point.y - (options.low + options.high) / 2.0) * s >= 0.0);
        c.closed && !c.nodes.iter().any(crate::Node::on_curve) && side(1.0) && side(-1.0)
    };
    let reaches = real.rings.iter().flatten().flat_map(|r| &r.nodes).any(|r| within(r.node.point.y)) || contours.iter().any(blob);
    if !sane || !reaches {
        out.missed.push(NoEnd::Nothing);
        return Ok(out);
    }
    let joined = stems::join(contours, work);
    let joined = joined.as_deref().map(load).transpose()?;
    let shape = joined.as_ref().unwrap_or(&real);
    let wanted = StemOptions { max_width: options.em * WIDEST, ..StemOptions::default() };
    let found = stems::find_short(&shape.parts, &shape.ink, &wanted, LEAST_BESIDE, work);
    let mut search = Search { shape, options, ink: Ink::new(&shape.ink, *work) };
    for stem in &found {
        if stem.stem.round || stem.stem.direction == StemDirection::Horizontal {
            continue;
        }
        let Some(terminals) = search.terminals(stem) else { break };
        let end = match terminals {
            Reached::No => continue,
            Reached::Missed(why) => Err(why),
            Reached::At(terminals) => end_of(stem, *terminals, &found, shape, &real, options.own),
        };
        match end {
            Ok(end) if !out.ends.iter().any(|e| same(e, &end)) => out.ends.push(end),
            Ok(_) => {}
            Err(why) => out.missed.push(why),
        }
    }
    *work = search.ink.left();
    keep_whole(&mut out.ends);
    let left = |e: &StemEnd| {
        let c = e.left.or(e.right)?;
        contours.get(c.contour)?.nodes.get(c.node).map(|n| n.point.x)
    };
    out.ends.sort_by(|a, b| left(a).unwrap_or(0.0).total_cmp(&left(b).unwrap_or(0.0)));
    if out.ends.is_empty() && out.missed.is_empty() {
        let level = |ring: &Ring| {
            (0..ring.len()).any(|j| point(ring, j).is_some_and(|p| within(p.y)) && [true, false].iter().any(|&forward| run(ring, j, forward).is_ok()))
        };
        out.missed.push(if shape.rings.iter().flatten().any(level) { NoEnd::NoStem } else { NoEnd::Round });
    }
    Ok(out)
}

/// Whether two ends have the same corners.
fn same(a: &StemEnd, b: &StemEnd) -> bool {
    a.left == b.left && a.right == b.right
}

/// Drops an end whose corners are all corners of another one: edges split by a junction can give a stem twice.
fn keep_whole(ends: &mut Vec<StemEnd>) {
    let all = ends.clone();
    let part_of = |e: &StemEnd, o: &StemEnd| (e.left.is_none() || e.left == o.left) && (e.right.is_none() || e.right == o.right);
    ends.retain(|e| !all.iter().any(|o| !same(e, o) && part_of(e, o)));
}

enum Reached {
    /// The stem does not come to the height, or goes past it.
    No,
    Missed(NoEnd),
    /// The two sides, the left one first.
    At(Box<[Option<Terminal>; 2]>),
}

struct Search<'a> {
    shape: &'a Loaded,
    options: &'a EndOptions,
    ink: Ink<'a>,
}

impl Search<'_> {
    /// 1 for heads, -1 for feet: the direction out of the stem.
    fn out(&self) -> f64 {
        if self.options.head { 1.0 } else { -1.0 }
    }

    /// `None` once the budget is spent.
    fn terminals(&mut self, stem: &Found) -> Option<Reached> {
        let (shape, out, reach) = (self.shape, self.out(), self.options.em * DRAWING_DEPTH);
        let lines = [stem.stem.first, stem.stem.second];
        if lines.iter().any(|l| !is_steep(l.p1 - l.p0)) {
            return Some(Reached::No);
        }
        self.ink.spend(shape.parts.len().saturating_mul(2))?;
        // The height as the stem meets it, and how far a point is inside of it.
        let edge = if self.options.head { self.options.high } else { self.options.low };
        let near = if self.options.head { self.options.low } else { self.options.high };
        let mut sides: [Vec<(f64, usize, usize, bool)>; 2] = [Vec::new(), Vec::new()];
        // The straight parts of each side, as the heights of their ends, the one near the end of the stem first.
        let mut spans: [Vec<(f64, f64)>; 2] = [Vec::new(), Vec::new()];
        for ((line, side), spans) in lines.iter().zip(&mut sides).zip(&mut spans) {
            for part in &shape.parts {
                let (a, b) = (part.seg.start(), part.seg.end());
                let off = |p: Point| (p.x - x_at(line, p.y)).abs();
                if !stems::straight(&part.seg) || off(a) > ON_LINE || off(b) > ON_LINE || !is_steep(b - a) {
                    continue;
                }
                let ends = (b.y - a.y) * out > 0.0;
                let (inner, outer) = if ends { (a, b) } else { (b, a) };
                if (outer.y - edge) * out > 0.0 {
                    if (inner.y - near) * out < 0.0 {
                        return Some(Reached::No);
                    }
                    continue;
                }
                spans.push((outer.y, inner.y));
                let inside = ((near - outer.y) * out).max(0.0);
                let Some(node) = (if ends { part.end } else { part.start }) else { continue };
                if inside <= reach {
                    side.push((inside, part.contour, node, ends));
                }
            }
            side.sort_by(|a, b| a.0.total_cmp(&b.0));
            spans.sort_by(|a, b| (b.0 * out).total_cmp(&(a.0 * out)));
        }
        if sides.iter().all(Vec::is_empty) {
            return Some(Reached::No);
        }
        let middle = |line: &Line, other: &Line, y: f64| Point::new((x_at(line, y) + x_at(other, y)) / 2.0, y);
        let [first, second] = &lines;
        let from = [first.p0.y, first.p1.y, second.p0.y, second.p1.y].iter().map(|y| y * out).fold(f64::NEG_INFINITY, f64::max) * out;
        let mut missed = None;
        let mut found: [Option<Terminal>; 2] = [None, None];
        for (k, (side, slot)) in sides.iter().zip(&mut found).enumerate() {
            let (own, other) = if k == 0 { (first, second) } else { (second, first) };
            for &(_, contour, node, forward) in side.iter().take(4) {
                let Some(ring) = shape.rings.get(contour).and_then(Option::as_ref) else { continue };
                match self.terminal(ring, contour, (node, forward), own, other)? {
                    Err(why) => missed = missed.max(Some((side_rank(why), why))),
                    Ok(terminal) => {
                        // Ink all the way: the dot of an `i` lies on the lines of its stem.
                        let y = point(ring, terminal.run.start).map_or(near, |p| p.y);
                        let begin = from - out * (stem.stem.width / 2.0).max(ALONG);
                        let mut whole = true;
                        for i in 0..SAMPLES {
                            let at = begin + (y - begin) * (f64::from(i) + 0.5) / f64::from(SAMPLES);
                            whole &= self.ink.at(middle(first, second, at))?;
                        }
                        if whole {
                            *slot = Some(terminal);
                            break;
                        }
                    }
                }
            }
        }
        let foot = found.iter().flatten().next().and_then(|t| point(shape.rings.get(t.contour)?.as_ref()?, t.run.start)).map_or(near, |p| p.y);
        for (line, other, spans) in [(first, second, &spans[0]), (second, first, &spans[1])] {
            let mut to = foot;
            for &(outer, inner) in spans {
                // Where a crossbar joins the side there is ink beside it all the way between two parts of it. Between an `i` and
                // its dot, and between the arms of an `E`, there is not.
                if (to - outer) * out > ON_LINE && to != foot {
                    let mut whole = true;
                    for i in 0..SAMPLES {
                        let y = to + (outer - to) * (f64::from(i) + 0.5) / f64::from(SAMPLES);
                        whole &= self.ink.at(Point::new(x_at(line, y) * 0.9 + x_at(other, y) * 0.1, y))?;
                    }
                    if !whole {
                        break;
                    }
                }
                if (to - inner) * out > 0.0 {
                    to = inner;
                }
            }
            let d = line.p1 - line.p0;
            let length = (to - foot).abs() * d.hypot() / d.y.abs();
            if length < (stem.stem.width * LEAST_LENGTH).max(self.options.em * LEAST_HEIGHT) {
                return Some(Reached::No);
            }
        }
        let left_first = x_at(first, near) <= x_at(second, near);
        if !left_first {
            found.reverse();
        }
        Some(match (found.iter().any(Option::is_some), missed) {
            (true, _) => Reached::At(Box::new(found)),
            (false, Some((_, why))) => Reached::Missed(why),
            (false, None) => Reached::No,
        })
    }

    /// What the side of a stem that ends at `node` comes to. `own` is the line of that side.
    fn terminal(&mut self, ring: &Ring, contour: usize, (node, forward): (usize, bool), own: &Line, other: &Line) -> Option<Result<Terminal, NoEnd>> {
        let Some(at) = point(ring, node) else { return Some(Err(NoEnd::NoStem)) };
        let inward = (x_at(other, at.y) - x_at(own, at.y)).signum();
        let Some(up) = Way::new(ring, node, !forward) else { return Some(Err(NoEnd::NoStem)) };
        let Some(stem) = up.direction() else { return Some(Err(NoEnd::NoStem)) };
        let within = |y: f64| (self.options.low..=self.options.high).contains(&y);
        let mut why = None;
        if within(at.y) {
            match run(ring, node, forward) {
                Ok(run) if run.toward == inward => {
                    let terminal = Terminal { contour, run, way: vec![node], stem, outward: false, across: None };
                    if self.is_corner(at, stem, inward)? {
                        return Some(Ok(terminal));
                    }
                    why = Some(NoEnd::Overlap);
                }
                Ok(_) => {}
                Err(_) => why = Way::new(ring, node, forward).map(|step| leads(&step, own, other)),
            }
        }
        // A way of its own from the side of the stem to the level edge.
        let (depth, reach) = (self.options.em * DRAWING_DEPTH, self.options.em * THIN_DRAWING_REACH);
        let width = (x_at(other, at.y) - x_at(own, at.y)).abs();
        let mut way = vec![node];
        let mut drawn: Vec<PathSeg> = Vec::new();
        // The side turns into a curve, and no straight line leads away from the stem since: round the bottom of a narrow
        // counter the way comes to the other stroke, which joins nothing.
        let mut turns = Way::new(ring, node, forward).is_some_and(|step| step.line().is_none());
        // It came to the height that way, or turned back from it: whatever follows, the end is round.
        let mut round = false;
        let near_edge = if self.options.head { self.options.low } else { self.options.high };
        for _ in 0..DRAWING_NODES {
            let Some(last) = way.last().copied() else { break };
            let Some(step) = Way::new(ring, last, forward) else { break };
            turns &= step.line().is_none_or(|line| is_steep(line.p1 - line.p0));
            if let (true, Some(a), Some(b)) = (turns, point(ring, last), point(ring, step.to)) {
                round |= (b.y - near_edge) * self.out() >= 0.0 || (b.y - a.y) * self.out() < -ON_LINE;
            }
            let round = round || turns;
            let near = |p: Point| {
                let inside = (at.y - p.y) * self.out();
                (p.x - x_at(own, p.y)).abs() <= reach && inside <= depth.min(ALONG) && -inside <= depth * 2.0
            };
            if !step.pieces.iter().all(|piece| [piece.start(), piece.end(), piece.eval(0.5)].into_iter().all(near)) || way.contains(&step.to) {
                why = why.or(Some(if round { NoEnd::Round } else { leads(&step, own, other) }));
                break;
            }
            way.push(step.to);
            drawn.extend(step.pieces);
            let Some(p) = point(ring, step.to) else { break };
            if !within(p.y) {
                continue;
            }
            match run(ring, step.to, forward) {
                Ok(run) if run.toward == inward => {
                    let at_least = self.options.em * DRAWING_REACH;
                    let thick = thickness(&drawn, own, at_least, p.y);
                    let bent = if round { NoEnd::Round } else { NoEnd::Joined };
                    let off = (p.x - x_at(own, p.y)) * inward;
                    let across = (off > width + ON_LINE).then_some(bent);
                    if across.is_none() && thick * 2.0 >= width {
                        why = Some(bent);
                        break;
                    }
                    return Some(Ok(Terminal { contour, run, way, stem, outward: off < 0.0, across }));
                }
                Ok(_) => {}
                Err(_) if round => why = why.or(Some(NoEnd::Round)),
                Err(_) => why = why.or(Way::new(ring, step.to, forward).map(|step| leads(&step, own, other))),
            }
        }
        Some(Err(why.unwrap_or(NoEnd::NoStem)))
    }

    /// Whether `at` is a corner with ink inside and none outside: `stem` runs up or down the stem, the level edge toward
    /// `inward`.
    fn is_corner(&mut self, at: Point, stem: Vec2, inward: f64) -> Option<bool> {
        for (p, wanted) in around(at, stem, inward, self.out()) {
            if self.ink.at(p)? != wanted {
                return Some(false);
            }
        }
        Some(true)
    }
}

/// Points about a corner at `at`, and whether each is ink when the corner is one. `stem` is the unit direction away from the
/// end, `inward` the sign of x along the level edge, `out` 1 for heads and -1 for feet.
fn around(at: Point, stem: Vec2, inward: f64, out: f64) -> [(Point, bool); 4] {
    let level = Vec2::new(inward, 0.0);
    let down = Vec2::new(0.0, out * BESIDE);
    [
        (at + stem * ALONG + level * ALONG, true),
        (at + stem * ALONG - level * BESIDE, false),
        (at + level * ALONG + down, false),
        (at - level * BESIDE + down, false),
    ]
}

/// How thick a drawing at the end of a stem is `reach` away from the side `own`: how high its way `drawn` runs there over the
/// level edge at `y`. 0 where it does not come that far.
fn thickness(drawn: &[PathSeg], own: &Line, reach: f64, y: f64) -> f64 {
    let off = |p: Point| (p.x - x_at(own, p.y)).abs();
    let steps = drawn.iter().flat_map(|piece| (0..SAMPLES).map(move |i| [i, i + 1].map(|i| piece.eval(f64::from(i) / f64::from(SAMPLES)))));
    for [a, b] in steps {
        let (from, to) = (off(a), off(b));
        if from <= reach && to > reach {
            return (a.y + (b.y - a.y) * (reach - from) / (to - from) - y).abs();
        }
    }
    0.0
}

/// Which reason of the two sides of one stem counts, the greater one: where the outline is round or cut on one side, the other
/// side only looks as if it met a crossbar.
fn side_rank(why: NoEnd) -> u8 {
    match why {
        NoEnd::Nothing | NoEnd::NoStem => 0,
        NoEnd::Joined => 1,
        NoEnd::Round => 2,
        NoEnd::Slanted => 3,
        NoEnd::Overlap | NoEnd::Part | NoEnd::Direction => 4,
    }
}

/// Why the side `own` of a stem comes to no end where the outline goes on with `step`. `other` is the other side.
fn leads(step: &Way, own: &Line, other: &Line) -> NoEnd {
    let Some(line) = step.line() else { return NoEnd::Round };
    let level = is_level(&line);
    if (line.p1.x - x_at(other, line.p1.y)).abs() <= ON_LINE {
        // Straight across to the other side, and the stem ends at another height or is cut.
        return if level { NoEnd::NoStem } else { NoEnd::Slanted };
    }
    let inward = (x_at(other, line.p0.y) - x_at(own, line.p0.y)).signum();
    match (level, is_steep(line.p1 - line.p0)) {
        (true, _) if (line.p1.x - line.p0.x).signum() == inward => NoEnd::NoStem,
        // A crossbar, or the other stroke of a pointed `V`.
        (true, _) | (_, true) => NoEnd::Joined,
        _ => NoEnd::Slanted,
    }
}

/// The end that two sides of a stem make, on the nodes of the first `own` contours of `real`.
fn end_of(stem: &Found, [left, right]: [Option<Terminal>; 2], found: &[Found], shape: &Loaded, real: &Loaded, own: usize) -> Result<StemEnd, NoEnd> {
    let closes = |a: &Terminal, b: &Terminal| a.contour == b.contour && a.run.end == b.run.start && b.run.end == a.run.start;
    let whole = matches!((&left, &right), (Some(a), Some(b)) if closes(a, b));
    let across = [&left, &right].into_iter().flatten().find_map(|t| t.across);
    if let Some(why) = across.filter(|_| whole) {
        return Err(why);
    }
    // The level edge of a half end is a side of a crossbar.
    let bar = |t: &Terminal| {
        let of_run =
            |part: usize| shape.parts.get(part).is_some_and(|p| p.contour == t.contour && p.end.is_some_and(|j| t.run.segments.contains(&j)));
        found
            .iter()
            .filter(|f| !f.stem.round && f.stem.direction == StemDirection::Horizontal)
            .any(|f| f.sides.iter().flatten().any(|side| matches!(side, Side::Edge(part) if of_run(*part))))
    };
    let mut lacks: Option<NoEnd> = None;
    let mut corner = |t: Option<Terminal>| {
        let t = t.filter(|t| whole || (bar(t) && (t.way.len() == 1 || t.outward) && t.across.is_none()))?;
        real_corner(&t, shape, real, own).map_err(|why| lacks = lacks.max(Some(why))).ok()
    };
    let (left, right) = (corner(left), corner(right));
    if left.is_none() && right.is_none() {
        return Err(lacks.map_or(across.unwrap_or(NoEnd::Joined), |why| why.max(NoEnd::Joined)));
    }
    let lacks = lacks.filter(|_| whole);
    let whole = whole && left.is_some() && right.is_some();
    Ok(StemEnd { left, right, whole, lacks, width: stem.stem.width })
}

/// The corner `t` of the joined shape on the outline as it is drawn. Where several contours have the corner, it is the one
/// whose side runs farthest up the stem. Only the first `own` contours count.
fn real_corner(t: &Terminal, shape: &Loaded, real: &Loaded, own: usize) -> Result<EndCorner, NoEnd> {
    let ring = shape.rings.get(t.contour).and_then(Option::as_ref).ok_or(NoEnd::Overlap)?;
    let places: Option<Vec<(i64, i64)>> = t.way.iter().map(|&j| point(ring, j).map(key)).collect();
    let places = places.ok_or(NoEnd::Overlap)?;
    let first = places.first().ok_or(NoEnd::Overlap)?;
    let same_way = |a: Vec2, b: Vec2| a.cross(b).abs() <= SAME_WAY && a.dot(b) > 0.0;
    let level = Vec2::new(t.run.toward, 0.0);
    let mut best: Option<(f64, EndCorner)> = None;
    let (mut turned, mut part) = (false, false);
    for (contour, ring) in real.rings.iter().enumerate() {
        let Some(ring) = ring else { continue };
        for j in 0..ring.len() {
            if point(ring, j).map(key) != Some(*first) {
                continue;
            }
            for forward in [true, false] {
                let Some(up) = Way::new(ring, j, !forward) else { continue };
                if !up.direction().is_some_and(|d| same_way(d, t.stem)) {
                    continue;
                }
                let mut last = Some(j);
                for place in places.iter().skip(1) {
                    last = last.and_then(|j| Way::new(ring, j, forward)).map(|w| w.to).filter(|&j| point(ring, j).map(key) == Some(*place));
                }
                let Some(last) = last else { continue };
                if !Way::new(ring, last, forward).and_then(|w| w.direction()).is_some_and(|d| d.dot(level) > 0.0 && is_flat(d)) {
                    continue;
                }
                // Ink on the left of the path: a corner that turns left.
                let turn = if forward { (-t.stem).cross(level) } else { (-level).cross(t.stem) };
                if turn <= 0.0 {
                    turned = true;
                    continue;
                }
                if contour >= own {
                    part = true;
                    continue;
                }
                let source = |j: usize| ring.nodes.get(j).and_then(|r| r.src);
                let (Some(node), Some(side)) = (source(last), source(j)) else { continue };
                let length = point(ring, up.to).zip(point(ring, j)).map_or(0.0, |(a, b)| a.distance(b));
                if best.is_none_or(|(l, _)| length > l) {
                    best = Some((length, EndCorner { contour, node, leaves: forward, drawn: (last != j).then_some(side) }));
                }
            }
        }
    }
    best.map(|(_, c)| c).ok_or(match (part, turned) {
        (true, _) => NoEnd::Part,
        (_, true) => NoEnd::Direction,
        _ => NoEnd::Overlap,
    })
}

fn is_flat(d: Vec2) -> bool {
    d.y.abs() < d.x.abs()
}

/// How a corner lies in one master.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seat {
    /// Where the side of the stem meets the level edge.
    pub at: Point,
    /// How far the segment beside the corner runs along the stem, and how far the level one does.
    pub side: f64,
    pub edge: f64,
    /// The node at the far end of the level segment.
    pub next: usize,
    /// The unit direction of the stem's side away from the end, and the sign of x along the level edge.
    pub stem: Vec2,
    pub toward: f64,
}

/// What a whole layer fills, of one contour or of many.
pub struct Fill(BezPath);

impl Fill {
    pub fn of(contours: &[Contour]) -> Result<Fill, PathOpError> {
        Ok(Fill(load(contours)?.ink))
    }

    /// Whether the plain corner at `seat` is one on the whole drawing: ink inside it and none outside. Another contour may
    /// cover it. `None` once `work` is spent, which is then 0.
    pub fn is_open(&self, seat: &Seat, head: bool, work: &mut usize) -> Option<bool> {
        let mut ink = Ink::new(&self.0, *work);
        let mut open = true;
        for (p, wanted) in around(seat.at, seat.stem, seat.toward, if head { 1.0 } else { -1.0 }) {
            open &= ink.at(p) == Some(wanted);
        }
        *work = ink.left();
        (*work > 0).then_some(open)
    }
}

/// How the corner `corner`, found on another master with the same nodes, lies on `contour`; else why it is no corner there. Its
/// height does not matter.
pub fn seat(contour: &Contour, corner: &EndCorner, head: bool) -> Result<Seat, NoEnd> {
    let ring = Ring::from_contour(contour).map_err(|_| NoEnd::NoStem)?;
    let place = |node: usize| ring.nodes.iter().position(|r| r.src == Some(node)).ok_or(NoEnd::NoStem);
    let node = place(corner.node)?;
    let side = corner.drawn.map_or(Ok(node), place)?;
    if !ring.closed {
        return Err(NoEnd::NoStem);
    }
    let level = run(&ring, node, corner.leaves)?;
    let up = Way::new(&ring, side, !corner.leaves).ok_or(NoEnd::NoStem)?;
    let stem = up.direction().ok_or(NoEnd::NoStem)?;
    if !is_steep(stem) || (stem.y > 0.0) == head {
        return Err(NoEnd::NoStem);
    }
    let along = Vec2::new(level.toward, 0.0);
    let turn = if corner.leaves { (-stem).cross(along) } else { (-along).cross(stem) };
    if turn <= 0.0 {
        return Err(NoEnd::Direction);
    }
    let (foot, start) = point(&ring, node).zip(point(&ring, side)).ok_or(NoEnd::NoStem)?;
    let at = if corner.drawn.is_some() { Point::new(x_at(&Line::new(start, start + stem), foot.y), foot.y) } else { foot };
    let far = point(&ring, up.to).ok_or(NoEnd::NoStem)?;
    let edge = (level.first.p1.x - at.x) * level.toward;
    if edge <= 0.0 {
        return Err(NoEnd::NoStem);
    }
    let next = ring.nodes.get(level.first_end).and_then(|r| r.src).ok_or(NoEnd::NoStem)?;
    Ok(Seat { at, side: at.distance(far), edge, next, stem, toward: level.toward })
}

/// Whether the drawing at `corner`, found on another master, begins on the side of the stem on `contour` too, where no end was
/// looked for or found. The side runs straight up from there for at least the least height of a stem. Where it bends into
/// another straight line, that one is the shorter: else the stem ends higher up, and what lies below belongs to the drawing.
pub fn begins_on_stem(contour: &Contour, corner: &EndCorner, em: f64) -> bool {
    let Ok(ring) = Ring::from_contour(contour) else { return false };
    let side = corner.drawn.unwrap_or(corner.node);
    let Some(mut at) = ring.nodes.iter().position(|r| r.src == Some(side)) else { return false };
    let mut along: Option<Vec2> = None;
    let mut length = 0.0;
    for _ in 0..ring.len() {
        let Some(way) = Way::new(&ring, at, !corner.leaves) else { break };
        let Some(line) = way.line().filter(|line| is_steep(line.p1 - line.p0)) else { break };
        let own = line.p0.distance(line.p1);
        let direction = (line.p1 - line.p0) / own;
        let first = *along.get_or_insert(direction);
        if first.cross(direction).abs() > SAME_WAY || first.dot(direction) <= 0.0 {
            if own > length {
                return false;
            }
            break;
        }
        length += own;
        at = way.to;
    }
    length >= em * LEAST_HEIGHT
}

#[cfg(test)]
#[path = "stem_ends_tests.rs"]
mod tests;
