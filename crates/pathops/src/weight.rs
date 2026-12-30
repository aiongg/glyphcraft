//! What keeps a drawing whole when its nodes are moved: where the edges of a heavier or lighter drawing go, how the
//! handles follow, and which flaws a drawing has that the one it was made from did not have.
//!
//! An edge moves by no more than a part of the room in front of it: the counter when strokes grow, the stroke itself when
//! they shrink. So a small counter gets smaller, and does not close. Each end of a segment has a factor from 0 to 1 for
//! the part of the change it takes. Both sides of a smooth node take the smaller one, and so do the two ends of a straight
//! line and all upright or level lines that lie on one coordinate and run the same way: else a stem would lean.
//!
//! The notch between a stem and the arch that comes out of it is no counter ([`Track::notch`]): it ends in a point and is
//! open on the other side, so nothing closes when both edges take the whole change; the point only moves along the stem.
//! Were it one, the stem would stay thinner than the arch, since the whole edge takes the smallest part.
//!
//! Every upright and every level edge moves alike, or each edge by what its own stroke gains ([`Gain`]).
//!
//! What the factors cannot prevent is found afterwards by [`flaws`].

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_geom::{Line, ParamCurve, PathSeg, Point, Rect, Vec2};

use crate::contour::{Contour, Ring, Seg, angle_degrees, dist_to_segment, round_to_grid};
use crate::stem_filters::path_seg;
use crate::{PathOpError, stems};

/// Lines a curved piece counts as in the tests of this module.
const STEPS: usize = 12;
/// The part of the room in front of the middle of a segment that it may take, and of a quarter from either end, where the
/// next segment is near.
const ROOM: [(f64, f64); 3] = [(0.5, 0.3), (0.25, 0.45), (0.75, 0.45)];
/// The part of a stroke that one of its edges may take where the stroke is given a thickness of its own: that is never
/// nothing, and the edge across takes the other half.
const HALF: f64 = 0.48;
/// A corner goes at most this many times as far as the edges that meet there.
const MITER: f64 = 2.0;
/// A short edge that keeps less than this part of its length turns round, or as good as that.
const TURNS: f64 = 0.1;
/// The part of its length that a segment keeps.
const KEEP: f64 = 0.3;
/// How the factors at the ends of a segment go down that would become shorter than that, and how often.
const EASE: (f64, usize) = (0.7, 12);
/// Two directions within this many degrees are one, at a node that is smooth or as good as smooth.
pub(crate) const SMOOTH_DEGREES: f64 = 8.0;
const AS_GOOD_AS_SMOOTH_DEGREES: f64 = 2.0;
/// The least and the most a handle is stretched with its segment.
const STRETCH: (f64, f64) = (0.1, 4.0);
/// A segment that runs along an axis for less than this part of its length says nothing about the stretch on that axis.
const ALONG: f64 = 0.3;
/// The most level an edge at the tip of a stroke is: the part of its direction that is level.
const POINTED: f64 = 0.9;
/// How far the outline turns at least at the open end of a notch, in degrees.
const OUTER_CORNER_DEGREES: f64 = 45.0;
/// How near an outline a point lies on it, in font units.
const ON_OUTLINE: f64 = 0.01;
/// An edge inside another stroke runs along that one, as the end of a bar in a stem does, when the sine of the angle between
/// it and a line straight across the stroke is at least this; else it crosses the stroke.
const RUNS_ALONG: f64 = 0.7;
/// How far beside an edge its two sides are tested, in font units.
const BESIDE: f64 = 0.5;
/// The side of a loop that counts as a flaw, as a part of the em.
const LOOP: f64 = 0.012;
/// A path with less than this part of the area it had has closed up.
const CLOSED: f64 = 0.1;
/// Areas below this, in square units, are none.
const NO_AREA: f64 = 1.0;
/// Bounding boxes compared in the time of one segment visit of an ink test.
const BOXES: usize = 8;

/// A flaw a drawing got when its nodes were moved. The numbers are places in the list of contours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// The path runs across itself.
    Crosses(usize),
    /// The path has turned inside out, or next to nothing is left of it.
    Closed(usize),
    /// A segment of the path runs the other way.
    Turned(usize),
    /// Two paths cross that were apart, or one has come into or out of the other.
    Touch(usize, usize),
}

/// Takes `cost` from `work`; false, and nothing left, when it does not suffice.
pub(crate) fn spend(work: &mut usize, cost: usize) -> bool {
    match work.checked_sub(cost) {
        Some(left) => {
            *work = left;
            true
        }
        None => {
            *work = 0;
            false
        }
    }
}

/// A closed ring with the pieces of each segment; segment `j` ends at node `j`.
pub(crate) struct Track<'r> {
    pub ring: &'r Ring,
    pieces: Vec<Vec<PathSeg>>,
}

impl<'r> Track<'r> {
    pub fn new(ring: &'r Ring) -> Self {
        let pieces = (0..ring.len()).map(|j| ring.seg(j).map(|s| s.pieces().iter().map(path_seg).collect()).unwrap_or_default()).collect();
        Self { ring, pieces }
    }

    fn node(&self, j: usize) -> Point {
        self.ring.nodes.get(j).map_or(Point::ZERO, |r| r.node.point)
    }

    /// The two ends of segment `j`.
    pub fn ends(&self, j: usize) -> (Point, Point) {
        (self.ring.prev(j).map_or(Point::ZERO, |i| self.node(i)), self.node(j))
    }

    pub fn straight(&self, j: usize) -> bool {
        self.ring.nodes.get(j).is_some_and(|r| r.ctrl.is_empty())
    }

    /// The place at the part `t` of segment `j`, and the direction there.
    pub fn along(&self, j: usize, t: f64) -> Option<(Point, Vec2)> {
        let pieces = self.pieces.get(j)?;
        let at = t * pieces.len() as f64;
        let k = (at.floor() as usize).min(pieces.len().checked_sub(1)?);
        let piece = pieces.get(k)?;
        let t = (at - k as f64).clamp(0.0, 1.0);
        Some((piece.eval(t), stems::tangent(piece, t)?))
    }

    /// The outline as lines, each with its segment.
    pub fn lines(&self) -> Vec<(usize, Line)> {
        let mut out = Vec::new();
        for (j, piece) in self.pieces.iter().enumerate().flat_map(|(j, list)| list.iter().map(move |p| (j, p))) {
            let steps = if matches!(piece, PathSeg::Line(_)) { 1 } else { STEPS };
            let mut from = piece.eval(0.0);
            for i in 1..=steps {
                let to = piece.eval(i as f64 / steps as f64);
                if from != to {
                    out.push((j, Line::new(from, to)));
                }
                from = to;
            }
        }
        out
    }

