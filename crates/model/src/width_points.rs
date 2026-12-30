//! Width points: stroke widths at places between the nodes of a path (`1.4.2`, `20.2.3`), beside
//! the nodes' own widths ([`crate::node_width`]).
//!
//! The on-curve node that ends a segment holds the segment's points under
//! [`crate::fc_keys::WIDTH_POINTS`] in its user data. A point stands at a parameter of the segment,
//! so it goes along when a node or a handle moves, and has a width on each side as a node has.
//! Each point also has an angle and a rate before and after it ([`Pen`]). How the width changes
//! from one stated place to the next is in [`runs`]. A segment of several quadratic curves is one
//! segment, each curve an equal share of the parameter.
//!
//! Masters interpolate when a segment has the same number of points in each. One without any there
//! is as good: [`matched`] gives it points that change nothing.

use std::iter::once;

use glyphcraft_geom::width_law::{Span, Station};
use glyphcraft_geom::{Point, Segment, Vec2};
use glyphcraft_plist::{Array, Dict, Number, Value};

use crate::fc_keys::WIDTH_POINTS;
use crate::node_width::{self, Pen, path_stroke, resolved, valid_side};
use crate::{Node, Path};

/// Most width points on one segment.
pub const MAX_WIDTH_POINTS: usize = 16;
/// Least distance of two points of a segment, and of a point from the nodes, as a share of the
/// segment's parameter.
pub const MIN_GAP: f64 = 0.001;
/// What is stored closer together than this is one place. A point that is farther from the next one than this and closer than
/// [`MIN_GAP`], as rounding in a file can leave it, is read at that distance.
const LEAST_GAP: f64 = MIN_GAP / 2.0;
/// How far below [`MIN_GAP`] a distance counts as that, for what arithmetic leaves of it.
const SLACK: f64 = 1e-8;
/// Half the parameter step the direction at a point is measured over.
const DIRECTION_STEP: f64 = 1e-4;

