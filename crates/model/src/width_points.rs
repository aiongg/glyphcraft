//! Width points: stroke widths at places between the nodes of a path (`1.4.2`, `20.2.3`), beside
//! the nodes' own widths ([`crate::node_width`]).
//!
//! The on-curve node that ends a segment holds the segment's points under
//! [`crate::fc_keys::WIDTH_POINTS`] in its user data. A point stands at a parameter of the segment,
//! so it goes along when a node or a handle moves, and has a width on each side as a node has.
//! Along the segment the stroke's widths change evenly with the parameter from the node before it
//! through each point to the node that ends it. A segment of several quadratic curves is one
//! segment, each curve an equal share of the parameter.
//!
//! Masters interpolate when a segment has the same number of points in each. One without any there
//! is as good: [`matched`] gives it points that change nothing.

use std::iter::once;

use glyphcraft_geom::{Point, Segment, Vec2};
use glyphcraft_plist::{Array, Dict, Number, Value};

use crate::fc_keys::WIDTH_POINTS;
use crate::node_width::{self, path_stroke, resolved, valid_side};
use crate::{Node, Path};

/// Most width points on one segment.
pub const MAX_WIDTH_POINTS: usize = 16;
/// Least distance of two points of a segment, and of a point from the nodes, as a share of the
/// segment's parameter.
pub const MIN_GAP: f64 = 0.001;
/// Half the parameter step the direction at a point is measured over.
const DIRECTION_STEP: f64 = 1e-4;

/// `[left, right]`: the distances from the path to the stroke's edges, looking along the path.
pub type Sides = [f64; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidthPoint {
    /// Where on the segment, from 0 at its start to 1 at its end.
    pub at: f64,
    pub sides: Sides,
}

/// Whether anything is stored as the node's width points.
pub fn stated(node: &Node) -> bool {
    node.info.user_data.get(WIDTH_POINTS).is_some()
}

fn read(value: &Value) -> Option<WidthPoint> {
    let dict = value.as_dict()?;
    let number = |key: &str| dict.get(key)?.as_num().map(|n| n.as_f64());
    let (at, left, right) = (number("at")?, number("left")?, number("right")?);
    let inside = (MIN_GAP / 2.0..=1.0 - MIN_GAP / 2.0).contains(&at);
    (inside && valid_side(left) && valid_side(right)).then_some(WidthPoint { at, sides: [left, right] })
}

/// The width points on the segment that `node` ends, in its direction. What is stored and is no
/// usable point, stands on another one or is one too many is left out.
pub fn get(node: &Node) -> Vec<WidthPoint> {
    let Some(list) = node.info.user_data.get(WIDTH_POINTS).and_then(Value::as_array) else { return Vec::new() };
    let mut out: Vec<WidthPoint> = list.items.iter().filter_map(read).take(MAX_WIDTH_POINTS).collect();
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out.dedup_by(|next, kept| next.at - kept.at < MIN_GAP / 2.0);
    out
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
    let places = once(0.0).chain(points.iter().map(|p| p.at)).chain(once(1.0));
    let next = places.clone().skip(1);
    if !places.zip(next).all(|(a, b)| b - a >= MIN_GAP - 1e-8) {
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

/// The points of a segment for the opposite direction. Left and right stay as they are, as the
/// widths of nodes do ([`Path::reverse`]).
pub fn turned(points: &[WidthPoint]) -> Vec<WidthPoint> {
    // Rounded, so that turning twice gives the points back.
    points.iter().rev().map(|p| WidthPoint { at: ((1.0 - p.at) * 1e9).round() / 1e9, ..*p }).collect()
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
    /// The widths the stroke has at them.
    pub ends: [Sides; 2],
    pub points: Vec<WidthPoint>,
}

impl Run {
    /// The widths at `at`, from 0 to 1.
    pub fn sides_at(&self, at: f64) -> Sides {
        let [start, end] = self.ends;
        let mut from = (0.0, start);
        for to in self.points.iter().map(|p| (p.at, p.sides)).chain(once((1.0, end))) {
            if at <= to.0 {
                let share = if to.0 > from.0 { ((at - from.0) / (to.0 - from.0)).clamp(0.0, 1.0) } else { 1.0 };
                let mix = |a: f64, b: f64| a + (b - a) * share;
                let ([l0, r0], [l1, r1]) = (from.1, to.1);
                return [mix(l0, l1), mix(r0, r1)];
            }
            from = to;
        }
        end
    }
}

/// The segments of `path` with the widths of its stroke, from the start node on; a path without a
/// stroke has the width 0 everywhere and no width points.
pub fn runs(path: &Path) -> Vec<Run> {
    let stroke = path_stroke(path);
    let sides = |i: usize| match (stroke, path.nodes.get(i)) {
        (Some((width, position)), Some(node)) => resolved(node, width, position),
        _ => [0.0; 2],
    };
    let on: Vec<usize> = path.indices_from_start().filter(|&i| path.nodes.get(i).is_some_and(Node::on_curve)).collect();
    let before = on.last().copied().filter(|_| path.closed);
    let starts = once(before).chain(on.iter().copied().map(Some));
    let run = |(start, &end): (Option<usize>, &usize)| {
        let start = start?;
        let points = path.nodes.get(end).filter(|_| stroke.is_some()).map(get).unwrap_or_default();
        Some(Run { start, end, ends: [sides(start), sides(end)], points })
    };
    starts.zip(&on).filter_map(run).collect()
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
            let points: Vec<WidthPoint> = lead.points.iter().map(|p| WidthPoint { at: p.at, sides: run.sides_at(p.at) }).collect();
            let list = out.get_or_insert_with(|| paths.iter().map(|p| Path::clone(p)).collect());
            if let Some(node) = list.get_mut(i).and_then(|p| p.nodes.get_mut(run.end)) {
                // Points of another path at widths between valid ones are always taken.
                let _ = set(node, &points);
            }
        }
    }
    Ok(out)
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
        WidthPoint { at, sides: [left, right] }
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
        assert_eq!(get(&out[0].nodes[1]), [point(0.5, 20.0, 10.0)]);
        assert_eq!(out[1], bold);
        set(&mut thin.nodes[1], &[point(0.2, 1.0, 1.0), point(0.4, 1.0, 1.0)]).unwrap();
        assert_eq!(matched(&[&thin, &bold]), Err(Unmatched { end: 1, counts: vec![2, 1] }));
    }
}
