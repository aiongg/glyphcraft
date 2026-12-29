//! Width points between the nodes of a stroke (`1.4.2`, `20.2.3`): the commands that add, change and
//! remove them, and the query a window draws them from. They live on the node that ends their segment
//! ([`glyphcraft_model::width_points`]) and the stroke outline reads them
//! (`glyphcraft_compile::thickness`). The widths at the nodes are `path.setNodeWidths`'s.
//!
//! With `matchLayers` a point is added, moved along and removed on the matching layers too, so that
//! masters keep as many on a segment. Widths belong to one weight and are set on one layer.

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_geom::Vec2;
use glyphcraft_model::node_width::{MAX_NODE_WIDTH, Pen, valid_angle, valid_rate, valid_side};
use glyphcraft_model::width_points::{self, MIN_GAP, Run, WidthPoint};
use glyphcraft_model::{LayerPartsMut, Path, Shape};
use serde_json::{Value, json};

use super::node::matching::{Plan, path_at};
use super::node::{point_param, with_matched};
use super::stroke::stroke_style;
use super::*;
use crate::params::{MAX_TARGETS, Params, TargetKind, Targets};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.addPenPoint",
            "Add Width Point",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", segment: [shape, node] (the node that ends it, in a stroked path), t?: number between 0 and 1 (default 0.5), near?: [x, y] (the segment's point nearest to it), left?: units, right?: units, angle?: degrees, rateBefore?: number, rateAfter?: number, matchLayers?: bool} gives the stroke its own widths at a place between two nodes: `left` and `right` are the distances from the path to the stroke's left and right edges, looking along the path direction, from 0 to 10000 units. A side not given keeps the width the stroke has there. `angle` (-180 to 180, counter-clockwise) turns the line across the path, the two sides lying along it; `rateBefore` and `rateAfter` (-1 to 2) say how the stroke changes on each side: 1 smoothly, -1 keeping the other value and jumping next to the point, more than 1 as 1. From one place with values of its own to the next the stroke changes smoothly. A segment has at most 16 width points, each a little apart from the others and the nodes; `index` counts them along the path from 0. `matchLayers: true` adds one at the same place, as wide as the stroke is there, on every other master, intermediate and alternate layer of the glyph with the same shapes and node types; a master or intermediate layer that differs is left alone and listed in `skipped`, and one with another number of width points on the segment refuses the edit → {widthPoint: [shape, node, index], t, widths: [left, right], matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            add
        )
        .targets(&[TargetKind::Layer, TargetKind::Segments])
        .context(&["canvas.segment"]),
        cmd!(
            "path.setPenPoint",
            "Set Width Point",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", widthPoint: [shape, node, index] (as path.penPoints lists it), t?: number between 0 and 1, near?: [x, y] (the segment's point nearest to it), along?: number between 0 and 1, left?: units, right?: units, angle?: degrees, rateBefore?: number, rateAfter?: number, matchLayers?: bool} moves a width point along its segment, as far as the points beside it, or with `along` to that share of the whole path's length, on whichever segment that is, and sets the distances from the path to the stroke's left and right edges there, from 0 to 10000 units, its angle and its rates. What is not given stays. `matchLayers: true` moves the point on every other master, intermediate and alternate layer of the glyph with the same shapes and node types too, as far between its neighbours there; the widths are set on the one layer only → {widthPoint: [shape, node, index], t, widths: [left, right], matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            set
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "path.removePenPoints",
            "Remove Width Points",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", widthPoints: [[shape, node, index]] (as path.penPoints lists them), matchLayers?: bool} removes width points; the ones left on a segment are counted anew. `matchLayers: true` removes the same ones on every other master, intermediate and alternate layer of the glyph with the same shapes and node types; a master or intermediate layer that differs is left alone and listed in `skipped`, and one with another number of width points on a segment refuses the edit → {removed: count, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            remove
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            query "path.penPoints",
            "Width Points",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", shapes?: [index] (default: every stroked path)} the width points between the nodes of strokes → {glyph, layer, widthPoints: [{widthPoint: [shape, node, index], t, along, angle, rateBefore, rateAfter, x, y, left, right, leftEdge: [x, y], rightEdge: [x, y]}]}, `x` and `y` on the path and the edges where the stroke's width there puts them",
            has_doc,
            list
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes]),
    ]
}