/// `[left, right]`: the distances from the path to the stroke's edges, looking along the path.
pub type Sides = [f64; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidthPoint {
    /// Where on the segment, from 0 at its start to 1 at its end.
    pub at: f64,
    pub sides: Sides,
    pub pen: Pen,
}

impl WidthPoint {
    pub fn new(at: f64, sides: Sides) -> Self {
        Self { at, sides, pen: Pen::default() }
    }
}

/// Whether anything is stored as the node's width points.
pub fn stated(node: &Node) -> bool {
    node.info.user_data.get(WIDTH_POINTS).is_some()
}

fn read(value: &Value) -> Option<WidthPoint> {
    let dict = value.as_dict()?;
    let number = |key: &str| dict.get(key)?.as_num().map(|n| n.as_f64());
    let (at, left, right) = (number("at")?, number("left")?, number("right")?);
    let inside = (LEAST_GAP..=1.0 - LEAST_GAP).contains(&at);
    (inside && valid_side(left) && valid_side(right)).then_some(WidthPoint { at, sides: [left, right], pen: node_width::pen_of(dict) })
}

/// The width points on the segment that `node` ends, in its direction. What is stored and is no
/// usable point, stands on another one or is one too many is left out. [`set`] takes every list this gives.
pub fn get(node: &Node) -> Vec<WidthPoint> {
    let Some(list) = node.info.user_data.get(WIDTH_POINTS).and_then(Value::as_array) else { return Vec::new() };
    let mut out: Vec<WidthPoint> = list.items.iter().filter_map(read).take(MAX_WIDTH_POINTS).collect();
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out.dedup_by(|next, kept| next.at - kept.at < LEAST_GAP);
    if !apart(&out) {
        keep_order(&mut out);
    }
    out
}

/// Whether `points` are in order, [`MIN_GAP`] from each other and from the nodes.
fn apart(points: &[WidthPoint]) -> bool {
    let places = once(0.0).chain(points.iter().map(|p| p.at)).chain(once(1.0));
    let next = places.clone().skip(1);
    places.zip(next).all(|(a, b)| b - a >= MIN_GAP - SLACK)
}

/// Stores `points` on the node that ends their segment; none removes what is stored. Points that
/// are too many, out of order, too close or too wide are refused and change nothing.
pub fn set(node: &mut Node, points: &[WidthPoint]) -> Result<(), String> {
    if points.is_empty() {
        if stated(node) {
            node.info.user_data.0.retain(|key, _| key != WIDTH_POINTS);
            node.info.tidy();
        }
        return Ok(());
    }
    if points.len() > MAX_WIDTH_POINTS {
        return Err(format!("a segment has at most {MAX_WIDTH_POINTS} width points"));
    }
    if !apart(points) {
        return Err(format!("width points must be in order, at least {MIN_GAP} of the segment apart and away from its nodes"));
    }
    if let Some(p) = points.iter().find(|p| !p.sides.iter().all(|w| valid_side(*w))) {
        return Err(format!("a width point's widths must be from 0 to {} units, got {:?}", node_width::MAX_NODE_WIDTH, p.sides));
    }
    let num = |v: f64| Number::float(v).map(Value::Number).ok_or_else(|| format!("{v} is not a finite number"));
    let mut items = Vec::with_capacity(points.len());
    for p in points {
        let [left, right] = p.sides;
        let mut dict = Dict::new();
        dict.insert("at", num(p.at)?);
        dict.insert("left", num(left)?);
        dict.insert("right", num(right)?);
        node_width::pen_into(&mut dict, p.pen)?;
        items.push(Value::Dict(dict));
    }
    node.info.user_data.0.insert(WIDTH_POINTS, Value::Array(Array { items, ..Array::default() }));
    Ok(())
}

/// Changes the widths of the points on the segment that `node` ends. Widths [`valid_side`] refuses
/// are not stored.
pub fn change_sides(node: &mut Node, mut change: impl FnMut(Sides) -> Sides) {
    let old = get(node);
    let new: Vec<WidthPoint> = old.iter().map(|p| WidthPoint { sides: change(p.sides), ..*p }).collect();
    if new != old {
        let _ = set(node, &new);
    }
}

/// Changes the angle of the points on the segment that `node` ends.
pub fn change_angles(node: &mut Node, mut change: impl FnMut(f64) -> f64) {
    let old = get(node);
    let new: Vec<WidthPoint> = old.iter().map(|p| WidthPoint { pen: Pen { angle: change(p.pen.angle), ..p.pen }, ..*p }).collect();
    if new != old {
        let _ = set(node, &new);
    }
}

/// The points of a segment for the opposite direction. Left and right stay as they are, as the
/// widths of nodes do ([`Path::reverse`]).
pub fn turned(points: &[WidthPoint]) -> Vec<WidthPoint> {
    // Rounded, so that turning twice gives the points back.
    let turn = |p: &WidthPoint| {
        let [before, after] = p.pen.rates;
        WidthPoint { at: ((1.0 - p.at) * 1e9).round() / 1e9, pen: Pen { rates: [after, before], ..p.pen }, ..*p }
    };
    let mut out: Vec<WidthPoint> = points.iter().rev().map(turn).collect();
    if !apart(&out) {
        keep_order(&mut out);
    }
    out
}

/// Puts points whose places were calculated, and may have passed each other or a node, back in
/// order, as near to those places as they may stand.
pub fn keep_order(points: &mut [WidthPoint]) {
    let mut least = MIN_GAP;
    for p in points.iter_mut() {
        p.at = if p.at.is_finite() { p.at.max(least) } else { least };
        least = p.at + MIN_GAP;
    }
    let mut most = 1.0 - MIN_GAP;
    for p in points.iter_mut().rev() {
        p.at = p.at.min(most);
        most = p.at - MIN_GAP;
    }
}

/// One segment of a stroked path with its widths.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The on-curve nodes the segment starts and ends at.
    pub start: usize,
    pub end: usize,
    /// The widths the stroke is drawn with at them.
    pub ends: [Sides; 2],
    pub points: Vec<WidthPoint>,
    /// The segment from one width point to the next, each with how the stroke changes over it.
    pub spans: Vec<([f64; 2], Span)>,
}

impl Run {
    /// How the stroke changes from `a` to `b` of the segment, which no width point lies between.
    pub fn span(&self, a: f64, b: f64) -> Option<Span> {
        let middle = (a + b) / 2.0;
        let ([from, to], span) = self.spans.iter().find(|(range, _)| middle <= range[1]).or_else(|| self.spans.last())?;
        let whole = to - from;
        let local = |t: f64| if whole > 0.0 { (t - from) / whole } else { 0.0 };
        Some(span.part(local(a), local(b)))
    }

