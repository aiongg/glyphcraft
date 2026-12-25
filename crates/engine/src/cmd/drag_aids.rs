//! Servant nodes, the switches Power Nudge and Move Along Slant, and sliding a node along its curve
//! (`path.setServantNode`, `path.togglePowerNudge`, `path.toggleMoveAlongSlant`, `path.slideNode`).
//!
//! A servant link is stored on the node, in its user data under `fc_keys::SERVANT`, as
//! `{axis = x | y | both;}`, so `.glyphs` and UFO files keep it. Power Nudge is the user setting
//! `editing.powerNudge` and Move Along Slant `editing.moveAlongSlant`, kept across sessions. The drags and keys that use them
//! are in the tools crate (`glyphcraft_tools::drag_aids`, `glyphcraft_tools::keymap`). `path.slideNode` is the slide drag by a distance: it finds how
//! far along the curve that is and makes the same moves the drag does (`slide_moves_at`).

use glyphcraft_geom::{CubicBez, Line, ParamCurve, ParamCurveArclen, PathSeg};
use glyphcraft_model::fc_keys::SERVANT;
use glyphcraft_model::plist::{Dict, Str, Value as PValue};
use glyphcraft_model::{MAX_COORDINATE, Path, Shape};
use glyphcraft_tools::drag_aids::slide_moves_at;
use glyphcraft_tools::segment::{Piece, Segment, segments};
use serde_json::{Value, json};

use super::common::grid;
use super::keep_marks::follow;
use super::*;
use crate::params::{Params, TargetKind as K, Targets};

/// The user setting that holds the Power Nudge switch.
pub const POWER_NUDGE_SETTING: &str = "editing.powerNudge";
/// The user setting that holds the Move Along Slant switch.
pub const ALONG_SLANT_SETTING: &str = "editing.moveAlongSlant";
/// Farthest a node may slide in one step, in font units of arc length.
pub const MAX_SLIDE_DISTANCE: f64 = 2.0 * MAX_COORDINATE;
/// How closely arc lengths are measured, in font units.
const ARCLEN_ACCURACY: f64 = 1e-3;
/// How far past an open end a curve may be extended, in its own parameter (the slide drag's limit).
const EXTEND_LIMIT: f64 = 1.0;
/// Halvings when finding how far to extend a curve past an open end.
const EXTEND_STEPS: usize = 48;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.togglePowerNudge",
            "Power Nudge",
            ["Path"],
            None,
            "{on?: bool} switches Power Nudge (default: the other state): while it is on, moving nodes in Edit View also moves the unselected smooth nodes next to them, up to a corner node or an extreme, in proportion. Kept in the user setting editing.powerNudge → {on}",
            always,
            toggle_power_nudge
        ),
        cmd!(
            "path.toggleMoveAlongSlant",
            "Move Along Slant",
            ["Path"],
            None,
            "{on?: bool} switches Move Along Slant (default: the other state): while it is on, the up and down keys in Edit View move the selection along the italic angle of the master (`selection.move` with `alongSlant`); left and right stay level, and in a master with no italic angle, and for a selected picture, up and down stay upright. Kept in the user setting editing.moveAlongSlant → {on}",
            always,
            toggle_along_slant
        ),
        cmd!(
            "path.setServantNode",
            "Set Servant Node",
            ["Path", "Nodes"],
            None,
            "{glyph: name, layer?: id, side?, points: [[shape, node]], axis: \"x\" | \"y\" | \"both\" | \"none\"} declares the on-curve nodes among the points servants on that axis: when a neighboring node is moved in Edit View they follow in proportion on that axis, with Power Nudge on or off. none clears the declaration → {selection, servants: number of nodes changed}",
            has_doc,
            set_servant_node
        )
        .targets(&[K::Layer, K::Points])
        .when("editView"),
        cmd!(
            "path.slideNode",
            "Slide Node Along Curve",
            ["Path", "Nodes"],
            None,
            "{glyph: name, layer?: id, side?, node: [shape, node], distance: units (within ±2000000)} slides an on-curve node along its outline by `distance` units of arc length: positive toward the next node, negative toward the previous one. The handles of the segment it slides into shorten so the curve keeps its shape, and a smooth node's other segment takes over the piece slid past, as the slide drag in Edit View does. A slide stops just short of the next node; at an open end it extends the path along its first or last segment, up to that segment's length again. Refused for a handle, a node with no line or cubic to slide along, or a locked glyph; one undo step → {selection, node: [x, y], moved: number of points moved}",
            has_doc,
            slide_node
        )
        .targets(&[K::Layer])
        .when("editView"),
    ]
}

