//! `selection.setHandleVector` and `selection.setBoxSize`: the Info box's handle and box fields as commands
//! (`docs/spec/03b-edit-view-display.md` § Info box). A handle is placed by its offset from its node or by its length along
//! its direction; a selection's bounding box is given a width or height, which scales it about a reference point.
//! Both measure with `selection.getInfo` and act through `selection.setPosition` and `transform.scale`; a size of 0 aligns
//! points with each other through the `transform.align…` commands.

use glyphcraft_model::MAX_COORDINATE;
use serde_json::{Map, Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;

/// The parameters that name what a measure or an edit acts on.
const TARGET_KEYS: [&str; 9] = ["glyph", "layer", "side", "points", "segments", "shapes", "anchors", "guides", "annotations"];
/// The reference points a bounding box has.
const REFERENCE_POINTS: [&str; 9] = ["bottomLeft", "bottom", "bottomRight", "left", "center", "right", "topLeft", "top", "topRight"];
/// Largest scale `transform.scale` takes, in percent.
const MAX_SCALE_PERCENT: f64 = 1_000_000.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "selection.setHandleVector",
            "Set Handle Vector",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", handle: [shape, node] (an off-curve point), dx?: number, dy?: number, length?: number (0 or more), matchLayers?: bool} place a handle relative to the on-curve node it belongs to: `dx` and `dy` set its offset from the node (one left out keeps its value); `length` alone sets its distance from the node and keeps its direction. A handle on its node has no direction, so `length` is refused there. Values are font units, at most 1,000,000 either way. `matchLayers: true` moves the handle by the same distance on every matching layer, as for selection.setPosition → {glyph, layer, handle, node: [shape, node], x, y, dx, dy, length, matched?, skipped?}",
            has_doc,
            set_handle_vector
        ),
        cmd!(
            "selection.setBoxSize",
            "Set Selection Size",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?, shapes?: [index], anchors?: [name], guides?, annotations?, width?: number, height?: number (0 or more), lock?: bool (default false: the other side keeps its size), referencePoint?: \"bottomLeft\" (default) | \"bottom\" | \"bottomRight\" | \"left\" | \"center\" | \"right\" | \"topLeft\" | \"top\" | \"topRight\", matchLayers?: bool} scale the selection about the reference point of its bounding box so the box gets the given width and/or height. With `lock`, give one of them: the other side scales by the same factor. A side of size 0 cannot be given a size. A width or height of 0, given alone and for points and anchors only, brings them to one line through the reference point, as transform.alignLeft and its kin do: handles move with their nodes, and `lock` has no effect. `matchLayers: true` scales by the same factors, or brings to one line, on every matching layer, each about its own box; components alignment would put back are taken out of it: both as for transform.scale → {width, height, scale: {x, y} (percent), referencePoint, freed?, matched?, skipped?}",
            has_doc,
            set_box_size
        ),
    ]
}

/// The target keys of `p` alone: what `selection.getInfo` measures.
fn target_query(p: &Params) -> Map<String, Value> {
    let mut query = Map::new();
    for key in TARGET_KEYS {
        if let Some(v) = p.get(key) {
            query.insert(key.into(), v.clone());
        }
    }
    query
}

/// `key` of `p`, a number of at most [`MAX_COORDINATE`] either way.
fn coordinate(p: &Params, key: &str) -> Result<Option<f64>> {
    match p.opt_f64(key)? {
        Some(v) if !v.is_finite() || v.abs() > MAX_COORDINATE => {
            Err(p.bad(format!("`{key}` must be a number from −{MAX_COORDINATE} to {MAX_COORDINATE}")))
        }
        v => Ok(v),
    }
}

/// Hands the `matchLayers` of `p` on to the command that makes the edit.
fn pass_match(p: &Params, params: &mut Map<String, Value>) {
    if let Some(v) = p.get("matchLayers") {
        params.insert("matchLayers".into(), v.clone());
    }
}