    /// What the stroke has at `at`, from 0 to 1.
    pub fn station(&self, at: f64) -> Station {
        self.span(at, at).map_or_else(|| Station { sides: self.ends[1], angle: 0.0 }, |span| span.at(0.0))
    }

    pub fn sides_at(&self, at: f64) -> Sides {
        self.station(at).sides
    }

    /// A width point at `at` with what the stroke has there.
    pub fn unchanging(&self, at: f64) -> WidthPoint {
        let station = self.station(at);
        WidthPoint { at, sides: station.sides, pen: Pen { angle: station.angle, ..Pen::default() } }
    }
}

/// A place where the stroke's width is stated, `way` along the path.
#[derive(Clone, Copy)]
struct Stated {
    way: f64,
    station: Station,
    rates: [f64; 2],
}

/// The length of `segment`, near enough to share the way between two stated places.
fn length(segment: &Segment) -> f64 {
    let points: Vec<Point> = (0..=8).filter_map(|i| segment.eval(f64::from(i) / 8.0)).collect();
    let sum: f64 = points.iter().zip(points.iter().skip(1)).map(|(a, b)| a.distance(*b)).sum();
    if sum.is_finite() { sum } else { 0.0 }
}

/// The segments of `path` with the widths of its stroke, from the start node on; a path without a
/// stroke has the width 0 everywhere and no width points.
///
/// The width is stated at the width points, at the nodes with values of their own and at the ends
/// of an open path. From one such place to the next it changes smoothly, over the nodes between;
/// round a closed path also over its start.
pub fn runs(path: &Path) -> Vec<Run> {
    let stroke = path_stroke(path);
    let base = |i: usize| match (stroke, path.nodes.get(i)) {
        (Some((width, position)), Some(node)) => {
            Station { sides: resolved(node, width, position), angle: node_width::pen(node).unwrap_or_default().angle }
        }
        _ => Station::default(),
    };
    let on: Vec<usize> = path.indices_from_start().filter(|&i| path.nodes.get(i).is_some_and(Node::on_curve)).collect();
    let before = on.last().copied().filter(|_| path.closed);
    let starts = once(before).chain(on.iter().copied().map(Some));
    let segments: Vec<(usize, usize, Vec<WidthPoint>, f64)> = starts
        .zip(&on)
        .filter_map(|(start, &end)| {
            let start = start?;
            let points = path.nodes.get(end).filter(|_| stroke.is_some()).map(get).unwrap_or_default();
            let long = path.segment_ending_at(end).map_or(0.0, |s| length(&s)).max(1e-6);
            Some((start, end, points, long))
        })
        .collect();
    let own = |i: usize| stroke.is_some() && path.nodes.get(i).is_some_and(|n| node_width::get(n).is_some() || node_width::pen(n).is_some());
    let at_node = |i: usize, way: f64| Stated { way, station: base(i), rates: path.nodes.get(i).and_then(node_width::pen).unwrap_or_default().rates };

    let mut stated: Vec<Stated> = Vec::new();
    let mut way = 0.0;
    for (start, end, points, long) in &segments {
        if !path.closed && stated.is_empty() {
            stated.push(at_node(*start, 0.0));
        }
        stated.extend(points.iter().map(|p| Stated {
            way: way + p.at * long,
            station: Station { sides: p.sides, angle: p.pen.angle },
            rates: p.pen.rates,
        }));
        way += long;
        if own(*end) || (!path.closed && Some(*end) == on.last().copied()) {
            stated.push(at_node(*end, way));
        }
    }
    let total = way;
    // Round a closed path the first place follows the last one.
    if path.closed
        && let (Some(&first), Some(&last)) = (stated.first(), stated.last())
    {
        stated.insert(0, Stated { way: last.way - total, ..last });
        stated.push(Stated { way: first.way + total, ..first });
    }

    let span = |from: f64, to: f64, start: usize| {
        let middle = (from + to) / 2.0;
        let next = stated.partition_point(|s| s.way < middle);
        match (next.checked_sub(1).and_then(|i| stated.get(i)), stated.get(next)) {
            (Some(a), Some(b)) => {
                let gap = b.way - a.way;
                let u = |w: f64| if gap > 0.0 { ((w - a.way) / gap).clamp(0.0, 1.0) } else { 1.0 };
                Span { from: a.station, to: b.station, rates: [a.rates[1], b.rates[0]], u: [u(from), u(to)] }
            }
            _ => {
                let only = base(start);
                Span { from: only, to: only, rates: [1.0; 2], u: [0.0, 1.0] }
            }
        }
    };
    let mut way = 0.0;
    let mut out = Vec::with_capacity(segments.len());
    for (start, end, points, long) in segments {
        let cuts: Vec<f64> = once(0.0).chain(points.iter().map(|p| p.at)).chain(once(1.0)).collect();
        let spans: Vec<([f64; 2], Span)> =
            cuts.iter().zip(cuts.iter().skip(1)).map(|(&a, &b)| ([a, b], span(way + a * long, way + b * long, start))).collect();
        let ends = [
            spans.first().map_or_else(|| base(start).sides, |s| s.1.at(0.0).sides),
            spans.last().map_or_else(|| base(end).sides, |s| s.1.at(1.0).sides),
        ];
        out.push(Run { start, end, ends, points, spans });
        way += long;
    }
    out
}

