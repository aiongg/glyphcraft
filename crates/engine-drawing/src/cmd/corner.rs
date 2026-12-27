//! Corner components (`cornerComponent.*`): attach a corner glyph to nodes or to extra nodes,
//! swap its glyph, scale or mirror it, choose its alignment, and copy corners onto other nodes
//! with Edit › Copy and Edit › Paste.
//!
//! A corner component is a `Corner` hint on the layer (`glyphcraft_model::corner`); outline
//! resolution fits it into the path. Commands address corners by their position in the layer's
//! hint list (`corners: [indices]`), the numbering `corner::decompose_corners` uses, and nodes
//! in the model's order (`points: [[shape, node]]`). The hint itself counts a closed path's
//! nodes in the file's order, start node last. Corners live on the foreground only: outline
//! resolution fits the foreground's hints.
//!
//! An edit keeps every other key of the stored hint and the hint's spelling (a version 2 source
//! writes pairs as `{x, y}` strings).

pub use glyphcraft_engine_base::cmd::corner::*;

use std::collections::HashSet;

use glyphcraft_geom::{Point, Segment, Vec2};
use glyphcraft_model::attach;
use glyphcraft_model::corner::{self, CornerAlignment, CornerHint, CornerTarget, MAX_CORNER_SCALE};
use glyphcraft_model::plist::{Array, Dict, Layout, Number, Str, Value as Plist};
use glyphcraft_model::{Font, Layer, MAX_COORDINATE, MAX_LAYER_HINTS, Shape};
use serde_json::{Value, json};

use super::attachment_match::{Attached, edit_matched};
use super::node::{Plan, with_matched};
use super::shape_places::{alignment, drawn_for_right, mirrored};
use super::*;
use crate::params::{Params, TargetKind, Targets};

/// How far, in font units, a point given as an extra node may lie from each of the two segments
/// that cross there.
pub const EXTRA_NODE_TOLERANCE: f64 = 1.0;
/// Most extra nodes one call may name: each is tested against every segment of the layer.
pub const MAX_EXTRA_NODES: usize = 64;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "cornerComponent.add",
            "Add Corner Component",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), points?: [[shape, node]], extraNodes?: [[x, y]], corner: name, mirrored?: bool | \"auto\" (default false), matchLayers?: bool} attaches the corner glyph `corner` (its name starts with _corner.) to each node in `points` and to each extra node in `extraNodes`, unscaled and aligned left. A corner glyph is drawn for the left foot of a stem; with `mirrored` true it is mirrored on the nodes in `points`, and with \"auto\" on those that are a right foot or a left head: a level edge meets a steep one there, and the shape as drawn would turn away from the stem. With either it is aligned to the level edge: left where that edge begins at the node, right where it ends there. A corner glyph whose path runs from the level edge to the stem is drawn for the right foot; it cannot be mirrored, so \"auto\" refuses it on a left foot and a right head. `mirrored` leaves extra nodes as they are. A node needs a segment on each side: an off-curve node or the end of an open path is refused. An extra node is where segments of the layer's paths cross: a point within 1 unit of two segments and more than 1 unit from their end nodes; at most 64. A node that already holds a corner gets the new one in its place. A corner that would reach past the end of a side of its node, alone or with the corner at the other end of that side, is refused and nothing changes. Foreground only; at most 4,096 hints per layer. A locked glyph refuses it. matchLayers: the corner also goes onto the same nodes of every other master, intermediate and alternate layer whose foreground has this layer's shapes and node types (extra nodes stay on this layer); the master and intermediate layers that differ are listed in `skipped` and left alone; one undo step → {glyph, layer, corners: [hint indices], added: count, replaced: count, warning?: why the layer's corners cannot be fitted, selection: {glyph, layer, corners}, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            add
        )
        .targets(&[TargetKind::Points]),
        cmd!(
            "cornerComponent.setGlyph",
            "Replace Corner Component",
            [],
            None,
            "{glyph: name, layer?: id, corners: [hint indices], corner: name, matchLayers?: bool} gives the listed corner components the corner glyph `corner`, keeping their node, scale and alignment; matchLayers: the same change also goes to the corner on the same node of every other master, intermediate and alternate layer whose foreground has this layer's shapes and node types, in the same undo step; a master or intermediate layer that differs or has no such corner is left alone and listed in `skipped` → {glyph, layer, corners, warning?, selection: {glyph, layer, corners}, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            set_glyph
        ),
        cmd!(
            "cornerComponent.setScale",
            "Set Corner Scale",
            [],
            None,
            "{glyph: name, layer?: id, corners: [hint indices], scaleX?: percent, scaleY?: percent, flip?: \"horizontal\" | \"vertical\", matchLayers?: bool} sets the horizontal and vertical scale of the listed corner components; a negative value mirrors the corner on that axis. `flip` then negates the horizontal or vertical scale of each corner, as the Palette's mirror buttons do. Give at least one; a scale is not 0 and within ±10,000 percent; matchLayers: the same change also goes to the corner on the same node of every other master, intermediate and alternate layer whose foreground has this layer's shapes and node types, in the same undo step; a master or intermediate layer that differs or has no such corner is left alone and listed in `skipped` → {glyph, layer, corners, warning?, selection: {glyph, layer, corners}, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            set_scale
        ),
        cmd!(
            "cornerComponent.setAlignment",
            "Set Corner Alignment",
            [],
            None,
            "{glyph: name, layer?: id, corners: [hint indices], mode: \"left\" | \"right\" | \"both\" | \"none\", matchLayers?: bool} sets how the listed corner components follow a diagonal stem: left turns the corner to the outgoing stroke, right to the incoming one, both to the mean of the two, none leaves it unturned; matchLayers: the same change also goes to the corner on the same node of every other master, intermediate and alternate layer whose foreground has this layer's shapes and node types, in the same undo step; a master or intermediate layer that differs or has no such corner is left alone and listed in `skipped` → {glyph, layer, corners, warning?, selection: {glyph, layer, corners}, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            set_alignment
        ),
    ]
}