    /// The place at the part `t` of segment `j` on the lines that [`Track::lines`] draws it with, and the direction of the
    /// segment there. On a large curve it lies beside [`Track::along`]'s place.
    pub fn on_lines(&self, j: usize, t: f64) -> Option<(Point, Vec2)> {
        let (place, run) = self.along(j, t)?;
        if self.straight(j) {
            return Some((place, run));
        }
        let steps = (STEPS * self.pieces.get(j)?.len()) as f64;
        let before = (t * steps).floor().min(steps - 1.0);
        let (a, b) = (self.along(j, before / steps)?.0, self.along(j, (before + 1.0) / steps)?.0);
        Some((a.lerp(b, t * steps - before), run))
    }

    /// How long segment `j` is.
    pub fn length(&self, j: usize) -> f64 {
        let steps = if self.straight(j) { 1 } else { STEPS };
        let places: Vec<Point> = (0..=steps).filter_map(|i| self.along(j, i as f64 / steps as f64)).map(|(p, _)| p).collect();
        places.windows(2).map(|w| if let [a, b] = w { a.distance(*b) } else { 0.0 }).sum()
    }

    pub fn area(&self) -> f64 {
        self.lines().iter().map(|(_, l)| l.p0.to_vec2().cross(l.p1.to_vec2())).sum::<f64>() / 2.0
    }

    pub fn meets_smoothly(&self, j: usize) -> bool {
        self.angle(j).is_some_and(|degrees| degrees <= SMOOTH_DEGREES)
    }

    /// The degrees by which the path turns towards the ink at node `j`; below 0 it turns away, and the white has the corner.
    pub fn turn(&self, j: usize, outward: f64) -> Option<f64> {
        let (a, b) = (self.ring.tangent_in(j)?, self.ring.tangent_out(j)?);
        Some((a.cross(b) * outward).atan2(a.dot(b)).to_degrees())
    }

    /// Whether node `j` is the tip of a stroke that points up or down: a corner of the ink between two edges neither of which
    /// is level.
    fn points_up_or_down(&self, j: usize, outward: f64) -> bool {
        let (Some(a), Some(b)) = (self.ring.tangent_in(j), self.ring.tangent_out(j)) else { return false };
        a.y * b.y < 0.0 && a.x.abs().max(b.x.abs()) < POINTED && self.turn(j, outward).is_some_and(|turn| turn > 0.0)
    }

    /// Whether the white at node `j` is a notch: an acute corner that opens to the outside, as between a stem and the arch
    /// that comes out of it. One of its two edges is straight and ends in an outer corner of the ink; the sides of a
    /// counter end in corners of the white, or go on smoothly. Beside a curve that edge has to be a stem: a level bar
    /// above a bowl, as in an e, closes an opening that needs its room.
    fn notch(&self, j: usize, outward: f64) -> bool {
        if self.turn(j, outward).is_none_or(|turn| turn >= -90.0) {
            return false;
        }
        let next = self.ring.next(j);
        let edges = [(Some(j), self.ring.prev(j)), (next, next)];
        let is_straight = |segment: Option<usize>| segment.is_some_and(|s| self.straight(s));
        let both = edges.iter().all(|(segment, _)| is_straight(*segment));
        let stands = |segment: Option<usize>| {
            segment.is_some_and(|s| {
                let (a, b) = self.ends(s);
                (b.y - a.y).abs() >= (b.x - a.x).abs()
            })
        };
        let ends_outside = |end: Option<usize>| end.and_then(|end| self.turn(end, outward)).is_some_and(|turn| turn >= OUTER_CORNER_DEGREES);
        edges.into_iter().any(|(segment, end)| is_straight(segment) && (both || stands(segment)) && ends_outside(end))
    }

    /// The degrees by which the path turns at node `j`.
    pub fn angle(&self, j: usize) -> Option<f64> {
        Some(angle_degrees(self.ring.tangent_in(j)?, self.ring.tangent_out(j)?))
    }
}

/// How far the white (`growing`) or the ink goes on from `from` in the direction `to`, infinite where nothing ends it.
/// `None` where the other of the two lies just beside `from`: that edge is not on the outside of the shape.
fn room(lines: &[Line], from: Point, to: Vec2, growing: bool) -> Option<f64> {
    let p = from + to * BESIDE;
    let mut hits: Vec<(f64, i32)> = Vec::new();
    for l in lines {
        let (a, b) = (to.cross(l.p0 - p), to.cross(l.p1 - p));
        if (a <= 0.0) == (b <= 0.0) {
            continue;
        }
        let t = (l.p0.lerp(l.p1, a / (a - b)) - p).dot(to);
        if t > 0.0 {
            hits.push((t, if b > a { 1 } else { -1 }));
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut winding: i32 = hits.iter().map(|h| h.1).sum();
    if (winding != 0) == growing {
        return None;
    }
    for (t, sign) in hits {
        winding -= sign;
        if (winding != 0) == growing {
            return Some(t + BESIDE);
        }
    }
    Some(f64::INFINITY)
}

/// The room in front of one place of a segment.
struct Room {
    /// How far the place goes with the whole change.
    push: f64,
    /// How far it may go.
    most: f64,
    /// The horizontal places where the room begins and ends, and how far it runs across: kept counters give way there.
    from: f64,
    to: f64,
    across: f64,
}

/// One side of a node: the direction of the path there, `None` where the edge lies inside the ink or has no length, and the
/// part of the change it takes.
#[derive(Clone, Copy, Debug)]
struct Side {
    tangent: Option<Vec2>,
    part: f64,
}

/// A straight edge inside the ink of a drawing that gets thinner, as at the end of a bar in a stem.
#[derive(Clone, Copy)]
struct Tucked {
    tangent: Vec2,
    out: Vec2,
    /// How far the outside of the shape comes nearer, and how far off it is.
    push: f64,
    free: f64,
    /// How thick the stroke is that the edge lies in, where that is known.
    within: Option<f64>,
}

impl Tucked {
    /// The edge follows the side of the stem it came in by, and stops short of the other one. Where the stem is known, the
    /// edge keeps its place in it.
    fn by(&self, share: f64) -> Vec2 {
        let near = self.push * share;
        if let Some(within) = self.within {
            return self.out * (near * (2.0 * (self.free / within).min(1.0) - 1.0));
        }
        self.out * near.min(self.free - near)
    }
}

struct Edge {
    outward: f64,
    /// Before and after each node.
    sides: Vec<[Side; 2]>,
    smooth: Vec<bool>,
    rooms: Vec<Vec<Room>>,
    open: Vec<bool>,
    tucked: Vec<Option<Tucked>>,
}

/// The stroke that an edge lies in.
enum Around {
    /// The edge runs along it: how far the side of the stroke comes nearer, and how thick the stroke is that way.
    Along { push: f64, thick: f64 },
    /// The edge crosses it.
    Crossed,
}

/// By how much edges move outwards.
pub(crate) enum Gain {
    /// Half of what upright and level strokes gain; a leaning one gains something between the two.
    Axes(Vec2),
    /// Each edge by half of what its own stroke gains.
    Each {
        /// For each ring and segment, at its start and at its end.
        each: Vec<Vec<[f64; 2]>>,
        /// How thick that stroke is.
        widths: Vec<Vec<[f64; 2]>>,
        /// For each ring and node, of the level strokes around it: what heights are held with.
        level: Vec<Vec<f64>>,
    },
}

impl Gain {
    /// Where the edge at the part `t` of segment `j` of ring `c` goes, `out` being the way to the outside.
    fn push(&self, c: usize, j: usize, t: f64, out: Vec2) -> Vec2 {
        match self {
            Self::Axes(gain) => Vec2::new(gain.x * out.x, gain.y * out.y),
            Self::Each { each, .. } => {
                let [a, b] = each.get(c).and_then(|ring| ring.get(j)).copied().unwrap_or_default();
                out * (a + (b - a) * t)
            }
        }
    }

    /// The stroke that ends `free` before `from` in the direction `out`. `None` where edges do not go by their strokes.
    fn stroke_around(&self, lines: &[Line], of: &[(usize, usize)], from: Point, out: Vec2, free: f64) -> Option<Around> {
        let Self::Each { each, widths, .. } = self else { return None };
        let meets = |l: &Line| {
            let (a, b) = (out.cross(l.p0 - from), out.cross(l.p1 - from));
            (a <= 0.0) != (b <= 0.0) && ((l.p0.lerp(l.p1, a / (a - b)) - from).dot(out) - free).abs() < 2.0 * BESIDE
        };
        let (line, (c, j)) = lines.iter().zip(of).find(|(l, _)| meets(l))?;
        let mean = |list: &[Vec<[f64; 2]>]| list.get(*c)?.get(*j).map(|[a, b]| (a + b) / 2.0);
        // Seen along `out` a leaning stroke is thicker.
        let square = out.cross(line.p1 - line.p0).abs() / (line.p1 - line.p0).hypot();
        if square < RUNS_ALONG {
            return Some(Around::Crossed);
        }
        let thick = mean(widths)? / square;
        (thick > 0.0).then_some(Around::Along { push: -mean(each)? / square, thick })
    }

    fn level(&self, c: usize, j: usize) -> f64 {
        match self {
            Self::Axes(gain) => gain.y,
            Self::Each { level, .. } => level.get(c).and_then(|ring| ring.get(j)).copied().unwrap_or(0.0),
        }
    }
}

/// A drawing that gets heavier or lighter.
pub(crate) struct Weigh<'r> {
    tracks: Vec<Option<Track<'r>>>,
    edges: Vec<Option<Edge>>,
    /// Straight upright or level lines on one coordinate that run the same way: (ring, segment).
    aligned: Vec<Vec<(usize, usize)>>,
    gain: Gain,
}

/// Where the nodes go beside the change of weight.
pub(crate) struct Shift<'f> {
    /// What is added at a horizontal place, so that counters keep their widths.
    pub across: &'f dyn Fn(f64) -> f64,
    /// What is added at a height for an edge that moved outwards by the given number, so that heights stay.
    pub up: &'f dyn Fn(f64, f64) -> f64,
}