/// The segments of `path` from the start node on, each by the node that ends it, with its length.
fn lengths(path: &Path) -> Vec<(usize, f64)> {
    runs(path).iter().map(|run| (run.end, path.segment_ending_at(run.end).map_or(0.0, |s| length(&s)))).collect()
}

/// How far along the whole path the place `at` of the segment that ends at node `end` is, from 0 to 1.
pub fn along(path: &Path, end: usize, at: f64) -> Option<f64> {
    let list = lengths(path);
    let total: f64 = list.iter().map(|s| s.1).sum();
    let here = list.iter().position(|s| s.0 == end)?;
    let before: f64 = list.iter().take(here).map(|s| s.1).sum();
    let long = list.get(here)?.1;
    (total > 0.0).then(|| ((before + at * long) / total).clamp(0.0, 1.0))
}

/// The segment, by the node that ends it, and the place there that is `share` of the way along the whole path.
pub fn on_path(path: &Path, share: f64) -> Option<(usize, f64)> {
    let list = lengths(path);
    let total: f64 = list.iter().map(|s| s.1).sum();
    let mut way = share.clamp(0.0, 1.0) * total;
    let last = list.iter().rposition(|s| s.1 > 0.0)?;
    for (i, &(end, long)) in list.iter().enumerate() {
        if long > 0.0 && (way <= long || i == last) {
            return Some((end, (way / long).clamp(0.0, 1.0)));
        }
        way -= long;
    }
    None
}

/// A segment whose width points do not correspond: the node that ends it in the first path, and
/// the number of points in each path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unmatched {
    pub end: usize,
    pub counts: Vec<usize>,
}

/// `paths`, one path of each master, with as many width points on a segment in each: one without
/// any there gets them where the others have them, as wide as its stroke is there, which changes no
/// drawing. `None` when that is so already, or the paths do not have the same segments.
pub fn matched(paths: &[&Path]) -> Result<Option<Vec<Path>>, Unmatched> {
    if !paths.iter().any(|p| p.nodes.iter().any(stated)) {
        return Ok(None);
    }
    let runs: Vec<Vec<Run>> = paths.iter().map(|p| runs(p)).collect();
    let count = runs.first().map_or(0, Vec::len);
    if runs.iter().any(|r| r.len() != count) {
        return Ok(None);
    }
    let mut out: Option<Vec<Path>> = None;
    for k in 0..count {
        let here: Vec<&Run> = runs.iter().filter_map(|r| r.get(k)).collect();
        let Some(lead) = here.iter().find(|r| !r.points.is_empty()) else { continue };
        if here.iter().any(|r| !r.points.is_empty() && r.points.len() != lead.points.len()) {
            let end = here.first().map_or(0, |r| r.end);
            return Err(Unmatched { end, counts: here.iter().map(|r| r.points.len()).collect() });
        }
        for (i, run) in here.iter().enumerate().filter(|(_, r)| r.points.is_empty()) {
            let points: Vec<WidthPoint> = lead.points.iter().map(|p| run.unchanging(p.at)).collect();
            let list = out.get_or_insert_with(|| paths.iter().map(|p| Path::clone(p)).collect());
            if let Some(node) = list.get_mut(i).and_then(|p| p.nodes.get_mut(run.end)) {
                // Points of another path at widths between valid ones are always taken.
                let _ = set(node, &points);
            }
        }
    }
    Ok(out)
}