/// `extraNodes`: `[x, y]` positions within the coordinate limit.
fn extra_nodes(p: &Params) -> Result<Vec<Point>> {
    let Some(list) = p.opt_array("extraNodes")? else { return Ok(Vec::new()) };
    if list.len() > MAX_EXTRA_NODES {
        return Err(p.bad(format!("`extraNodes` names {} points; at most {MAX_EXTRA_NODES} are allowed", list.len())));
    }
    let mut out = Vec::new();
    for v in list {
        let pair = v.as_array().map(Vec::as_slice);
        let Some([x, y]) = pair else { return Err(p.bad(format!("`extraNodes` must hold [x, y] pairs, found {v}"))) };
        match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) if super::common::in_range(x) && super::common::in_range(y) => out.push(Point::new(x, y)),
            _ => return Err(p.bad(format!("`extraNodes`: {v} is not two numbers within ±{MAX_COORDINATE}"))),
        }
    }
    Ok(out)
}

/// The target of a corner on the extra node at `at`: the two segments that cross there, the
/// earlier path (then the earlier node) first.
fn extra_target(p: &Params, layer: &Layer, segments: &mut PathSegments, at: Point) -> Result<CornerTarget> {
    let mut near: Vec<(f64, usize, usize)> = Vec::new();
    for (shape, s) in layer.shapes.iter().enumerate() {
        let Shape::Path(path) = s else { continue };
        let (closed, len) = (path.closed, path.nodes.len());
        for seg in segments.of(layer, shape) {
            let Some(b) = seg.bounds() else { continue };
            if !b.inflate(EXTRA_NODE_TOLERANCE, EXTRA_NODE_TOLERANCE).contains(at) {
                continue;
            }
            let Some(n) = seg.nearest(at) else { continue };
            let off_ends = [0.0, 1.0].iter().all(|&t| seg.eval(t).is_some_and(|e| e.distance(at) > EXTRA_NODE_TOLERANCE));
            if n.distance <= EXTRA_NODE_TOLERANCE && off_ends {
                near.push((n.distance, shape, file_index(closed, len, seg.end)));
            }
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut pair: Vec<(usize, usize)> = near.iter().take(2).map(|&(_, shape, node)| (shape, node)).collect();
    pair.sort_unstable();
    match pair.as_slice() {
        &[(shape, node), (other_shape, other_node)] => Ok(CornerTarget::Intersection { shape, node, other_shape, other_node }),
        _ => Err(p.bad(format!("`extraNodes`: no two segments of the layer cross at ({}, {})", at.x, at.y))),
    }
}

// ── Commands ────────────────────────────────────────────────────────────────────────────────────

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("cornerComponent.add", v)?;
    let name = p.str("corner")?.to_string();
    let mut t = foreground_targets(&p, true, "takes nodes as `points` and no other target list")?;
    let extra = extra_nodes(&p)?;
    let mut points = Vec::new();
    for &pt in &t.points {
        if !points.contains(&pt) {
            points.push(pt);
        }
    }
    if points.is_empty() && extra.is_empty() {
        return Err(p.bad("give the nodes as `points` or the extra nodes as `extraNodes`"));
    }
    if points.len() + extra.len() > MAX_LAYER_HINTS {
        return Err(p.bad(format!("a layer holds at most {MAX_LAYER_HINTS} hints")));
    }
    check_corner_glyph(&p, s.font()?, &name, &t.glyph)?;
    let layer = t.layer_id(s.font()?)?;
    t.layer = Some(layer.clone());
    // Extra nodes are not matched: without `points` no other layer changes.
    let plan = Plan::of(s.font()?, &p, &t)?.filter(|_| !points.is_empty());
    let turn = Turn::parse(&p)?;
    // Settled on this layer and repeated on the others, as every choice of a matched edit is.
    let leaves = turn.level_edges(t.resolve(s.font()?)?.layer, &points);
    let (corners, added, replaced) = s.edit("Add Corner Component", |font| {
        let turns = turn.of(&p, font, &t, &name, &points, &leaves)?;
        let before = corner::overreaching(font, t.resolve(font)?.layer);
        let out = t.edit_layer(font, |l| add_corners(&p, l, &name, &points, &turns, &extra))?;
        refuse_overreach(&p, &before, &corner::overreaching(font, t.resolve(font)?.layer))?;
        if let Some(plan) = &plan {
            // Crossings lie elsewhere on each layer: only the nodes are matched.
            plan.apply_targets(font, &p, &t, |font, at| {
                let turns = turn.of(&p, font, at, &name, &points, &leaves)?;
                let before = corner::overreaching(font, at.resolve(font)?.layer);
                at.edit_layer(font, |l| add_corners(&p, l, &name, &points, &turns, &[]).map(|_| ()))?;
                refuse_overreach(&p, &before, &corner::overreaching(font, at.resolve(font)?.layer))
            })?;
        }
        Ok(out)
    })?;
    let mut out = result(s, &p, &t, &layer, &corners)?;
    if let Some(o) = out.as_object_mut() {
        o.insert("added".into(), json!(added));
        o.insert("replaced".into(), json!(replaced));
    }
    Ok(with_matched(out, plan))
}

/// Refuses a change that makes a corner too large for its place, `before` and `after` as [`corner::overreaching`] gives them.
fn refuse_overreach(p: &Params, before: &[(usize, usize)], after: &[(usize, usize)]) -> Result<()> {
    match after.iter().find(|node| !before.contains(node)) {
        Some((shape, node)) => Err(p.bad(format!(
            "the corner is too large for the stem at node [{shape}, {node}]: it would reach past the end of a side and spoil the outline, so the corner stays as it is"
        ))),
        None => Ok(()),
    }
}

/// Whether a corner that is added is mirrored: the `mirrored` parameter.
#[derive(Clone, Copy, PartialEq)]
enum Turn {
    AsDrawn,
    Mirrored,
    /// As the strokes at the node need it.
    Auto,
}

/// How a corner is put on one node: mirrored or not, and its alignment.
type Turned = (bool, CornerAlignment);

const AS_DRAWN: Turned = (false, CornerAlignment::Left);

impl Turn {
    fn parse(p: &Params) -> Result<Turn> {
        match p.get("mirrored") {
            None | Some(Value::Bool(false)) => Ok(Turn::AsDrawn),
            Some(Value::Bool(true)) => Ok(Turn::Mirrored),
            Some(Value::String(auto)) if auto == "auto" => Ok(Turn::Auto),
            Some(other) => Err(p.bad(format!("`mirrored` must be true, false or \"auto\", got {other}"))),
        }
    }

    /// Whether the level edge begins at each of `points` on `layer`; `None` where neither stroke is the level one, and for a
    /// corner that is put on as it is drawn.
    fn level_edges(self, layer: &Layer, points: &[(usize, usize)]) -> Vec<Option<bool>> {
        if self == Turn::AsDrawn {
            return vec![None; points.len()];
        }
        let mut segments = PathSegments::default();
        points.iter().map(|&(shape, node)| level_edge_leaves(segments.of(layer, shape), node)).collect()
    }

    /// How the corner glyph `name` is put on each of `points` on the layer of `t`, by the way it is drawn in that master. An
    /// error where it would have to be mirrored by itself and cannot be.
    fn of(self, p: &Params, font: &Font, t: &Targets, name: &str, points: &[(usize, usize)], leaves: &[Option<bool>]) -> Result<Vec<Turned>> {
        if self == Turn::AsDrawn {
            return Ok(vec![AS_DRAWN; points.len()]);
        }
        let for_right = drawn_for_right(font, name, &t.resolve(font)?.layer.master);
        let turned = |(&(shape, node), &leaves): (&(usize, usize), &Option<bool>)| match (self, leaves) {
            (Turn::Auto, None) => Ok(AS_DRAWN),
            (Turn::Auto, Some(leaves)) => match mirrored(for_right, leaves) {
                Ok(mirrored) => Ok((mirrored, alignment(leaves))),
                Err(why) => Err(p.bad(format!("`points`: [{shape}, {node}]: {}", why.reason()))),
            },
            (_, leaves) => Ok((true, leaves.map_or(CornerAlignment::Left, alignment))),
        };
        points.iter().zip(leaves).map(turned).collect()
    }
}

/// Whether the level one of the two strokes at `node` begins there: the one nearer to level, where that is plain. `None` for two
/// steep strokes and for two that run much the same way.
pub(super) fn level_edge_leaves(segments: &[Segment], node: usize) -> Option<bool> {
    /// How far along a stroke its direction is read.
    const NEAR: f64 = 0.01;
    /// The level one is at most this many degrees from level, and the other one at least [`APART`] more.
    const LEVEL: f64 = 45.0;
    const APART: f64 = 20.0;
    let level = |s: Option<&Segment>, end: f64, near: f64| {
        let s = s?;
        let d = s.eval(near)? - s.eval(end)?;
        (d.hypot() > 0.0).then(|| d.y.abs().atan2(d.x.abs()).to_degrees())
    };
    let arrives = level(segments.iter().find(|s| s.end == node), 1.0, 1.0 - NEAR)?;
    let leaves = level(segments.iter().find(|s| s.start == node), 0.0, NEAR)?;
    (arrives.min(leaves) <= LEVEL && (arrives - leaves).abs() >= APART).then_some(leaves < arrives)
}

/// Attaches the corner `name` to the nodes `points`, each as `turns` says, and to the crossings `extra` of `l`. Returns the
/// corners' hint indices and how many were added and replaced.
fn add_corners(
    p: &Params,
    l: &mut Layer,
    name: &str,
    points: &[(usize, usize)],
    turns: &[Turned],
    extra: &[Point],
) -> Result<(Vec<usize>, usize, usize)> {
    let mut segments = PathSegments::default();
    let mut new = Vec::new();
    for &(shape, node) in points {
        new.push(node_target(p, l, &mut segments, shape, node)?);
    }
    for &at in extra {
        new.push(extra_target(p, l, &mut segments, at)?);
    }
    let mut targets = corner_targets(&l.info.hints);
    let (mut corners, mut added, mut replaced) = (Vec::new(), 0usize, 0usize);
    for (i, target) in new.into_iter().enumerate() {
        // Extra nodes come after the nodes.
        let (mirrored, alignment) = turns.get(i).copied().unwrap_or(AS_DRAWN);
        let scale = Vec2::new(if mirrored { -1.0 } else { 1.0 }, 1.0);
        let corner = CornerHint { target, scale, alignment, ..CornerHint::new(name.to_string(), 0, 0) };
        let (i, was) = put(p, &mut l.info.hints, &mut targets, &corner)?;
        if was {
            replaced += 1
        } else {
            added += 1
        }
        if !corners.contains(&i) {
            corners.push(i);
        }
    }
    Ok((corners, added, replaced))
}

/// Runs `f` on the stored dictionary of each corner of `corners` on `l`.
fn change_corners(p: &Params, l: &mut Layer, corners: &[usize], f: impl Fn(&CornerHint, &mut Dict) -> Result<()>) -> Result<()> {
    let count = l.info.hints.len();
    for &i in corners {
        let hint = l.info.hints.get_mut(i).ok_or_else(|| {
            p.bad(format!("`corners`: {i} does not resolve: the layer has {count} {hints}", hints = glyphcraft_model::noun(count, "hint", "hints")))
        })?;
        let corner = corner::corner_hint(hint)
            .map_err(|m| p.bad(format!("`corners`: hint {i}: {m}")))?
            .ok_or_else(|| p.bad(format!("`corners`: hint {i} is not a corner component")))?;
        let Plist::Dict(d) = &mut hint.value else { return Err(p.bad(format!("`corners`: hint {i} is not a corner component"))) };
        f(&corner, d)?;
    }
    Ok(())
}

/// Runs `f` on each listed corner's stored dictionary, and with `matchLayers` on its counterparts,
/// as one undo step named `label`.
fn edit_corners(s: &mut Session, p: &Params, label: &str, f: impl Fn(&CornerHint, &mut Dict) -> Result<()>) -> Result<Value> {
    let mut t = foreground_targets(p, false, NO_LISTS)?;
    let corners = corner_list(p)?;
    let layer = t.layer_id(s.font()?)?;
    t.layer = Some(layer.clone());
    let lists = [(Attached::Corner, corners.clone())];
    let font = s.font()?;
    let old = t.resolve(font)?.layer;
    let mut new = old.clone();
    change_corners(p, &mut new, &corners, &f)?;
    refuse_overreach(p, &corner::overreaching(font, old), &corner::overreaching(font, &new))?;
    let plan = edit_matched(s, p, &t, label, &lists, |l, lists| lists.iter().try_for_each(|(_, list)| change_corners(p, l, list, &f)))?;
    Ok(with_matched(result(s, p, &t, &layer, &corners)?, plan))
}

fn set_glyph(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("cornerComponent.setGlyph", v)?;
    let name = p.str("corner")?;
    let host = p.str("glyph")?;
    check_corner_glyph(&p, s.font()?, name, host)?;
    edit_corners(s, &p, "Replace Corner Component", |_, d| {
        set_entry(d, "name", Some(Plist::String(Str::new(name))));
        Ok(())
    })
}

/// Sets the scale of a corner's dictionary: `x` and `y` as factors where given, then negated on
/// the axis `flip` names (`true` horizontal).
fn rescale(p: &Params, c: &CornerHint, d: &mut Dict, x: Option<f64>, y: Option<f64>, flip: Option<bool>) -> Result<()> {
    let (mut sx, mut sy) = (x.unwrap_or(c.scale.x), y.unwrap_or(c.scale.y));
    match flip {
        Some(true) => sx = -sx,
        Some(false) => sy = -sy,
        None => {}
    }
    check_factor(p, "scaleX", sx)?;
    check_factor(p, "scaleY", sy)?;
    let value = (sx != 1.0 || sy != 1.0).then(|| pair(d, sx, sy));
    set_entry(d, "scale", value);
    Ok(())
}

/// Whether `params` of `cornerComponent.setScale` or `capComponent.setScale` flip one of the corners or caps of `layer` they name.
/// The scales say how it is to stand, so what it has now counts too.
pub fn turns_over(layer: &Layer, params: &serde_json::Map<String, Value>) -> bool {
    let flips = |key: &str, now: f64| params.get(key).and_then(Value::as_f64).is_some_and(|to| (to < 0.0) != (now < 0.0));
    let turned = |x: f64, y: f64| flips("scaleX", x) || flips("scaleY", y);
    let named = |key: &str| -> HashSet<u64> { params.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).collect() };
    let (corners, caps) = (named("corners"), named("caps"));
    params.get("flip").is_some_and(Value::is_string)
        || (0_u64..).zip(&layer.info.hints).any(|(i, hint)| {
            let corner = || corner::corner_hint(hint).ok().flatten().is_some_and(|c| turned(c.scale.x, c.scale.y));
            let cap = || attach::cap_hint(hint).ok().flatten().is_some_and(|c| turned(c.scale.x, c.scale.y));
            (corners.contains(&i) && corner()) || (caps.contains(&i) && cap())
        })
}