impl<'r> Weigh<'r> {
    /// `ink_left`: for each ring, whether the ink lies left of its direction. `inside`: whether a segment (ring, segment)
    /// lies inside the ink. `whole`: the outlines of the whole drawing, which `rings` may be a part of. `None` when `work`
    /// ran out.
    pub fn new(
        rings: &'r [Option<Ring>],
        whole: &[Option<Ring>],
        ink_left: &[bool],
        inside: impl Fn(usize, usize) -> bool,
        gain: Gain,
        work: &mut usize,
    ) -> Option<Self> {
        let of_ring = |(c, r): (usize, &Option<Ring>)| -> Vec<((usize, usize), Line)> {
            r.as_ref().map(|r| Track::new(r).lines().into_iter().map(|(j, l)| ((c, j), l)).collect()).unwrap_or_default()
        };
        let (line_of, lines): (Vec<(usize, usize)>, Vec<Line>) = whole.iter().enumerate().flat_map(of_ring).unzip();
        let cost = lines.len() / BOXES + 1;
        let mut tracks = Vec::with_capacity(rings.len());
        let mut edges = Vec::with_capacity(rings.len());
        let mut on_line: BTreeMap<(bool, i64, bool), Vec<(usize, usize)>> = BTreeMap::new();
        for (c, ring) in rings.iter().enumerate() {
            let Some(ring) = ring else {
                tracks.push(None);
                edges.push(None);
                continue;
            };
            let track = Track::new(ring);
            let outward = if ink_left.get(c).copied().unwrap_or(true) { 1.0 } else { -1.0 };
            let n = ring.len();
            let open: Vec<bool> = (0..n).map(|j| !inside(c, j)).collect();
            let is_open = |j: Option<usize>| j.and_then(|j| open.get(j)).copied().unwrap_or(false);
            let own = track.lines();
            let notches: Vec<bool> = (0..n).map(|j| track.notch(j, outward)).collect();
            let is_notch = |j: Option<usize>| j.and_then(|j| notches.get(j)).copied().unwrap_or(false);
            let (mut rooms, mut tucked) = (Vec::with_capacity(n), Vec::with_capacity(n));
            for j in 0..n {
                let mut list = Vec::new();
                // The other edges of the notches at the two ends of the segment.
                let beside = [(ring.prev(j), ring.prev(j)), (Some(j), ring.next(j))].map(|(node, edge)| edge.filter(|_| is_notch(node)));
                let in_notch = |at: Point| {
                    let mut lines = own.iter().filter(|(segment, _)| beside.contains(&Some(*segment)));
                    lines.any(|(_, l)| dist_to_segment(at, l.p0, l.p1) < ON_OUTLINE)
                };
                for (t, share) in ROOM.into_iter().filter(|_| is_open(Some(j))) {
                    let Some((from, tangent)) = track.along(j, t) else { continue };
                    let out = Vec2::new(tangent.y, -tangent.x) * outward;
                    let push = gain.push(c, j, t, out);
                    let far = push.hypot();
                    if far < 1e-6 {
                        continue;
                    }
                    if !spend(work, cost) {
                        return None;
                    }
                    let to = push / far;
                    let growing = push.dot(out) > 0.0;
                    let Some(free) = room(&lines, from, to, growing).filter(|d| d.is_finite()) else { continue };
                    if growing && in_notch(from + to * free) {
                        continue;
                    }
                    let share = if !growing && matches!(gain, Gain::Each { .. }) { HALF } else { share };
                    list.push(Room { push: far, most: free * share, from: from.x, to: from.x + to.x * free, across: to.x });
                }
                rooms.push(list);
                let middle = if is_open(Some(j)) || !track.straight(j) { None } else { track.along(j, 0.5) };
                tucked.push(match middle {
                    Some((from, tangent)) => {
                        let out = Vec2::new(tangent.y, -tangent.x) * outward;
                        let push = -gain.push(c, j, 0.5, out).dot(out);
                        if !spend(work, cost) {
                            return None;
                        }
                        let by_stroke = matches!(gain, Gain::Each { .. });
                        let free = if push > 0.0 || by_stroke { room(&lines, from, out, false) } else { None };
                        free.filter(|d| d.is_finite()).and_then(|free| {
                            let (push, within) = match gain.stroke_around(&lines, &line_of, from, out, free) {
                                Some(Around::Along { push, thick }) => (push, Some(thick)),
                                // It goes with the edges beside it. At the slight bend there the amount of another stroke
                                // would send the node far along them.
                                Some(Around::Crossed) => return None,
                                None => (push, None),
                            };
                            (push > 0.0).then_some(Tucked { tangent, out, push, free, within })
                        })
                    }
                    None => None,
                });
                let (a, b) = track.ends(j);
                let e = b - a;
                if is_open(Some(j)) && track.straight(j) && e.hypot() >= 1.0 {
                    if e.x.abs() < 1e-9 {
                        on_line.entry((true, (b.x * 100.0).round() as i64, e.y > 0.0)).or_default().push((c, j));
                    } else if e.y.abs() < 1e-9 {
                        on_line.entry((false, (b.y * 100.0).round() as i64, e.x > 0.0)).or_default().push((c, j));
                    }
                }
            }
            let sides = (0..n)
                .map(|j| {
                    let side = |tangent: Option<Vec2>, open: bool| Side { tangent: tangent.filter(|_| open), part: 1.0 };
                    [side(ring.tangent_in(j), is_open(Some(j))), side(ring.tangent_out(j), is_open(ring.next(j)))]
                })
                .collect();
            let smooth = (0..n).map(|j| track.meets_smoothly(j)).collect();
            edges.push(Some(Edge { outward, sides, smooth, rooms, open, tucked }));
            tracks.push(Some(track));
        }
        Some(Self { tracks, edges, aligned: on_line.into_values().filter(|list| list.len() > 1).collect(), gain })
    }