type Outcome<T> = std::result::Result<T, String>;

fn side(p: &Params, key: &str) -> Result<Option<f64>> {
    let v = p.opt_f64(key)?;
    match v {
        Some(w) if !valid_side(w) => Err(p.bad(format!("`{key}` must be from 0 to {MAX_NODE_WIDTH} units, got {w}"))),
        v => Ok(v),
    }
}

/// Where `near` or `t` is on the segment that ends at node `end` of `path`.
fn place(p: &Params, path: &Path, end: usize) -> Result<Option<f64>> {
    if let Some(near) = point_param(p, "near")? {
        let found = path.resolved().segment_ending_at(end).and_then(|segment| segment.nearest(near));
        return found.map(|n| Some(n.t)).ok_or_else(|| p.bad("`near` has no nearest point on the segment"));
    }
    match p.opt_f64("t")? {
        Some(t) if !(0.0..=1.0).contains(&t) => Err(p.bad(format!("`t` must be from 0 to 1, got {t}"))),
        t => Ok(t),
    }
}

/// `[shape, node, index]`, the address of a width point.
fn address(p: &Params, key: &str, v: &Value) -> Result<(usize, usize, usize)> {
    let whole = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
    if let Some([shape, node, index]) = v.as_array().map(Vec::as_slice)
        && let (Some(shape), Some(node), Some(index)) = (whole(shape), whole(node), whole(index))
    {
        return Ok((shape, node, index));
    }
    Err(p.bad(format!("`{key}` must be [shape, node, index], whole numbers from 0, found {v}")))
}

/// The segment that ends at node `end` of `path`, with its widths.
fn run_at(path: &Path, end: usize) -> Outcome<Run> {
    stroke_style(&path.info.attrs)?.ok_or("the path has no stroke")?;
    width_points::runs(path).into_iter().find(|run| run.end == end).ok_or_else(|| format!("node {end} does not end a segment"))
}

/// [`run_at`] on a matching layer whose edited one had the points `edited`: a stroke without any
/// gets points there that change nothing.
fn run_like(path: &Path, end: usize, edited: &[WidthPoint]) -> Outcome<Run> {
    let mut run = run_at(path, end)?;
    if run.points.is_empty() {
        let points = edited.iter().map(|p| run.unchanging(p.at)).collect();
        run.points = points;
    }
    if run.points.len() != edited.len() {
        return Err(format!("the numbers of width points on the segment differ, {} there and {} on the edited one", run.points.len(), edited.len()));
    }
    Ok(run)
}

fn store(path: &mut Path, run: &Run) -> Outcome<()> {
    let node = path.nodes.get_mut(run.end).ok_or("the node does not resolve")?;
    width_points::set(node, &run.points)
}

/// Between which places a point can stand that has the first `before` of `points` before it and
/// those from `after` on behind it.
fn room(points: &[WidthPoint], before: usize, after: usize) -> (f64, f64) {
    let start = before.checked_sub(1).and_then(|i| points.get(i)).map_or(0.0, |p| p.at);
    (start, points.get(after).map_or(1.0, |p| p.at))
}

/// The place `at` within `room`, off its ends and rounded.
fn within(at: f64, (start, end): (f64, f64)) -> Outcome<f64> {
    let (least, most) = (start + MIN_GAP, end - MIN_GAP);
    if least > most {
        return Err("there is no room for a width point there".into());
    }
    Ok(((at * 1e6).round() / 1e6).clamp(least, most))
}

/// The place in `there` that is as far along as `at` is in `here`.
fn carried(at: f64, here: (f64, f64), there: (f64, f64)) -> f64 {
    let whole = here.1 - here.0;
    let share = if whole > 0.0 { (at - here.0) / whole } else { 0.5 };
    there.0 + share * (there.1 - there.0)
}

fn path_in<'a>(parts: &'a mut LayerPartsMut<'_>, shape: usize) -> Outcome<&'a mut Path> {
    parts.path_mut(shape).ok_or_else(|| format!("shape {shape} is not a path"))
}