/// `paths`, one path of each master, with as many width points on a segment in each that has some there: one with fewer than
/// another gets more, as wide as its stroke is there, which changes no drawing. For masters whose points an edit spread
/// differently over the segments it made; [`matched`] does the rest. `None` when nothing changes, also where the paths do not
/// have the same segments. A segment without room for more points keeps what it has.
pub fn evened(paths: &[&Path]) -> Option<Vec<Path>> {
    if !paths.iter().any(|p| p.nodes.iter().any(stated)) {
        return None;
    }
    let runs: Vec<Vec<Run>> = paths.iter().map(|p| runs(p)).collect();
    let count = runs.first().map_or(0, Vec::len);
    if runs.iter().any(|r| r.len() != count) {
        return None;
    }
    let mut out: Option<Vec<Path>> = None;
    for k in 0..count {
        let here: Vec<&Run> = runs.iter().filter_map(|r| r.get(k)).collect();
        let Some(lead) = here.iter().map(|r| &r.points).reduce(|a, b| if b.len() > a.len() { b } else { a }) else { continue };
        for (i, run) in here.iter().enumerate().filter(|(_, r)| !r.points.is_empty() && r.points.len() < lead.len()) {
            let Some(points) = filled(run, lead) else { continue };
            let list = out.get_or_insert_with(|| paths.iter().map(|p| Path::clone(p)).collect());
            if let Some(node) = list.get_mut(i).and_then(|p| p.nodes.get_mut(run.end)) {
                // Apart, as many as another path has, and at widths between valid ones: always taken.
                let _ = set(node, &points);
            }
        }
    }
    out
}

/// The points of `run` and more that change nothing, as many as `lead` has: each point goes with one of `lead`, and the others of
/// `lead` get one at their place, or spread evenly where that is too near to a point there is. `None` without room.
fn filled(run: &Run, lead: &[WidthPoint]) -> Option<Vec<WidthPoint>> {
    let mut own = run.points.iter().zip(partners(&run.points, lead)).peekable();
    let mut out: Vec<WidthPoint> = Vec::with_capacity(lead.len());
    let mut rest = lead.iter().enumerate().peekable();
    while rest.peek().is_some() {
        let mut more: Vec<f64> = Vec::new();
        while let Some((_, point)) = rest.next_if(|(j, _)| own.peek().is_none_or(|(_, with)| j < with)) {
            more.push(point.at);
        }
        let from = out.last().map_or(0.0, |p| p.at);
        let to = own.peek().map_or(1.0, |(p, _)| p.at);
        let steps = once(from).chain(more.iter().copied()).chain(once(to));
        if !more.is_empty() && !steps.clone().zip(steps.skip(1)).all(|(a, b)| b - a >= MIN_GAP) {
            let step = (to - from) / (more.len() + 1) as f64;
            if step < MIN_GAP {
                return None;
            }
            for (i, at) in more.iter_mut().enumerate() {
                *at = from + step * (i + 1) as f64;
            }
        }
        out.extend(more.into_iter().map(|at| run.unchanging(at)));
        if let Some((point, _)) = own.next() {
            out.push(*point);
            rest.next();
        }
    }
    Some(out)
}

/// Which of `lead` each of `own`, which are no more, goes with, in order: those at the least distance in all.
fn partners(own: &[WidthPoint], lead: &[WidthPoint]) -> Vec<usize> {
    type Way = (f64, Vec<usize>);
    // The best way for the points so far, by the one of `lead` that the last of them goes with.
    let mut ways: Vec<Option<Way>> = Vec::new();
    for (k, point) in own.iter().enumerate() {
        let mut before: Option<Way> = (k == 0).then(|| (0.0, Vec::new()));
        let mut next = Vec::with_capacity(lead.len());
        for (j, other) in lead.iter().enumerate() {
            next.push(before.as_ref().map(|(far, list)| (far + (point.at - other.at).abs(), list.iter().copied().chain([j]).collect())));
            if let Some(Some(way)) = ways.get(j)
                && before.as_ref().is_none_or(|best| way.0 < best.0)
            {
                before = Some(way.clone());
            }
        }
        ways = next;
    }
    ways.into_iter().flatten().min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, list)| list).unwrap_or_default()
}