    /// Where the on-curve nodes of each ring go with the part `share` of the change, on `grid`.
    pub fn places(&mut self, share: f64, shift: &Shift<'_>, grid: f64) -> Vec<Vec<Point>> {
        for edge in self.edges.iter_mut().flatten() {
            let n = edge.sides.len();
            for j in 0..n {
                // Kept counters give way by half of what they gain on either side.
                let part = |r: &Room| (r.most + ((shift.across)(r.to) - (shift.across)(r.from)) * r.across / 2.0).max(0.0) / (r.push * share);
                let least = edge.rooms.get(j).map_or(1.0, |list| list.iter().map(part).fold(1.0, f64::min));
                edge.set(j, least);
            }
        }
        let mut moved = Vec::new();
        for _ in 0..EASE.1 {
            self.level();
            moved = self.moved(share);
            if !self.ease(&moved, shift) {
                break;
            }
        }
        let mut out = Vec::with_capacity(self.tracks.len());
        for (c, ((track, edge), by)) in self.tracks.iter().zip(&self.edges).zip(moved).enumerate() {
            let (Some(track), Some(edge)) = (track, edge) else {
                out.push(Vec::new());
                continue;
            };
            let place = |(j, by): (usize, Vec2)| {
                let p = track.node(j);
                let up = (shift.up)(p.y, self.gain.level(c, j) * share) * edge.level_part(j);
                let mut to = p + by + Vec2::new((shift.across)(p.x), up);
                if matches!(self.gain, Gain::Each { .. }) && (shift.up)(p.y, 1.0).abs() == 1.0 && track.points_up_or_down(j, edge.outward) {
                    to.y = p.y;
                }
                if (to - p).hypot() < 1e-9 { p } else { round_to_grid(to, grid) }
            };
            out.push(by.into_iter().enumerate().map(place).collect());
        }
        out
    }

    /// The smallest factor that [`Weigh::places`] left on an edge longer than `length`: below 1 where a stroke is too
    /// thin for the whole change.
    pub fn least_part(&self, length: f64) -> f64 {
        let mut least: f64 = 1.0;
        for (track, edge) in self.tracks.iter().zip(&self.edges) {
            let (Some(track), Some(edge)) = (track, edge) else { continue };
            for j in (0..edge.sides.len()).filter(|&j| edge.open.get(j) == Some(&true)) {
                let (a, b) = track.ends(j);
                if (b - a).hypot() > length {
                    least = least.min(edge.least(j));
                }
            }
        }
        least
    }

    /// Gives the ends that go together the smaller factor of them.
    fn level(&mut self) {
        for _ in 0..4 {
            for (track, edge) in self.tracks.iter().zip(&mut self.edges) {
                let (Some(track), Some(edge)) = (track, edge) else { continue };
                for ([a, b], smooth) in edge.sides.iter_mut().zip(&edge.smooth) {
                    if *smooth && a.tangent.is_some() && b.tangent.is_some() {
                        let least = a.part.min(b.part);
                        (a.part, b.part) = (least, least);
                    }
                }
                for j in 0..edge.sides.len() {
                    if track.straight(j) {
                        edge.set(j, edge.least(j));
                    }
                }
            }
            for line in &self.aligned {
                let least = line.iter().filter_map(|(c, j)| Some(self.edges.get(*c)?.as_ref()?.least(*j))).fold(1.0, f64::min);
                for (c, j) in line {
                    if let Some(Some(edge)) = self.edges.get_mut(*c) {
                        edge.set(*j, least);
                    }
                }
            }
        }
    }

    fn moved(&self, share: f64) -> Vec<Vec<Vec2>> {
        let of = |c: usize, (track, edge): (&Track<'_>, &Edge)| -> Vec<Vec2> {
            // `end`: which end of the segment, 0 or 1.
            let by = |side: &Side, segment: Option<usize>, end: f64| -> Option<(Vec2, Vec2)> {
                match side.tangent {
                    Some(t) => {
                        let far = match &self.gain {
                            Gain::Axes(gain) => {
                                let gain = *gain * share;
                                Vec2::new(gain.x * t.y, -gain.y * t.x)
                            }
                            each => each.push(c, segment?, end, Vec2::new(t.y, -t.x)) * share,
                        };
                        Some((t, far * (edge.outward * side.part)))
                    }
                    None => edge.tucked.get(segment?).copied().flatten().map(|t| (t.tangent, t.by(share))),
                }
            };
            let n = edge.sides.len();
            let node = |(j, ([a, b], smooth)): (usize, (&[Side; 2], &bool))| corner(by(a, Some(j), 1.0), by(b, (j + 1).checked_rem(n), 0.0), *smooth);
            let mut out: Vec<Vec2> = edge.sides.iter().zip(&edge.smooth).enumerate().map(node).collect();
            if matches!(self.gain, Gain::Axes(_)) {
                return out;
            }
            // A short edge between two strokes, as where the two sides of a notch meet, would turn round when they part. It
            // goes as it is to where the edges beside it meet.
            for j in (0..n).filter(|j| track.straight(*j)) {
                let (Some(i), Some(next)) = (track.ring.prev(j), track.ring.next(j)) else { continue };
                let (a, b) = track.ends(j);
                let (Some(from), Some(to)) = (out.get(i).copied(), out.get(j).copied()) else { continue };
                if i == j || (b - a + to - from).dot(b - a) > TURNS * (b - a).hypot2() {
                    continue;
                }
                let (Some([before, _]), Some([_, after])) = (edge.sides.get(i), edge.sides.get(j)) else { continue };
                let both = corner(by(before, Some(i), 1.0), by(after, Some(next), 0.0), false);
                for k in [i, j] {
                    if let Some(slot) = out.get_mut(k) {
                        *slot = both;
                    }
                }
            }
            out
        };
        let pairs = self.tracks.iter().zip(&self.edges).enumerate();
        pairs.map(|(c, (track, edge))| track.as_ref().zip(edge.as_ref()).map(|pair| of(c, pair)).unwrap_or_default()).collect()
    }

