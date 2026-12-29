//! Draw Freehand (`path.drawFreehand`, `docs/spec/03a` › Pencil): the positions of a hand become a path, fitted as the
//! Pencil fits its stroke ([`Drawn`]).

use glyphcraft_geom::{Point, round_point};
use glyphcraft_model::curve_type::quadratic_curves;
use glyphcraft_model::{MAX_COORDINATE, Node, Path, Shape};
use glyphcraft_pathops::{TIME_LIMIT, run_with_time_limit};
use glyphcraft_tools::ToolSettings;
use glyphcraft_tools::drawn::Drawn;
use serde_json::{Value, json};

use super::common::{grid, in_range};
use super::node::{is_open_end, ops};
use super::path::{append, curve_param, follow_curve_type};
use super::*;
use crate::params::{Params, TargetKind, Targets};

/// Most positions of the hand one call takes.
const MAX_WAY: usize = 10_000;
/// The font units one screen point may stand for.
const UNITS: std::ops::RangeInclusive<f64> = 0.001..=1_000.0;
const LABEL: &str = "Draw Freehand";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.drawFreehand",
            "Draw Freehand",
            [],
            None,
            "{glyph: name, layer?: layer id (default: the first master's layer; a master's layer is added when the glyph has none), side?: \"foreground\" | \"background\", way: [[x, y]] (the positions of the hand, 2 to 10,000, coordinates within ±1,000,000), smoothing?: 0..100 = 25 (more gives fewer nodes and a looser fit), unit?: units = 1 (one screen point where the line was drawn, 0.001 to 1000: at smoothing 25 the path stays within about 2.5 of them of the hand, and nodes other than corners are at least 14 apart), closed?: bool (default: whether the line ends within 6 screen points of its start), continue?: [shape, node] (an end of an open path that the line goes on from: the line starts on that end, and the path keeps its direction, stroke and colors; a line that ends within 6 screen points of the path's other end closes it, unless `closed` says otherwise), curve?: \"cubic\" | \"quadratic\" (as path.addPath; a path that is continued keeps the kind of its curves), holes?: bool = false (a closed path inside another becomes a hole in it, as path.addPath)} turns a line drawn by hand into a path with few nodes: sharp turns stay corners, and curves get nodes at their extremes; nodes on the grid. A locked glyph or path refuses it → {glyph, layer, shape: index, nodes: count of the path as stored, closed: bool, selection: {glyph, layer, shapes: [index]}}",
            has_doc,
            draw_freehand
        )
        .targets(&[TargetKind::Layer]),
    ]
}

/// The `way` parameter.
fn way(p: &Params) -> Result<Vec<Point>> {
    let bad = || p.bad(format!("`way` must hold 2 to {MAX_WAY} positions [x, y], finite numbers within ±{MAX_COORDINATE}"));
    let list = p.array("way")?;
    if !(2..=MAX_WAY).contains(&list.len()) {
        return Err(bad());
    }
    let position = |at: &Value| match at.as_array().map(Vec::as_slice) {
        Some([x, y]) => x.as_f64().zip(y.as_f64()).filter(|(x, y)| in_range(*x) && in_range(*y)).map(|(x, y)| Point::new(x, y)),
        _ => None,
    };
    list.iter().map(position).collect::<Option<_>>().ok_or_else(bad)
}

/// The `continue` parameter: a shape and a node of it.
fn end_to_continue(p: &Params) -> Result<Option<(usize, usize)>> {
    let Some(value) = p.get("continue") else { return Ok(None) };
    let index = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
    match value.as_array().map(Vec::as_slice) {
        Some([shape, node]) => index(shape).zip(index(node)).map(Some),
        _ => None,
    }
    .ok_or_else(|| p.bad("`continue` must be [shape, node], the end of an open path"))
}

/// The path at `shape`, when `node` is an end of it that a line can go on from.
fn open_path<'s>(p: &Params, shapes: &'s [Shape], (shape, node): (usize, usize)) -> Result<&'s Path> {
    match shapes.get(shape) {
        Some(Shape::Path(path)) if !is_open_end(path, node) => Err(p.bad(format!("[{shape}, {node}] is not an open end of a path"))),
        Some(Shape::Path(path)) if path.info.locked => Err(p.bad(format!("path {shape} is locked"))),
        Some(Shape::Path(path)) => Ok(path),
        _ => Err(p.bad(format!("shape {shape} is not a path"))),
    }
}