/// The point of `segment` at `at` and the unit vector to the left of the path there; `None` where
/// the segment has no direction.
pub fn place(segment: &Segment, at: f64) -> Option<(Point, Vec2)> {
    let point = segment.eval(at)?;
    let along = segment.eval(at + DIRECTION_STEP)? - segment.eval(at - DIRECTION_STEP)?;
    let length = along.hypot();
    (length > 0.0 && length.is_finite()).then(|| (point, Vec2::new(-along.y, along.x) / length))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Dimension, NodeKind};

    fn point(at: f64, left: f64, right: f64) -> WidthPoint {
        WidthPoint::new(at, [left, right])
    }

    /// An open path of two lines with a centred stroke of 20.
    fn path() -> Path {
        let node = |x, y| Node::new(x, y, NodeKind::Line);
        let mut path = Path::new(false, vec![node(0.0, 0.0), node(100.0, 0.0), node(100.0, 50.0)]);
        path.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        path
    }

    #[test]
    fn unusable_stored_points_are_left_out() {
        let mut node = Node::new(0.0, 0.0, NodeKind::Line);
        assert!(set(&mut node, &[point(0.5, 1.0, 1.0), point(0.2, 1.0, 1.0)]).is_err());
        assert!(set(&mut node, &[point(1.0, 1.0, 1.0)]).is_err());
        assert!(set(&mut node, &[point(f64::NAN, 1.0, 1.0)]).is_err());
        assert!(set(&mut node, &[point(0.5, 1.0, f64::INFINITY)]).is_err());
        assert_eq!(node, Node::new(0.0, 0.0, NodeKind::Line));

        let stored = |at: f64, left: f64| {
            let mut dict = Dict::new();
            for (key, v) in [("at", at), ("left", left), ("right", 3.0)] {
                dict.insert(key, Value::Number(Number::float(v).unwrap()));
            }
            Value::Dict(dict)
        };
        let items = vec![stored(0.8, 1.0), stored(1.5, 1.0), stored(0.3, -1.0), stored(0.4, 2.0), stored(0.4, 9.0), Value::Dict(Dict::new())];
        node.info.user_data.0.insert(WIDTH_POINTS, Value::Array(Array { items, ..Array::default() }));
        assert_eq!(get(&node), [point(0.4, 2.0, 3.0), point(0.8, 1.0, 3.0)]);
    }

    #[test]
    fn points_go_with_their_segment_when_the_path_turns_round() {
        let mut path = path();
        set(&mut path.nodes[1], &[point(0.25, 5.0, 15.0)]).unwrap();
        let drawn = path.clone();
        path.reverse();
        // The first line is the last segment now.
        assert_eq!(path.nodes.iter().map(|n| get(n).len()).collect::<Vec<_>>(), [0, 0, 1]);
        assert_eq!(get(&path.nodes[2]), [point(0.75, 5.0, 15.0)]);
        path.reverse();
        assert_eq!(path, drawn);

        let mut closed = Path { closed: true, ..path };
        set(&mut closed.nodes[0], &[point(0.1, 1.0, 2.0)]).unwrap();
        let drawn = closed.clone();
        closed.reverse();
        assert_eq!(get(&closed.nodes[1]), [point(0.9, 1.0, 2.0)], "the closing line starts at the start node now");
        closed.reverse();
        assert_eq!(closed, drawn);
    }

    #[test]
    fn a_path_without_points_gets_some_that_change_nothing() {
        let (mut thin, mut bold) = (path(), path());
        node_width::set(&mut thin.nodes[1], Some([30.0, 10.0])).unwrap();
        set(&mut bold.nodes[1], &[point(0.5, 40.0, 40.0)]).unwrap();
        let out = matched(&[&thin, &bold]).unwrap().unwrap();
        // Half way from the start, which has the stroke's 10 on each side, to the node's own widths.
        let near = |got: &[WidthPoint], want: &[WidthPoint]| {
            assert_eq!(got.len(), want.len(), "{got:?}");
            for (a, b) in got.iter().zip(want) {
                assert!(a.at == b.at && a.sides.iter().zip(b.sides).all(|(a, b)| (a - b).abs() < 1e-6), "{got:?} against {want:?}");
            }
        };
        near(&get(&out[0].nodes[1]), &[point(0.5, 20.0, 10.0)]);
        assert_eq!(out[1], bold);
        set(&mut thin.nodes[1], &[point(0.2, 1.0, 1.0), point(0.4, 1.0, 1.0)]).unwrap();
        assert_eq!(matched(&[&thin, &bold]), Err(Unmatched { end: 1, counts: vec![2, 1] }));
    }

    /// Every list that is read can be stored again, so no change of its widths is lost.
    #[test]
    fn what_is_read_is_taken_back() {
        let raw = |list: &[f64]| {
            let mut node = Node::new(0.0, 0.0, NodeKind::Line);
            let items = list
                .iter()
                .map(|&at| {
                    let mut dict = Dict::new();
                    for (key, v) in [("at", at), ("left", 10.0), ("right", 20.0)] {
                        dict.insert(key, Value::Number(Number::float(v).unwrap()));
                    }
                    Value::Dict(dict)
                })
                .collect();
            node.info.user_data.0.insert(WIDTH_POINTS, Value::Array(Array { items, ..Array::default() }));
            node
        };
        let lists: [&[f64]; 6] =
            [&[0.0006, 0.5], &[0.5, 0.5006], &[0.4, 0.4007, 0.4014, 0.4021], &[0.9988, 0.9994], &[0.25, 0.251], &[0.0004, 0.3, 0.3002]];
        for list in lists {
            let mut node = raw(list);
            let read = get(&node);
            assert!(!read.is_empty(), "{list:?}");
            assert!(set(&mut node.clone(), &read).is_ok(), "{list:?}: {read:?}");
            assert!(set(&mut node.clone(), &turned(&read)).is_ok(), "{list:?}: {read:?}");
            change_sides(&mut node, |[left, right]| [left * 2.0, right * 2.0]);
            let wider: Vec<WidthPoint> = read.iter().map(|p| WidthPoint { sides: [20.0, 40.0], ..*p }).collect();
            assert_eq!(get(&node), wider, "{list:?}");
        }
    }

    #[test]
    fn a_segment_with_fewer_points_gets_more_that_change_nothing() {
        let with = |list: &[WidthPoint]| {
            let mut path = path();
            set(&mut path.nodes[1], list).unwrap();
            path
        };
        let one = with(&[point(0.5, 30.0, 30.0)]);
        let two = with(&[point(0.5, 5.0, 5.0), point(0.75, 7.0, 7.0)]);
        let out = evened(&[&one, &two]).unwrap();
        // From the point to the end of the path, whose sides are 10, the width changes over the node between.
        let there = 30.0 - 20.0 * glyphcraft_geom::width_law::eased(0.25, [1.0, 1.0]);
        let got = get(&out[0].nodes[1]);
        assert_eq!(got.iter().map(|p| p.at).collect::<Vec<_>>(), [0.5, 0.75]);
        assert!(got.iter().zip([30.0, there]).all(|(p, want)| p.sides.iter().all(|w| (w - want).abs() < 1e-6)), "{got:?}");
        assert_eq!(out[1], two);
        assert_eq!(evened(&[&out[0], &two]), None);
        assert!(matched(&[&out[0], &two]).is_ok());

        let places = |own: &[f64], lead: &[f64]| -> Vec<f64> {
            let list = |at: &[f64]| at.iter().map(|&at| point(at, 5.0, 5.0)).collect::<Vec<_>>();
            get(&evened(&[&with(&list(own)), &with(&list(lead))]).unwrap()[0].nodes[1]).iter().map(|p| p.at).collect()
        };
        assert_eq!(places(&[0.75], &[0.6, 0.8]), [0.6, 0.75], "it goes with the nearest one");
        assert_eq!(places(&[0.5], &[0.2, 0.4, 0.45]), [0.2, 0.4, 0.5]);
        assert_eq!(places(&[0.1, 0.7], &[0.05, 0.1, 0.4, 0.9]), [0.05, 0.1, 0.4, 0.7]);
        assert_eq!(places(&[0.5], &[0.4995, 0.5006]), [0.5, 0.75], "too near to stand at the place of the other");

        // One without any is left to `matched`.
        assert_eq!(evened(&[&path(), &two]), None);
    }
}