/// `reply` with what the command that made the edit, whose reply is `made`, says of other layers and of components.
fn with_layers(mut reply: Value, made: &Value) -> Value {
    if let Some(out) = reply.as_object_mut() {
        for key in ["freed", "matched", "skipped"] {
            if let Some(v) = made.get(key) {
                out.insert(key.into(), v.clone());
            }
        }
    }
    reply
}

fn number(info: &Value, key: &str) -> Option<f64> {
    info.get(key).and_then(Value::as_f64).filter(|v| v.is_finite())
}

/// The layer and the handle `query` names, as `selection.getInfo` measures it: `{x, y, dx, dy, length, node}`.
fn handle_info(s: &mut Session, p: &Params, query: &Map<String, Value>) -> Result<(Value, Value)> {
    let info = super::node::get_info(s, &Value::Object(query.clone()))?;
    let handle = info.get("handle").cloned().ok_or_else(|| p.bad("`handle` must name an off-curve point (a handle) of a path"))?;
    Ok((info.get("layer").cloned().unwrap_or(Value::Null), handle))
}

fn set_handle_vector(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("selection.setHandleVector", v)?;
    let handle = p.get("handle").ok_or_else(|| p.bad("`handle` is required: [shape, node]"))?;
    let (dx, dy, length) = (coordinate(&p, "dx")?, coordinate(&p, "dy")?, coordinate(&p, "length")?);
    if dx.is_none() && dy.is_none() && length.is_none() {
        return Err(p.bad("give `dx`, `dy` or `length`"));
    }
    if length.is_some() && (dx.is_some() || dy.is_some()) {
        return Err(p.bad("give `length` alone, or `dx` and `dy`"));
    }
    let mut query = Map::new();
    for key in ["glyph", "layer", "side"] {
        if let Some(v) = p.get(key) {
            query.insert(key.into(), v.clone());
        }
    }
    query.insert("points".into(), json!([handle]));
    let (_, h) = handle_info(s, &p, &query)?;
    let measured = || EngineError::Internal("selection.getInfo measured a handle without coordinates".into());
    let (x, y) = (number(&h, "x").ok_or_else(measured)?, number(&h, "y").ok_or_else(measured)?);
    let (hdx, hdy) = (number(&h, "dx").ok_or_else(measured)?, number(&h, "dy").ok_or_else(measured)?);
    let (nx, ny) = (x - hdx, y - hdy);
    let (tx, ty) = match length {
        Some(l) if l < 0.0 => return Err(p.bad(format!("`length` must be 0 or more, got {l}"))),
        Some(l) => {
            let old = hdx.hypot(hdy);
            if old <= 0.0 {
                return Err(p.bad("the handle lies on its node, so it has no direction to keep: give `dx` and `dy`"));
            }
            let k = l / old;
            (nx + hdx * k, ny + hdy * k)
        }
        None => (nx + dx.unwrap_or(hdx), ny + dy.unwrap_or(hdy)),
    };
    let mut place = query.clone();
    place.insert("x".into(), json!(tx));
    place.insert("y".into(), json!(ty));
    pass_match(&p, &mut place);
    let made = s.execute("selection.setPosition", &Value::Object(place))?;
    let (layer, after) = handle_info(s, &p, &query)?;
    let reply = json!({
        "glyph": p.get("glyph"), "layer": layer, "handle": handle, "node": after.get("node"),
        "x": after.get("x"), "y": after.get("y"), "dx": after.get("dx"), "dy": after.get("dy"), "length": after.get("length"),
    });
    Ok(with_layers(reply, &made))
}

/// `new` over `old` as a percentage, for side `key` of the box.
fn ratio(p: &Params, key: &str, new: f64, old: Option<f64>) -> Result<f64> {
    if new <= 0.0 {
        return Err(p.bad(format!("`{key}` must be 0 or more, got {new}")));
    }
    let old = old.filter(|o| *o > 0.0).ok_or_else(|| p.bad(format!("the selection's {key} is 0, so it cannot be scaled to a {key}")))?;
    let percent = new / old * 100.0;
    if !percent.is_finite() || percent > MAX_SCALE_PERCENT {
        return Err(p.bad(format!("a {key} of {new} would scale the selection by more than {MAX_SCALE_PERCENT}%")));
    }
    Ok(percent)
}