fn reply(shape: usize, node: usize, index: usize, point: WidthPoint) -> Value {
    json!({"widthPoint": [shape, node, index], "t": point.at, "widths": point.sides})
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.addPenPoint", v)?;
    let t = Targets::parse(&p)?;
    let &[(shape, end)] = t.segments.as_slice() else {
        return Err(p.bad("give one `segment`: [shape, node], the node that ends it"));
    };
    let bad = |m: String| p.bad(format!("`segment`: [{shape}, {end}]: {m}"));
    let (left, right) = (side(&p, "left")?, side(&p, "right")?);
    let at = {
        let r = t.resolve(s.font()?)?;
        let path = r.parts.path(shape).ok_or_else(|| bad(format!("shape {shape} is not a path")))?;
        place(&p, path, end)?.unwrap_or(0.5)
    };
    let pen = PenGiven::of(&p)?;
    let plan = Plan::of(s.font()?, &p, &t)?;
    let (index, point) = s.edit("Add Width Point", |font| {
        let (index, point, edited) = t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            let path = path_in(&mut parts, shape).map_err(bad)?;
            let mut run = run_at(path, end).map_err(bad)?;
            let edited = run.points.clone();
            let index = edited.partition_point(|other| other.at < at);
            let at = within(at, room(&edited, index, index)).map_err(bad)?;
            let there = run.unchanging(at);
            let [l, r] = there.sides;
            let point = WidthPoint { at, sides: [left.unwrap_or(l), right.unwrap_or(r)], pen: pen.over(there.pen) };
            run.points.insert(index, point);
            store(path, &run).map_err(bad)?;
            Ok((index, point, edited))
        })?;
        if let Some(plan) = &plan {
            plan.apply(font, &p, |_, parts| {
                let path = path_at(parts, shape)?;
                let mut run = run_like(path, end, &edited)?;
                let there = room(&run.points, index, index);
                let at = within(carried(point.at, room(&edited, index, index), there), there)?;
                let new = run.unchanging(at);
                run.points.insert(index, WidthPoint { pen: pen.over(new.pen), ..new });
                store(path, &run)
            })?;
        }
        Ok((index, point))
    })?;
    Ok(with_matched(reply(shape, end, index, point), plan))
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.setPenPoint", v)?;
    let t = Targets::parse(&p)?;
    if t.has_lists() {
        return Err(p.bad("takes `widthPoint` only"));
    }
    let given = p.get("widthPoint").ok_or_else(|| p.bad("`widthPoint` is required"))?;
    let (shape, end, index) = address(&p, "widthPoint", given)?;
    let bad = |m: String| p.bad(format!("`widthPoint`: [{shape}, {end}, {index}]: {m}"));
    let (left, right) = (side(&p, "left")?, side(&p, "right")?);
    let to = {
        let r = t.resolve(s.font()?)?;
        let path = r.parts.path(shape).ok_or_else(|| bad(format!("shape {shape} is not a path")))?;
        place(&p, path, end)?
    };
    let pen = PenGiven::of(&p)?;
    let across = match p.opt_f64("along")? {
        Some(share) if !(0.0..=1.0).contains(&share) => return Err(p.bad(format!("`along` must be from 0 to 1, got {share}"))),
        Some(share) => {
            let r = t.resolve(s.font()?)?;
            let path = r.parts.path(shape).ok_or_else(|| bad(format!("shape {shape} is not a path")))?;
            Some(width_points::on_path(&path.resolved(), share).ok_or_else(|| bad("the path has no length".into()))?)
        }
        None => None,
    };
    // Another segment takes the point over; on its own it moves as with `t`.
    if let Some((there, at)) = across.filter(|a| a.0 != end) {
        return carry_over(s, &p, &t, (shape, end, index), (there, at), [left, right], pen);
    }
    let to = across.map(|a| a.1).or(to);
    if to.is_none() && left.is_none() && right.is_none() && !pen.any() {
        return Err(p.bad("give `t`, `near`, `along`, `left`, `right`, `angle`, `rateBefore` or `rateAfter`"));
    }
    let plan = if to.is_some() { Plan::of(s.font()?, &p, &t)? } else { None };
    let point = s.edit("Set Width Point", |font| {
        let (point, edited) = t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            let path = path_in(&mut parts, shape).map_err(bad)?;
            let mut run = run_at(path, end).map_err(bad)?;
            let edited = run.points.clone();
            let point = run.points.get_mut(index).ok_or_else(|| bad("there is no such width point".into()))?;
            if let Some(to) = to {
                point.at = within(to, room(&edited, index, index + 1)).map_err(bad)?;
            }
            let [l, r] = point.sides;
            point.sides = [left.unwrap_or(l), right.unwrap_or(r)];
            point.pen = pen.over(point.pen);
            let point = *point;
            store(path, &run).map_err(bad)?;
            Ok((point, edited))
        })?;
        if let Some(plan) = &plan {
            plan.apply(font, &p, |_, parts| {
                let path = path_at(parts, shape)?;
                let mut run = run_like(path, end, &edited)?;
                let there = room(&run.points, index, index + 1);
                let at = within(carried(point.at, room(&edited, index, index + 1), there), there)?;
                if let Some(point) = run.points.get_mut(index) {
                    point.at = at;
                }
                store(path, &run)
            })?;
        }
        Ok(point)
    })?;
    Ok(with_matched(reply(shape, end, index, point), plan))
}