    /// Lowers the factors that push the ends of a segment together until too little is left of it; whether there was one.
    fn ease(&mut self, moved: &[Vec<Vec2>], shift: &Shift<'_>) -> bool {
        let mut any = false;
        for ((track, edge), by) in self.tracks.iter().zip(&mut self.edges).zip(moved) {
            let (Some(track), Some(edge)) = (track, edge) else { continue };
            for j in 0..edge.sides.len() {
                let Some(i) = track.ring.prev(j).filter(|_| edge.open.get(j) == Some(&true)) else { continue };
                let (a, b) = track.ends(j);
                let (e, len) = (b - a, (b - a).hypot());
                let (Some(da), Some(db)) = (by.get(i), by.get(j)) else { continue };
                let after = e + *db - *da + Vec2::new((shift.across)(b.x) - (shift.across)(a.x), 0.0);
                if len < 1.0 || after.dot(e) / len >= KEEP * len {
                    continue;
                }
                any = true;
                // The edges beyond the two ends are the ones that push.
                if let Some([before, _]) = edge.sides.get_mut(i) {
                    before.part *= EASE.0;
                }
                if let Some([_, after]) = edge.sides.get_mut(j) {
                    after.part *= EASE.0;
                }
            }
        }
        any
    }
}

impl Edge {
    fn before(&self, j: usize) -> usize {
        j.checked_sub(1).unwrap_or(self.sides.len().saturating_sub(1))
    }

    /// The smaller factor of the two ends of segment `j`.
    fn least(&self, j: usize) -> f64 {
        let end = self.sides.get(j).map_or(1.0, |s| s[0].part);
        let start = self.sides.get(self.before(j)).map_or(1.0, |s| s[1].part);
        end.min(start)
    }

    fn set(&mut self, j: usize, part: f64) {
        let before = self.before(j);
        if let Some([a, _]) = self.sides.get_mut(j) {
            a.part = part;
        }
        if let Some([_, b]) = self.sides.get_mut(before) {
            b.part = part;
        }
    }

    /// The factor of the more level one of the two edges at node `j`: the one that holds a height.
    fn level_part(&self, j: usize) -> f64 {
        match self.sides.get(j) {
            Some([Side { tangent: Some(a), part }, Side { tangent: Some(b), .. }]) if a.y.abs() <= b.y.abs() => *part,
            Some([_, Side { tangent: Some(_), part }]) | Some([Side { tangent: Some(_), part }, _]) => *part,
            // A node inside the ink goes with what lies around it.
            _ => 1.0,
        }
    }
}

/// How far the node between two edges goes, each given by its direction and by how far it moves: to where the moved edges
/// meet, and at most [`MITER`] times as far as they go.
fn corner(a: Option<(Vec2, Vec2)>, b: Option<(Vec2, Vec2)>, smooth: bool) -> Vec2 {
    let (Some((ta, wa)), Some((tb, wb))) = (a.or(b), b.or(a)) else { return Vec2::ZERO };
    let den = ta.cross(tb);
    if smooth || den.abs() < 1e-6 {
        return (wa + wb) * 0.5;
    }
    let by = wa + ta * ((wb - wa).cross(tb) / den);
    let most = MITER * wa.hypot().max(wb.hypot());
    if by.hypot() <= most {
        return by;
    }
    // On an upright or level edge the node stays on that edge, so that stems stay upright and heights stay.
    for (t, w) in [(ta, wa), (tb, wb)] {
        if t.x.abs().min(t.y.abs()) < 1e-6 {
            let far = (most * most - w.hypot2()).max(0.0).sqrt();
            return w + t * (by - w).dot(t).clamp(-far, far);
        }
    }
    by * (most / by.hypot())
}

/// `ring` with its nodes at `to`: the handles stretched as their segments are, and smooth nodes smooth. The control points
/// of each segment, on `grid`. A segment whose ends stay is left as it is.
pub(crate) fn follow(ring: &Ring, to: &[Point], grid: f64) -> Vec<Vec<Point>> {
    let track = Track::new(ring);
    let n = ring.len();
    let place = |j: Option<usize>| j.and_then(|j| to.get(j)).copied();
    let mut still = vec![true; n];
    let mut out: Vec<Vec<Point>> = Vec::with_capacity(n);
    for (j, node) in ring.nodes.iter().enumerate() {
        let ctrl: Vec<Point> = node.ctrl.iter().map(|c| c.point).collect();
        let (a, b) = track.ends(j);
        let (Some(a2), Some(b2)) = (place(ring.prev(j)), place(Some(j))) else {
            out.push(ctrl);
            continue;
        };
        if ctrl.is_empty() || (a2 == a && b2 == b) {
            if let Some(slot) = still.get_mut(j) {
                *slot = a2 == a && b2 == b;
            }
            out.push(ctrl);
            continue;
        }
        if let Some(slot) = still.get_mut(j) {
            *slot = false;
        }
        out.push(stretched(&ctrl, (a, b), (a2, b2)));
    }
    let both_stay = |j: usize, i: usize| still.get(j) == Some(&true) && still.get(i) == Some(&true);
    for j in 0..n {
        let Some(i) = ring.next(j) else { continue };
        let flagged = ring.nodes.get(j).is_some_and(|r| r.node.smooth);
        let limit = if flagged { SMOOTH_DEGREES } else { AS_GOOD_AS_SMOOTH_DEGREES };
        if both_stay(j, i) || track.angle(j).is_none_or(|degrees| degrees > limit) {
            continue;
        }
        let (Some(p), Some(before), Some(after)) = (place(Some(j)), place(ring.prev(j)), place(Some(i))) else { continue };
        let (last, first) = (out.get(j).and_then(|c| c.last().copied()), out.get(i).and_then(|c| c.first().copied()));
        let (into, on) = (p - last.unwrap_or(before), first.unwrap_or(after) - p);
        if into.hypot() < 1e-6 || on.hypot() < 1e-6 {
            continue;
        }
        // The one control point of a quadratic segment serves both its ends, and stays.
        let free = |k: usize| out.get(k).is_some_and(|c| c.len() > 1);
        let sum = match (free(j), free(i)) {
            (true, true) => into.normalize() + on.normalize(),
            (true, false) => on,
            (false, true) => into,
            (false, false) => continue,
        };
        if sum.hypot() < 1e-6 {
            continue;
        }
        let (d, turn_in, turn_on) = (sum.normalize(), free(j), free(i));
        if let Some(c) = out.get_mut(j).filter(|_| turn_in).and_then(|c| c.last_mut()) {
            *c = p - d * into.hypot();
        }
        if let Some(c) = out.get_mut(i).filter(|_| turn_on).and_then(|c| c.first_mut()) {
            *c = p + d * on.hypot();
        }
    }
    for (list, node) in out.iter_mut().zip(&ring.nodes) {
        for (c, was) in list.iter_mut().zip(&node.ctrl) {
            if *c != was.point {
                *c = round_to_grid(*c, grid);
            }
        }
    }
    out
}