/// Brings the points and anchors of `query` to one line, for a side of size 0: to the edge or the centre that `reference`
/// names.
fn align_in_line(s: &mut Session, p: &Params, query: Map<String, Value>, size: (Option<f64>, Option<f64>), reference: &str) -> Result<Value> {
    let across = match size {
        (Some(_), None) => true,
        (None, Some(_)) => false,
        _ => return Err(p.bad("give a side of 0 alone")),
    };
    let given = |key: &str| query.get(key).and_then(Value::as_array).is_some_and(|list| !list.is_empty());
    if ["segments", "shapes", "guides", "annotations"].into_iter().any(given) || !(given("points") || given("anchors")) {
        return Err(p.bad("only points and anchors can be brought to one line with a size of 0"));
    }
    let reference_name = reference.to_lowercase();
    let command = match (across, reference_name.contains("left"), reference_name.contains("right")) {
        (true, true, _) => "transform.alignLeft",
        (true, _, true) => "transform.alignRight",
        (true, ..) => "transform.alignCenterHorizontal",
        _ if reference_name.starts_with("top") => "transform.alignTop",
        _ if reference_name.starts_with("bottom") => "transform.alignBottom",
        _ => "transform.alignCenterVertical",
    };
    let mut line_up = query.clone();
    pass_match(p, &mut line_up);
    let made = s.execute(command, &Value::Object(line_up))?;
    let after = super::node::get_info(s, &Value::Object(query))?;
    let (x, y) = if across { (0.0, 100.0) } else { (100.0, 0.0) };
    let reply = json!({
        "width": after.get("width"), "height": after.get("height"), "scale": { "x": x, "y": y }, "referencePoint": reference,
    });
    Ok(with_layers(reply, &made))
}

fn set_box_size(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("selection.setBoxSize", v)?;
    let (width, height) = (coordinate(&p, "width")?, coordinate(&p, "height")?);
    let lock = p.bool_or("lock", false)?;
    let reference = p.opt_str("referencePoint")?.unwrap_or("bottomLeft");
    if !REFERENCE_POINTS.contains(&reference) {
        return Err(p.bad(format!("`referencePoint` must be one of {}, got \"{reference}\"", REFERENCE_POINTS.join(", "))));
    }
    if lock && width.is_some() && height.is_some() {
        return Err(p.bad("with `lock`, give `width` or `height`: the other side follows"));
    }
    let query = target_query(&p);
    if width == Some(0.0) || height == Some(0.0) {
        return align_in_line(s, &p, query, (width, height), reference);
    }
    let info = super::node::get_info(s, &Value::Object(query.clone()))?;
    let kx = width.map(|w| ratio(&p, "width", w, number(&info, "width"))).transpose()?;
    let ky = height.map(|h| ratio(&p, "height", h, number(&info, "height"))).transpose()?;
    let (x, y) = match (kx, ky) {
        (Some(kx), Some(ky)) => (kx, ky),
        (Some(k), None) => (k, if lock { k } else { 100.0 }),
        (None, Some(k)) => (if lock { k } else { 100.0 }, k),
        (None, None) => return Err(p.bad("give `width`, `height` or both")),
    };
    let mut scale = query.clone();
    scale.insert("x".into(), json!(x));
    scale.insert("y".into(), json!(y));
    scale.insert("origin".into(), json!({ "mode": "box", "boxPoint": reference }));
    pass_match(&p, &mut scale);
    let made = s.execute("transform.scale", &Value::Object(scale))?;
    let after = super::node::get_info(s, &Value::Object(query))?;
    let reply = json!({
        "width": after.get("width"), "height": after.get("height"), "scale": { "x": x, "y": y }, "referencePoint": reference,
    });
    Ok(with_layers(reply, &made))
}