fn toggle_power_nudge(s: &mut Session, v: &Value) -> Result<Value> {
    flip(s, &Params::new("path.togglePowerNudge", v)?, POWER_NUDGE_SETTING)
}

fn toggle_along_slant(s: &mut Session, v: &Value) -> Result<Value> {
    flip(s, &Params::new("path.toggleMoveAlongSlant", v)?, ALONG_SLANT_SETTING)
}

/// Sets the user setting `id` as the parameter `on` says, else to its other state.
fn flip(s: &mut Session, p: &Params, id: &str) -> Result<Value> {
    let current = s.settings().get_bool(id).unwrap_or(false);
    let on = p.bool_or("on", !current)?;
    s.settings_mut().set(id, json!(on)).map_err(|e| p.bad(e.to_string()))?;
    Ok(json!({ "on": on }))
}

fn set_servant_node(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.setServantNode", v)?;
    let t = Targets::parse(&p)?;
    let axis = match p.str("axis")? {
        a @ ("x" | "y" | "both") => Some(a),
        "none" => None,
        other => return Err(p.bad(format!("`axis` must be x, y, both or none, got \"{other}\""))),
    };
    if !t.segments.is_empty() || !t.shapes.is_empty() || !t.anchors.is_empty() || !t.guides.is_empty() || !t.annotations.is_empty() {
        return Err(p.bad("only `points` can be servants"));
    }
    if t.points.is_empty() {
        return Err(p.bad("give `points`: the nodes to declare"));
    }
    let changed = s.edit("Set Servant Node", |font| {
        t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            let mut changed = 0;
            for &(shape, index) in &t.points {
                let Some(node) = parts.path_mut(shape).and_then(|path| path.nodes.get_mut(index)) else {
                    return Err(p.bad(format!("there is no point [{shape}, {index}]")));
                };
                if !node.on_curve() {
                    return Err(p.bad(format!("[{shape}, {index}] is a handle; only on-curve nodes can be servants")));
                }
                let data = &mut node.info.user_data.0;
                let at = data.entries.iter().position(|(k, _)| k.as_str() == SERVANT);
                match (axis, at) {
                    (Some(a), _) => {
                        let mut link = Dict::default();
                        link.insert("axis", PValue::String(Str::from(a)));
                        let link = PValue::Dict(link);
                        if data.get(SERVANT) != Some(&link) {
                            data.insert(SERVANT, link);
                            changed += 1;
                        }
                    }
                    (None, Some(i)) => {
                        data.remove_at(i);
                        changed += 1;
                    }
                    (None, None) => {}
                }
                node.info.tidy();
            }
            Ok(changed)
        })
    })?;
    Ok(json!({ "selection": t.to_json(), "servants": changed }))
}

/// `seg` as a curve running away from its end node `node`, when it is a line or a cubic.
fn away_from(seg: &Segment, node: usize) -> Option<PathSeg> {
    let forward = seg.start == node;
    match seg.pieces.as_slice() {
        [Piece::Line(l)] => Some(PathSeg::Line(if forward { *l } else { Line::new(l.p1, l.p0) })),
        [Piece::Cubic(c)] => Some(PathSeg::Cubic(if forward { *c } else { CubicBez::new(c.p3, c.p2, c.p1, c.p0) })),
        _ => None,
    }
}

