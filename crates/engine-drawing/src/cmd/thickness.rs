//! Per-node stroke widths (`thickness` row, M13.38): the command behind the Thickness tool's
//! per-node gestures. The whole-path gestures use `path.setStroke`. The widths live in each
//! node's user data ([`glyphcraft_model::node_width`]) and the stroke outline reads them
//! (`glyphcraft_compile::thickness`).

use glyphcraft_model::Path;
use glyphcraft_model::node_width::{self, MAX_NODE_WIDTH, Pen, valid_angle, valid_rate, valid_side};
use glyphcraft_model::width_points;
use serde_json::{Value, json};

use super::stroke::stroke_style;
use super::*;
use crate::params::{Params, TargetKind, Targets};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.setNodeWidths",
            "Set Node Widths",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", points: [[shape, node]] (on-curve nodes of stroked paths), left?: units | [units] (one per point), right?: units | [units], angle?: degrees, rateBefore?: number, rateAfter?: number, clear?: bool} give each node its own stroke widths: `left` and `right` are the distances from the node to the stroke's left and right edges, looking along the path direction, from 0 to 10000 units. A side not given keeps the width the node is drawn with (its own, else the path's stroke width split by the stroke position). `angle` (-180 to 180, counter-clockwise) turns the line across the path at the node, and `rateBefore` and `rateAfter` (-1 to 2) say how the stroke changes on each side of it, as at a width point. From one node or width point with values of its own to the next the stroke changes smoothly, over the nodes between; the ends of an open path without any are as wide as its stroke. `clear: true` removes all the node's own values and takes no other. A locked glyph refuses it → {glyph, layer, points: [[shape, node]], widths: [[left, right] | null]}",
            has_doc,
            set_node_widths
        )
        .targets(&[TargetKind::Layer, TargetKind::Points]),
    ]
}

/// One side's values from `left` or `right`: a number for every point, or one per point.
fn side_values(p: &Params, key: &str, count: usize) -> Result<Option<Vec<f64>>> {
    let Some(v) = p.get(key) else { return Ok(None) };
    let values: Vec<f64> = match v {
        Value::Number(_) => vec![p.f64(key)?; count],
        Value::Array(items) => {
            if items.len() != count {
                return Err(p.bad(format!("`{key}` needs a single number, or one value for each point: it has {} for {count}", items.len())));
            }
            items.iter().map(|i| i.as_f64().ok_or_else(|| p.bad(format!("`{key}` must hold numbers, found {i}")))).collect::<Result<_>>()?
        }
        other => return Err(p.bad(format!("`{key}` must be a number or a list of numbers, found {other}"))),
    };
    if let Some(bad) = values.iter().find(|w| !valid_side(**w)) {
        return Err(p.bad(format!("`{key}` must be from 0 to {MAX_NODE_WIDTH} units, got {bad}")));
    }
    Ok(Some(values))
}

/// The `[left, right]` widths node `at` of `path` is drawn with, or why it takes none.
fn drawn_widths(path: &Path, at: usize) -> std::result::Result<[f64; 2], String> {
    stroke_style(&path.info.attrs)?.ok_or("the path has no stroke")?;
    let runs = width_points::runs(path);
    let ending = runs.iter().find(|run| run.end == at).map(|run| run.ends[1]);
    ending.or_else(|| runs.iter().find(|run| run.start == at).map(|run| run.ends[0])).ok_or_else(|| format!("node {at} is on no segment"))
}

/// `angle`, `rateBefore` or `rateAfter`, within its limits.
pub(super) fn pen_value(p: &Params, key: &str, fits: fn(f64) -> bool) -> Result<Option<f64>> {
    match p.opt_f64(key)? {
        Some(v) if !fits(v) => Err(p.bad(format!("`{key}` is out of range: {v}"))),
        v => Ok(v),
    }
}

fn set_node_widths(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("path.setNodeWidths", value)?;
    let t = Targets::parse(&p)?;
    if t.points.is_empty() {
        return Err(p.bad("`points` is required: the nodes to change"));
    }
    if !(t.segments.is_empty() && t.shapes.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes `points` only"));
    }
    let clear = p.bool_or("clear", false)?;
    let count = t.points.len();
    let (left, right) = (side_values(&p, "left", count)?, side_values(&p, "right", count)?);
    let angle = pen_value(&p, "angle", valid_angle)?;
    let (before, after) = (pen_value(&p, "rateBefore", valid_rate)?, pen_value(&p, "rateAfter", valid_rate)?);
    let pen = angle.is_some() || before.is_some() || after.is_some();
    if clear && (left.is_some() || right.is_some() || pen) {
        return Err(p.bad("`clear` takes no other value"));
    }
    if !clear && left.is_none() && right.is_none() && !pen {
        return Err(p.bad("give `left`, `right`, `angle`, `rateBefore` or `rateAfter`, or `clear: true`"));
    }
    let widths = s.edit(if clear { "Clear Node Widths" } else { "Set Node Widths" }, |font| {
        t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            let mut out = Vec::with_capacity(count);
            for (k, &(si, ni)) in t.points.iter().enumerate() {
                let path = parts.path_mut(si).ok_or_else(|| p.bad(format!("shape {si} is not a path")))?;
                let what = |e: String| p.bad(format!("`points`: [{si}, {ni}]: {e}"));
                let current = {
                    let node = path.nodes.get(ni).ok_or_else(|| what("does not resolve".into()))?;
                    if !node.on_curve() {
                        return Err(what("is not an on-curve node".into()));
                    }
                    drawn_widths(path, ni).map_err(what)?
                };
                // Only an angle or a rate leaves the widths as they are.
                let new = if clear {
                    None
                } else if left.is_none() && right.is_none() {
                    path.nodes.get(ni).and_then(node_width::get)
                } else {
                    let [l, r] = current;
                    let pick = |side: &Option<Vec<f64>>, old: f64| side.as_ref().and_then(|v| v.get(k).copied()).unwrap_or(old);
                    Some([pick(&left, l), pick(&right, r)])
                };
                let node = path.nodes.get_mut(ni).ok_or_else(|| what("does not resolve".into()))?;
                node_width::set(node, new).map_err(what)?;
                let old = node_width::pen(node).unwrap_or_default();
                let [was_before, was_after] = old.rates;
                let next = if clear {
                    Pen::default()
                } else {
                    Pen { angle: angle.unwrap_or(old.angle), rates: [before.unwrap_or(was_before), after.unwrap_or(was_after)] }
                };
                node_width::set_pen(node, next).map_err(what)?;
                out.push(new.map_or(Value::Null, |[l, r]| json!([l, r])));
            }
            Ok(out)
        })
    })?;
    let layer = t.layer_id(s.font()?)?;
    let points: Vec<Value> = t.points.iter().map(|(a, b)| json!([a, b])).collect();
    Ok(json!({"glyph": t.glyph, "layer": layer, "points": points, "widths": widths}))
}