/// The control points `ctrl` of the segment from `a` to `b` once it runs from `a2` to `b2`.
fn stretched(ctrl: &[Point], (a, b): (Point, Point), (a2, b2): (Point, Point)) -> Vec<Point> {
    // One control point stays where the directions at both ends meet, where that is about as far on as it was.
    if let [c] = ctrl {
        let (u, v) = (*c - a, *c - b);
        let den = u.cross(v);
        if den.abs() > 1e-6 {
            let (s, t) = ((b2 - a2).cross(v) / den, (b2 - a2).cross(u) / den);
            if s > STRETCH.0 && s < STRETCH.1 && t > STRETCH.0 && t < STRETCH.1 {
                return vec![a2 + u * s];
            }
        }
    }
    let (e, f) = (b - a, b2 - a2);
    let len = e.hypot();
    let whole = if len > 1e-6 { f.hypot() / len } else { 1.0 };
    let axis = |e: f64, f: f64| {
        let own = if e.abs() > 1e-6 { f / e } else { whole };
        let counts = (e.abs() / len.max(1e-9) / ALONG).min(1.0);
        (own * counts + whole * (1.0 - counts)).clamp(STRETCH.0, STRETCH.1)
    };
    let (x, y) = (axis(e.x, f.x), axis(e.y, f.y));
    let by = |c: Point, from: Point, to: Point| to + Vec2::new((c.x - from.x) * x, (c.y - from.y) * y);
    let last = ctrl.len().saturating_sub(1);
    let one = |(i, c): (usize, &Point)| {
        let part = if last == 0 { 0.5 } else { i as f64 / last as f64 };
        by(*c, a, a2).lerp(by(*c, b, b2), part)
    };
    ctrl.iter().enumerate().map(one).collect()
}

/// `contour` with the on-curve nodes of `ring`, which was read from it, at `to` and the control points at `ctrl`.
pub(crate) fn written(contour: &Contour, ring: &Ring, to: &[Point], ctrl: &[Vec<Point>]) -> Contour {
    let mut out = contour.clone();
    let n = out.nodes.len();
    for (j, r) in ring.nodes.iter().enumerate() {
        let Some(s) = r.src else { continue };
        if let (Some(node), Some(p)) = (out.nodes.get_mut(s), to.get(j)) {
            node.point = *p;
        }
        let k = r.ctrl.len();
        for (i, p) in ctrl.get(j).into_iter().flatten().enumerate().take(k) {
            // The control points of the segment that ends at node `s` come right before it, wrapping round.
            if let Some(node) = out.nodes.get_mut((s + n).saturating_sub(k).saturating_add(i) % n.max(1)) {
                node.point = *p;
            }
        }
    }
    out
}

fn rings(contours: &[Contour]) -> Result<Vec<Option<Ring>>, PathOpError> {
    let usable = |r: &Ring| r.closed && r.len() >= 2 && r.nodes.iter().all(|r| r.src.is_some());
    contours.iter().map(|c| Ok(Some(Ring::from_contour(c)?).filter(usable))).collect()
}

/// Whether two lists of contours have the same nodes, whatever their places.
fn alike(a: &[Contour], b: &[Contour]) -> bool {
    let same = |a: &Contour, b: &Contour| {
        a.closed == b.closed && a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(a, b)| a.kind == b.kind)
    };
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
}

/// `after`, which was made from `before` by moving its nodes, with the handles of `before` stretched to the new places of
/// the on-curve nodes. Contours that are not closed stay as they are, and so does all when the nodes are not the same.
pub fn refit(before: &[Contour], after: &[Contour], grid: f64) -> Result<Vec<Contour>, PathOpError> {
    if !alike(before, after) {
        return Ok(after.to_vec());
    }
    let (old, new) = (rings(before)?, rings(after)?);
    let one = |((contour, old), new): ((&Contour, &Option<Ring>), &Option<Ring>)| {
        let (Some(old), Some(new)) = (old, new) else { return contour.clone() };
        let to: Vec<Point> = new.nodes.iter().map(|r| round_to_grid(r.node.point, grid)).collect();
        written(contour, new, &to, &follow(old, &to, grid))
    };
    Ok(after.iter().zip(&old).zip(&new).map(one).collect())
}

/// Whether a handle of `after` points back, or lies beyond the other end of its segment, where it did not in `before`.
pub fn folded(before: &[Contour], after: &[Contour]) -> Result<bool, PathOpError> {
    if !alike(before, after) {
        return Ok(false);
    }
    let (old, new) = (rings(before)?, rings(after)?);
    let pairs = old.iter().zip(&new).filter_map(|(a, b)| Some((a.as_ref()?, b.as_ref()?)));
    Ok(pairs.into_iter().any(|(old, new)| (0..old.len()).any(|j| segment_folds(old, new, j))))
}

/// Whether a handle of `after` points back against its counterpart in `before`. This is what two drawings that were each
/// made by hand are compared with: a handle beyond the other end of its segment, as [`folded`] finds it too, is there in
/// every bow without a node at its extreme.
pub fn turned_back(before: &Contour, after: &Contour) -> Result<bool, PathOpError> {
    let (before, after) = (std::slice::from_ref(before), std::slice::from_ref(after));
    if !alike(before, after) {
        return Ok(false);
    }
    let (old, new) = (rings(before)?, rings(after)?);
    let mut pairs = old.iter().zip(&new).filter_map(|(a, b)| Some((a.as_ref()?, b.as_ref()?)));
    Ok(pairs.any(|(old, new)| (0..old.len()).any(|j| old.seg(j).zip(new.seg(j)).is_some_and(|(old, new)| handle_back(&old, &new)))))
}

/// The first and the last handle of a segment.
fn handles(s: &Seg<'_>) -> Option<(Point, Point)> {
    s.ctrl.first().map(|c| c.point).zip(s.ctrl.last().map(|c| c.point))
}

fn handle_back(old: &Seg<'_>, new: &Seg<'_>) -> bool {
    let (Some((a, b)), Some((c, d))) = (handles(old), handles(new)) else { return false };
    let back = |was: Vec2, is: Vec2| was.hypot() >= 1.0 && was.dot(is) < 0.0;
    back(a - old.from, c - new.from) || back(b - old.to, d - new.to)
}