/// The angle and rates a command was given.
#[derive(Clone, Copy)]
struct PenGiven {
    angle: Option<f64>,
    before: Option<f64>,
    after: Option<f64>,
}

impl PenGiven {
    fn of(p: &Params) -> Result<Self> {
        let value = |key, fits| super::thickness::pen_value(p, key, fits);
        Ok(Self { angle: value("angle", valid_angle)?, before: value("rateBefore", valid_rate)?, after: value("rateAfter", valid_rate)? })
    }

    fn any(&self) -> bool {
        self.angle.is_some() || self.before.is_some() || self.after.is_some()
    }

    fn over(&self, old: Pen) -> Pen {
        let [before, after] = old.rates;
        Pen { angle: self.angle.unwrap_or(old.angle), rates: [self.before.unwrap_or(before), self.after.unwrap_or(after)] }
    }
}

/// [`set`] to a place on another segment: the point leaves the one and is put into the other, on matching layers too.
fn carry_over(
    s: &mut Session,
    p: &Params,
    t: &Targets,
    (shape, end, index): (usize, usize, usize),
    (there, at): (usize, f64),
    sides: [Option<f64>; 2],
    pen: PenGiven,
) -> Result<Value> {
    let bad = |m: String| p.bad(format!("`widthPoint`: [{shape}, {end}, {index}]: {m}"));
    let plan = Plan::of(s.font()?, p, t)?;
    // Takes point `index` off the segment at `end` and puts `change` of it at `at` of the one at `there`.
    let carry = |path: &mut Path, change: &dyn Fn(WidthPoint) -> WidthPoint| -> Outcome<(usize, WidthPoint)> {
        let mut from = run_at(path, end)?;
        if index >= from.points.len() {
            return Err("there is no such width point".into());
        }
        let held = from.points.remove(index);
        store(path, &from)?;
        let mut to = run_at(path, there)?;
        let new = to.points.partition_point(|other| other.at < at);
        let point = WidthPoint { at: within(at, room(&to.points, new, new))?, ..change(held) };
        to.points.insert(new, point);
        store(path, &to)?;
        Ok((new, point))
    };
    let (new, point) = s.edit("Set Width Point", |font| {
        let out = t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            let path = path_in(&mut parts, shape).map_err(bad)?;
            let change = |held: WidthPoint| {
                let [l, r] = held.sides;
                WidthPoint { sides: [sides[0].unwrap_or(l), sides[1].unwrap_or(r)], pen: pen.over(held.pen), ..held }
            };
            carry(path, &change).map_err(bad)
        })?;
        if let Some(plan) = &plan {
            plan.apply(font, p, |_, parts| carry(path_at(parts, shape)?, &|held| held).map(|_| ()))?;
        }
        Ok(out)
    })?;
    Ok(with_matched(reply(shape, there, new, point), plan))
}