/// Where the on-curve node `node` lands `distance` units of arc length along its outline, forward
/// (toward the next node) when positive: whether that is on the segment after the node, and the
/// parameter there, counted from the node. With no segment that way (an open end), a negative
/// parameter of the other segment, which extends it past the node as far as [`EXTEND_LIMIT`]
/// allows.
fn slide_place(shape: usize, path: &Path, node: usize, distance: f64) -> Option<(bool, f64)> {
    let segs = segments(shape, path);
    let next = segs.iter().find(|s| s.start == node && s.end != node);
    let prev = segs.iter().find(|s| s.end == node && s.start != node);
    let forward = distance > 0.0;
    let (ahead, behind) = if forward { (next, prev) } else { (prev, next) };
    let want = distance.abs();
    if let Some(seg) = ahead {
        let curve = away_from(seg, node)?;
        let len = curve.arclen(ARCLEN_ACCURACY);
        if !len.is_finite() || len <= 0.0 {
            return None;
        }
        let t = curve.inv_arclen(want.min(len), ARCLEN_ACCURACY);
        return t.is_finite().then_some((forward, t));
    }
    // An open end: extend the segment behind the node past it. `s` is how far back in that
    // curve's parameter; bisect for the extension whose length is `want`.
    let curve = away_from(behind?, node)?;
    let extension = |s: f64| curve.subsegment(-s..0.0);
    let (mut lo, mut hi) = (0.0, EXTEND_LIMIT);
    if extension(hi).arclen(ARCLEN_ACCURACY) > want {
        for _ in 0..EXTEND_STEPS {
            let mid = (lo + hi) / 2.0;
            if extension(mid).arclen(ARCLEN_ACCURACY) < want {
                lo = mid;
            } else {
                hi = mid;
            }
        }
    }
    Some((!forward, -hi))
}

fn slide_node(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.slideNode", v)?;
    let t = Targets::parse(&p)?;
    if t.has_lists() {
        return Err(p.bad("takes no target lists: give the node as `node`"));
    }
    let (shape, index) = {
        let bad = || p.bad("`node` must be [shape, node] with two indices");
        let pair = p.get("node").ok_or_else(|| p.bad("`node` is required: [shape, node]"))?;
        let as_index = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
        match pair.as_array().map(Vec::as_slice) {
            Some([a, b]) => (as_index(a).ok_or_else(bad)?, as_index(b).ok_or_else(bad)?),
            _ => return Err(bad()),
        }
    };
    let distance = p.opt_f64("distance")?.ok_or_else(|| p.bad("`distance` is required"))?;
    if !(distance.is_finite() && distance.abs() <= MAX_SLIDE_DISTANCE) {
        return Err(p.bad(format!("`distance` must be a finite number within ±{MAX_SLIDE_DISTANCE}, got {distance}")));
    }
    if distance == 0.0 {
        return Err(p.bad("the distance is 0: nothing to slide"));
    }
    let moves = {
        let font = s.font()?;
        let r = t.resolve(font)?;
        let Some(Shape::Path(path)) = r.parts.shapes.get(shape) else {
            return Err(p.bad(format!("shape {shape} is not a path of the layer")));
        };
        // The node slides along the outline, from where that passes it.
        let path = &*path.settled();
        let node = path.nodes.get(index).ok_or_else(|| p.bad(format!("there is no point [{shape}, {index}]")))?;
        if !node.on_curve() {
            return Err(p.bad(format!("[{shape}, {index}] is a handle; only on-curve nodes slide")));
        }
        let cannot = || p.bad("the node has no line or cubic curve to slide along that way");
        let (after, t) = slide_place(shape, path, index, distance).ok_or_else(cannot)?;
        slide_moves_at(shape, path, index, after, t).ok_or_else(cannot)?
    };
    let moved = moves.len();
    let at = moves.first().map(|m| m.2);
    let step = grid(s.font()?);
    s.edit("Slide Node", |font| {
        t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            let path = parts.path_mut(shape).ok_or_else(|| p.bad(format!("shape {shape} is not a path of the layer")))?;
            for &((_, i), from, to) in &moves {
                let point = path.nodes.get_mut(i).ok_or_else(|| p.bad(format!("there is no point [{shape}, {i}]")))?;
                follow(point, from, to, step);
            }
            Ok(())
        })
    })?;
    let at = at.map_or(Value::Null, |q| json!([q.x, q.y]));
    // The reply selects the slid node, so a session that adopts it can slide it again.
    let mut selected = t.clone();
    selected.points = vec![(shape, index)];
    Ok(json!({ "selection": selected.to_json(), "node": at, "moved": moved }))
}