fn segment_folds(old: &Ring, new: &Ring, j: usize) -> bool {
    let (Some(old), Some(new)) = (old.seg(j), new.seg(j)) else { return false };
    if handle_back(&old, &new) {
        return true;
    }
    let (Some((a, b)), Some((c, d))) = (handles(&old), handles(&new)) else { return false };
    let beyond = |s: &Seg<'_>, p: Point| {
        let out = |v: f64, a: f64, b: f64| v < a.min(b) - 1.0 || v > a.max(b) + 1.0;
        out(p.x, s.from.x, s.to.x) || out(p.y, s.from.y, s.to.y)
    };
    [(a, c), (b, d)].into_iter().any(|(was, is)| beyond(&new, is) && !beyond(&old, was))
}

fn tracks(rings: &[Option<Ring>]) -> Vec<Option<Track<'_>>> {
    rings.iter().map(|r| r.as_ref().map(Track::new)).collect()
}

/// A line of a drawing: its ring, its place in the ring, and the segment it belongs to.
struct Bit {
    ring: usize,
    at: usize,
    segment: usize,
    line: Line,
}

/// A place where a ring crosses itself.
struct Loop {
    ring: usize,
    at: Point,
    /// The area that the loop there has against the direction of the ring.
    area: f64,
    /// The two segments that cross there, in the order of the ring, and whether the second one crosses the first to the left.
    segments: (usize, usize),
    left: bool,
}

impl Loop {
    /// Whether this is the crossing `was` in a ring of `n` nodes that were moved: of the same segments or the ones next to
    /// them, the same way.
    fn goes_on(&self, was: &Self, n: usize) -> bool {
        let near = |a: usize, b: usize| a.abs_diff(b) <= 1 || a.abs_diff(b) + 1 >= n;
        let ((a, b), (c, d)) = (self.segments, was.segments);
        // Where the ring begins, a crossing that slides on changes the order of its two segments.
        near(a, c) && near(b, d) && self.left == was.left || near(a, d) && near(b, c) && self.left != was.left
    }
}

/// Where rings cross themselves, and the pairs of rings that cross.
type Crossings = (Vec<Loop>, BTreeSet<(usize, usize)>);