/// Mirrors the listed corners of `l` in place, left to right (`horizontal`) or top to bottom.
pub(super) fn flip_corners(p: &Params, l: &mut Layer, corners: &[usize], horizontal: bool) -> Result<()> {
    change_corners(p, l, corners, |c, d| rescale(p, c, d, None, None, Some(horizontal)))
}

/// The alignment of a corner or cap whose sides trade places.
pub(super) fn swapped(alignment: CornerAlignment) -> CornerAlignment {
    match alignment {
        CornerAlignment::Left => CornerAlignment::Right,
        CornerAlignment::Right => CornerAlignment::Left,
        other => other,
    }
}

/// Makes the dictionary `d` of the corner `c` its mirror image's, on a path that is mirrored and
/// reversed: the scale is negated on one axis, and the sides trade places.
pub(super) fn mirror(p: &Params, c: &CornerHint, d: &mut Dict, horizontal: bool) -> Result<()> {
    rescale(p, c, d, None, None, Some(horizontal))?;
    set_mode(d, swapped(c.alignment));
    Ok(())
}

/// Writes a corner's alignment. Left is the default and is written without `options`, as the
/// reference writes it.
fn set_mode(d: &mut Dict, mode: CornerAlignment) {
    set_entry(d, "options", (mode != CornerAlignment::Left).then(|| Plist::Number(Number::int(mode.option()))));
}