fn remove(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.removePenPoints", v)?;
    let t = Targets::parse(&p)?;
    if t.has_lists() {
        return Err(p.bad("takes `widthPoints` only"));
    }
    let given = p.array("widthPoints")?;
    if given.is_empty() || given.len() > MAX_TARGETS {
        return Err(p.bad(format!("`widthPoints` needs 1 to {MAX_TARGETS} points, found {}", given.len())));
    }
    let mut segments: BTreeMap<(usize, usize), BTreeSet<usize>> = BTreeMap::new();
    for v in given {
        let (shape, end, index) = address(&p, "widthPoints", v)?;
        segments.entry((shape, end)).or_default().insert(index);
    }
    let without = |points: &[WidthPoint], gone: &BTreeSet<usize>| -> Vec<WidthPoint> {
        points.iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, point)| *point).collect()
    };
    let plan = Plan::of(s.font()?, &p, &t)?;
    s.edit("Remove Width Points", |font| {
        let edited = t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            let mut edited = BTreeMap::new();
            for (&(shape, end), gone) in &segments {
                let bad = |m: String| p.bad(format!("`widthPoints`: [{shape}, {end}]: {m}"));
                let path = path_in(&mut parts, shape).map_err(bad)?;
                let mut run = run_at(path, end).map_err(bad)?;
                if let Some(index) = gone.iter().find(|i| **i >= run.points.len()) {
                    return Err(bad(format!("there is no width point {index}")));
                }
                let left = without(&run.points, gone);
                edited.insert((shape, end), std::mem::replace(&mut run.points, left));
                store(path, &run).map_err(bad)?;
            }
            Ok(edited)
        })?;
        if let Some(plan) = &plan {
            plan.apply(font, &p, |_, parts| {
                for ((shape, end), points) in &edited {
                    let path = path_at(parts, *shape)?;
                    let Some(gone) = segments.get(&(*shape, *end)) else { continue };
                    if run_at(path, *end)?.points.is_empty() {
                        continue;
                    }
                    let mut run = run_like(path, *end, points)?;
                    run.points = without(&run.points, gone);
                    store(path, &run)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    })?;
    let count: usize = segments.values().map(BTreeSet::len).sum();
    Ok(with_matched(json!({ "removed": count }), plan))
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.penPoints", v)?;
    let t = Targets::parse(&p)?;
    let r = t.resolve(s.font()?)?;
    let mut out = Vec::new();
    for (shape, path) in r.parts.shapes.iter().enumerate().filter_map(|(i, s)| if let Shape::Path(path) = s { Some((i, path)) } else { None }) {
        if (!t.shapes.is_empty() && !t.shapes.contains(&shape)) || !path.nodes.iter().any(width_points::stated) {
            continue;
        }
        // Where the outline has the path.
        let path = path.resolved();
        for run in width_points::runs(&path).iter().filter(|run| !run.points.is_empty()) {
            let Some(segment) = path.segment_ending_at(run.end) else { continue };
            for (index, point) in run.points.iter().enumerate() {
                let Some((at, to_left)) = width_points::place(&segment, point.at) else { continue };
                let [left, right] = point.sides;
                let turn = point.pen.angle.to_radians();
                let edge = Vec2::new(to_left.x * turn.cos() - to_left.y * turn.sin(), to_left.x * turn.sin() + to_left.y * turn.cos());
                let (l, r) = (at + edge * left, at - edge * right);
                let [before, after] = point.pen.rates;
                out.push(json!({
                    "widthPoint": [shape, run.end, index],
                    "t": point.at,
                    "along": width_points::along(&path, run.end, point.at),
                    "angle": point.pen.angle,
                    "rateBefore": before,
                    "rateAfter": after,
                    "x": at.x,
                    "y": at.y,
                    "left": left,
                    "right": right,
                    "leftEdge": [l.x, l.y],
                    "rightEdge": [r.x, r.y],
                }));
            }
        }
    }
    Ok(json!({"glyph": t.glyph, "layer": r.layer.id, "widthPoints": out}))
}