/// The crossings of a drawing; `None` when `work` ran out.
fn crossings(tracks: &[Option<Track<'_>>], work: &mut usize) -> Option<Crossings> {
    let mut bits: Vec<Bit> = Vec::new();
    // For each ring, the areas under its lines summed up to each line.
    let mut sums: Vec<Vec<f64>> = Vec::with_capacity(tracks.len());
    for (ring, track) in tracks.iter().enumerate() {
        let lines = track.as_ref().map(Track::lines).unwrap_or_default();
        let mut sum = vec![0.0];
        for (at, (segment, line)) in lines.into_iter().enumerate() {
            sum.push(sum.last().copied().unwrap_or(0.0) + line.p0.to_vec2().cross(line.p1.to_vec2()) / 2.0);
            bits.push(Bit { ring, at, segment, line });
        }
        sums.push(sum);
    }
    let low = |b: &Bit| b.line.p0.x.min(b.line.p1.x);
    bits.sort_by(|a, b| low(a).total_cmp(&low(b)));
    let (mut loops, mut pairs) = (Vec::new(), BTreeSet::new());
    for (k, a) in bits.iter().enumerate() {
        let high = a.line.p0.x.max(a.line.p1.x);
        let mut seen = 0usize;
        for b in bits.iter().skip(k + 1).take_while(|b| low(b) <= high) {
            seen += 1;
            let Some(at) = cross(&a.line, &b.line) else { continue };
            if a.ring != b.ring {
                pairs.insert((a.ring.min(b.ring), a.ring.max(b.ring)));
                continue;
            }
            let (first, last) = if a.at < b.at { (a, b) } else { (b, a) };
            let Some(sum) = sums.get(a.ring).filter(|_| last.at - first.at > 1) else { continue };
            let up_to = |i: usize| sum.get(i).copied().unwrap_or(0.0);
            let whole = sum.last().copied().unwrap_or(0.0);
            let x = at.to_vec2();
            let one = x.cross(first.line.p1.to_vec2()) / 2.0 + up_to(last.at) - up_to(first.at + 1) + last.line.p0.to_vec2().cross(x) / 2.0;
            let small = if one.abs() <= (whole - one).abs() { one } else { whole - one };
            loops.push(Loop {
                ring: a.ring,
                at,
                area: if small * whole < 0.0 { small.abs() } else { 0.0 },
                segments: (first.segment, last.segment),
                left: (first.line.p1 - first.line.p0).cross(last.line.p1 - last.line.p0) > 0.0,
            });
        }
        if !spend(work, seen / BOXES + 1) {
            return None;
        }
    }
    Some((loops, pairs))
}

/// Where two lines cross; not where one only touches the other.
fn cross(a: &Line, b: &Line) -> Option<Point> {
    let apart = |a0: f64, a1: f64, b0: f64, b1: f64| a0.max(a1) < b0.min(b1) || b0.max(b1) < a0.min(a1);
    if apart(a.p0.y, a.p1.y, b.p0.y, b.p1.y) || apart(a.p0.x, a.p1.x, b.p0.x, b.p1.x) {
        return None;
    }
    let side = |l: &Line, p: Point| (l.p1 - l.p0).cross(p - l.p0);
    let (c, d) = (side(a, b.p0), side(a, b.p1));
    if c * d >= -1e-6 || side(b, a.p0) * side(b, a.p1) >= -1e-6 {
        return None;
    }
    Some(b.p0.lerp(b.p1, c / (c - d)))
}

/// Whether the outlines of two rings come within a unit of each other. True, too, when `work` ran out.
fn touch(a: &Track<'_>, b: &Track<'_>, work: &mut usize) -> bool {
    let (a, b) = (a.lines(), b.lines());
    if !spend(work, a.len().saturating_mul(b.len()) / BOXES + 1) {
        return true;
    }
    let near = |p: Point, l: &Line| {
        let e = l.p1 - l.p0;
        let t = ((p - l.p0).dot(e) / e.hypot2().max(1e-9)).clamp(0.0, 1.0);
        p.distance(l.p0 + e * t) < 1.0
    };
    a.iter().any(|(_, x)| b.iter().any(|(_, y)| near(x.p0, y) || near(y.p0, x)))
}

/// The pairs of rings where the middle of a segment of one has come into or out of the other. Shapes of one height that
/// slide into each other do not cross: their lines lie on each other.
fn strayed(old: &[Option<Track<'_>>], new: &[Option<Track<'_>>], work: &mut usize) -> BTreeSet<(usize, usize)> {
    let outlines = |tracks: &[Option<Track<'_>>]| -> Vec<Vec<Line>> {
        tracks.iter().map(|t| t.as_ref().map(|t| t.lines().into_iter().map(|(_, l)| l).collect()).unwrap_or_default()).collect()
    };
    let bounds = |lines: &[Line]| lines.iter().map(|l| Rect::from_points(l.p0, l.p1)).reduce(|a, b| a.union(b));
    let overlap = |a: Option<Rect>, b: Option<Rect>| a.zip(b).is_some_and(|(a, b)| a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1);
    let with_bounds = |list: Vec<Vec<Line>>| -> Vec<(Option<Rect>, Vec<Line>)> { list.into_iter().map(|l| (bounds(&l), l)).collect() };
    let (was, is) = (with_bounds(outlines(old)), with_bounds(outlines(new)));
    let mut out = BTreeSet::new();
    for (a, tracks) in old.iter().zip(new).enumerate() {
        let (Some(before), Some(after)) = tracks else { continue };
        let (Some((box_was, _)), Some((box_is, _))) = (was.get(a), is.get(a)) else { continue };
        for (b, ((other_was, lines_was), (other_is, lines_is))) in was.iter().zip(&is).enumerate() {
            if !spend(work, 1) {
                return out;
            }
            if a == b || !(overlap(*box_was, *other_was) || overlap(*box_is, *other_is)) {
                continue;
            }
            if !spend(work, before.ring.len().saturating_mul(lines_was.len() + lines_is.len()) / BOXES) {
                return out;
            }
            let came_or_went = |j: usize| match (before.along(j, 0.5), after.along(j, 0.5)) {
                (Some((p, _)), Some((q, _))) => encloses(lines_was, p) != encloses(lines_is, q),
                _ => false,
            };
            if (0..before.ring.len()).any(came_or_went) {
                out.insert((a.min(b), a.max(b)));
            }
        }
    }
    out
}

/// Whether the closed outline `lines` runs round `p`.
fn encloses(lines: &[Line], p: Point) -> bool {
    let turn = |l: &Line| {
        if (l.p0.y <= p.y) == (l.p1.y <= p.y) || l.p0.x + (p.y - l.p0.y) / (l.p1.y - l.p0.y) * (l.p1.x - l.p0.x) <= p.x {
            0
        } else if l.p1.y > l.p0.y {
            1
        } else {
            -1
        }
    };
    lines.iter().map(turn).sum::<i32>() != 0
}

/// The flaws of `after`, which was made from `before` by moving its nodes. What `before` had already is none: a loop that is
/// about as large, a path without an area, paths that touch. `em`: the units per em. Contours that are not closed are left
/// out, and there is nothing to compare when the nodes are not the same. When `work` runs out it is left at 0, and the
/// list says nothing.
pub fn flaws(before: &[Contour], after: &[Contour], em: f64, work: &mut usize) -> Result<Vec<Flaw>, PathOpError> {
    flaws_but(before, after, em, false, work)
}

/// [`flaws`]; with `crossings_stay` a place where strokes of `before` cross is none in `after` either, whatever the area of
/// the loop there. That loop may go round a counter and through ink, and then its area says little.
pub(crate) fn flaws_but(before: &[Contour], after: &[Contour], em: f64, crossings_stay: bool, work: &mut usize) -> Result<Vec<Flaw>, PathOpError> {
    if !alike(before, after) {
        return Ok(Vec::new());
    }
    let (old, new) = (rings(before)?, rings(after)?);
    let (old, new) = (tracks(&old), tracks(&new));
    let mut out = Vec::new();
    let (Some((had, met)), Some((has, mut crossed))) = (crossings(&old, work), crossings(&new, work)) else { return Ok(out) };
    crossed.extend(strayed(&old, &new, work));
    let least = (LOOP * em).powi(2);
    for (c, pair) in old.iter().zip(&new).enumerate() {
        let (Some(a), Some(b)) = pair else { continue };
        let nodes = || a.ring.nodes.iter().zip(&b.ring.nodes).map(|(a, b)| (a.node.point, b.node.point));
        let far = nodes().map(|(a, b)| a.distance(b)).fold(0.0, f64::max) * 3.0 + 0.02 * em;
        let n = a.ring.len();
        let same = |is: &Loop, was: &Loop| is.area <= 2.0 * was.area + least || crossings_stay && is.goes_on(was, n);
        let known = |is: &Loop| had.iter().any(|was| was.ring == c && was.at.distance(is.at) <= far && same(is, was));
        if has.iter().any(|is| is.ring == c && is.area > least && !known(is)) {
            out.push(Flaw::Crosses(c));
        }
        let (was, is) = (a.area(), b.area());
        if was.abs() >= NO_AREA && (was * is <= 0.0 || is.abs() < CLOSED * was.abs()) {
            out.push(Flaw::Closed(c));
        }
        let turned = |j: usize| {
            let ((a0, a1), (b0, b1)) = (a.ends(j), b.ends(j));
            a0.distance(a1) >= 1.0 && (a1 - a0).dot(b1 - b0) < 0.0
        };
        if (0..a.ring.len()).any(turned) {
            out.push(Flaw::Turned(c));
        }
    }
    for (a, b) in crossed.difference(&met).copied() {
        if let (Some(Some(x)), Some(Some(y))) = (old.get(a), old.get(b))
            && !touch(x, y, work)
        {
            out.push(Flaw::Touch(a, b));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contour::contours_from_bez;
    use glyphcraft_geom::BezPath;

    #[test]
    fn a_notch_is_a_corner_at_a_stem_or_between_two_straight_strokes() {
        // The shape, whether its ink lies left of the path, and its notches.
        #[allow(clippy::type_complexity)]
        let table: [(&str, &str, bool, &[(f64, f64)]); 5] = [
            (
                "n with a foot and a round arch",
                "M50 0 L110 0 L110 8 L100 10 L100 380 C100 440 130 460 170 460 C230 460 250 430 250 380 L250 0 L300 0 L300 390 C300 470 260 510 200 510 C160 510 120 490 100 440 L100 500 L50 500 Z",
                true,
                &[(100.0, 440.0)],
            ),
            ("two arches", "M0 0 L300 0 L300 100 C300 200 200 200 150 100 C100 200 0 200 0 100 Z", true, &[]),
            (
                "the opening of an e",
                "M310 250 L100 250 C120 150 160 60 300 70 L300 20 C120 -20 30 100 30 250 C30 400 90 480 170 480 C260 480 310 400 310 250 Z",
                false,
                &[],
            ),
            ("z", "M0 0 L300 0 L300 50 L80 50 L290 450 L290 500 L10 500 L10 450 L210 450 L0 50 Z", true, &[(80.0, 50.0), (210.0, 450.0)]),
            ("the counter of an A", "M0 0 L50 200 L100 0 Z", true, &[]),
        ];
        for (name, svg, ink_left, notches) in table {
            let contours = contours_from_bez(&BezPath::from_svg(svg).unwrap());
            let ring = Ring::from_contour(&contours[0]).unwrap();
            let track = Track::new(&ring);
            let outward = if ink_left { 1.0 } else { -1.0 };
            let mut found: Vec<(f64, f64)> =
                (0..ring.len()).filter(|j| track.notch(*j, outward)).map(|j| track.node(j)).map(|p| (p.x, p.y)).collect();
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(found, notches, "{name}");
        }
    }
}