fn set_scale(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("cornerComponent.setScale", v)?;
    let x = p.opt_f64("scaleX")?.map(|v| v / 100.0);
    let y = p.opt_f64("scaleY")?.map(|v| v / 100.0);
    let flip = parse_flip(&p)?;
    if x.is_none() && y.is_none() && flip.is_none() {
        return Err(p.bad("give `scaleX`, `scaleY` or `flip`"));
    }
    if let Some(x) = x {
        check_factor(&p, "scaleX", x)?;
    }
    if let Some(y) = y {
        check_factor(&p, "scaleY", y)?;
    }
    edit_corners(s, &p, "Set Corner Scale", |c, d| rescale(&p, c, d, x, y, flip))
}

/// `flip?`: `true` for "horizontal", `false` for "vertical".
pub(super) fn parse_flip(p: &Params) -> Result<Option<bool>> {
    match p.opt_str("flip")? {
        None => Ok(None),
        Some("horizontal") => Ok(Some(true)),
        Some("vertical") => Ok(Some(false)),
        Some(other) => Err(p.bad(format!("`flip` must be \"horizontal\" or \"vertical\", got \"{other}\""))),
    }
}

fn set_alignment(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("cornerComponent.setAlignment", v)?;
    let mode = parse_mode(&p, p.str("mode")?, false)?;
    edit_corners(s, &p, "Set Corner Alignment", |_, d| {
        set_mode(d, mode);
        Ok(())
    })
}

/// A number pair in the hint's spelling: a `{x, y}` string when its origin is one (version 2),
/// else a list.
pub(super) fn pair(d: &Dict, x: f64, y: f64) -> Plist {
    if matches!(d.get("origin"), Some(Plist::String(_))) {
        return Plist::String(Str::new(format!("{{{x}, {y}}}")));
    }
    Plist::Array(Array { items: vec![number(x), number(y)], layout: Layout::Compact, ..Default::default() })
}

/// A whole number as an integer, else as a float.
fn number(v: f64) -> Plist {
    if v.fract() == 0.0 && v.abs() <= MAX_CORNER_SCALE {
        return Plist::Number(Number::int(v as i64));
    }
    Number::float(v).map_or(Plist::Number(Number::int(1)), Plist::Number)
}