fn draw_freehand(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.drawFreehand", v)?;
    let mut t = Targets::parse(&p)?;
    if t.has_lists() {
        return Err(p.bad("takes no target lists: give the end to go on from in `continue`"));
    }
    let mut way = way(&p)?;
    let settings = ToolSettings::default();
    let smoothing = p.opt_f64("smoothing")?.unwrap_or(settings.options.smoothing);
    if !(0.0..=100.0).contains(&smoothing) {
        return Err(p.bad("`smoothing` must be between 0 and 100"));
    }
    let unit = p.opt_f64("unit")?.unwrap_or(1.0);
    if !UNITS.contains(&unit) {
        return Err(p.bad(format!("`unit` must be between {} and {}", UNITS.start(), UNITS.end())));
    }
    let closed = match p.get("closed") {
        Some(_) => Some(p.bool_or("closed", false)?),
        None => None,
    };
    let (curve, holes) = (curve_param(&p)?, p.bool_or("holes", false)?);
    let from = end_to_continue(&p)?;
    let font = s.font()?;
    let step = grid(font);
    let near = |a: Point, b: Point| a.distance(b) <= settings.hit_tolerance * unit;
    let closes = match from {
        Some(end) => {
            let path = open_path(&p, t.resolve(font)?.parts.shapes, end)?;
            let other = if end.1 == 0 { path.nodes.last() } else { path.nodes.first() };
            let (Some(start), Some(other)) = (path.nodes.get(end.1).map(Node::point), other.map(Node::point)) else {
                return Err(p.bad(format!("path {} has no nodes", end.0)));
            };
            match way.first_mut() {
                Some(first) if near(*first, start) => *first = start,
                _ => way.insert(0, start),
            }
            let closes = closed.unwrap_or_else(|| way.last().is_some_and(|last| near(*last, other)));
            if closes {
                match way.last_mut() {
                    Some(last) if near(*last, other) => *last = other,
                    _ => way.push(other),
                }
            }
            closes
        }
        // Three positions or fewer that end near their start are a dash, not a round line.
        None => closed.unwrap_or_else(|| way.len() > 3 && way.first().zip(way.last()).is_some_and(|(a, b)| near(*a, *b))),
    };
    let round = closes && from.is_none();
    let short = || p.bad("the line is too short to make a path");
    let mut nodes = run_with_time_limit(TIME_LIMIT, move || Drawn::new(way, round, unit).draw(smoothing))
        .map_err(|why| p.bad(why.to_string()))?
        .ok_or_else(short)?;
    for n in &mut nodes {
        let at = round_point(n.point(), step);
        (n.x, n.y) = (at.x, at.y);
    }
    let first = nodes.first().map(Node::point);
    if nodes.iter().all(|n| Some(n.point()) == first) {
        return Err(short());
    }
    let line = Path::new(round, nodes);
    line.to_bez().map_err(|why| p.bad(why))?;
    let mut reply = match from {
        None => append(s, LABEL, t, line, curve, holes)?,
        Some(end) => {
            let layer = t.layer_id(font)?;
            t.layer = Some(layer.clone());
            let font_quadratic = font.draws_quadratic();
            let count = s.edit(LABEL, |font| {
                t.edit_layer(font, |l| {
                    let shapes = l.parts_mut(t.side).shapes;
                    let old = open_path(&p, shapes, end)?.clone();
                    let own = shapes.get(end.0).and_then(|shape| quadratic_curves(std::slice::from_ref(shape)));
                    let line = follow_curve_type(shapes, font_quadratic, own.or(curve), line, step);
                    let path = gone_on(&old, end.1, &line, closes, step).map_err(|why| p.bad(why))?;
                    path.to_bez().map_err(|why| p.bad(why))?;
                    let count = path.nodes.len();
                    if let Some(place) = shapes.get_mut(end.0) {
                        *place = Shape::Path(path);
                    }
                    if closes && holes {
                        super::holes::turn(shapes, &[end.0]);
                    }
                    Ok(count)
                })
            })?;
            t.shapes = vec![end.0];
            json!({ "glyph": t.glyph, "layer": layer, "shape": end.0, "nodes": count, "selection": t.to_json() })
        }
    };
    if let Some(reply) = reply.as_object_mut() {
        reply.insert("closed".into(), json!(closes));
    }
    Ok(reply)
}

/// The open path `old` with `line`, which starts on its end `end`, as its continuation, in the direction it has; with
/// `closes` the line ends on the other end, and the path is closed there.
fn gone_on(old: &Path, end: usize, line: &Path, closes: bool, step: f64) -> std::result::Result<Path, String> {
    let before = end == 0 && old.nodes.len() > 1;
    let (joined, at) = if before { ops::join(line, 0, old, 0, true, step)? } else { ops::join(old, end, line, 0, true, step)? };
    let mut path = Path { nodes: joined.nodes, ..old.clone() };
    // The node where the line starts is the end of the old path, with its name and its place.
    if let Some(node) = at.first().and_then(|at| path.nodes.get_mut(*at)) {
        if before && let Some(own) = old.nodes.first() {
            let kind = node.kind;
            *node = own.clone();
            node.set_kind(kind);
        }
        node.smooth = false;
    }
    if closes {
        // Of the two nodes that become one the first stays: it has to be the old path's, too.
        if before && let (Some(first), Some(own)) = (path.nodes.first_mut(), old.nodes.last()) {
            let kind = first.kind;
            *first = own.clone();
            first.set_kind(kind);
        }
        path = ops::close(&path, true, step)?;
        if let Some(first) = path.nodes.first_mut() {
            first.smooth = false;
        }
    }
    Ok(path)
}
