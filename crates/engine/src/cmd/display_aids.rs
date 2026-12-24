//! `layer.displayAids`: the display aids the canvas draws in front of a layer's outline (Tunni lines, handle
//! tension, curve lengths, index numbers, the metrics beam and the curvature comb) as data. The window's overlay
//! calls the same `glyphcraft_tools::aids::layer_aids`.

use glyphcraft_geom::Point;
use glyphcraft_model::LayerSide;
use glyphcraft_tools::aids::{Aid, AidSet, Indexes, MAX_LABELS, layer_aids};
use glyphcraft_tools::drag_aids::{Axis, NodeRole, NudgeRole, node_roles};
use glyphcraft_tools::{Item, Scene, Selection};
use serde_json::{Value, json};

use super::layer_display::display;
use super::*;
use crate::EngineError;
use crate::params::{Params, TargetKind, Targets};
use crate::view_state::{ViewSwitches, beam_height};

/// Most aid names in one request.
const MAX_AID_NAMES: usize = 32;
/// Most points `nudgeRoles` takes.
const MAX_ROLE_POINTS: usize = 20_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "layer.displayAids",
            "Describe Display Aids",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", aids?: [\"tunni\" | \"tension\" | \"length\" | \"indexes\" | \"indexes.contours\" | \"indexes.segments\" | \"indexes.points\" | \"indexes.components\" | \"indexes.anchors\" | \"curvature\" | \"beam\"] (default: those switched on in the View menu: Tunni Lines, Show Curve Tension, Show Curve Length, Show Curvature, Show Indexes and Metrics Beam), combScale?: tooth length per unit of curvature (default 10000), beamY?: beam height (default: the document's, as view.showMetricsBeam set it, else half the master's x-height), nudgeRoles?: {points: [[shape, node]]} (also reports each on-curve node's status when these points move: from the walk the drag uses, with the Power Nudge setting and the declared servants)} → {glyph, layer, master, side, width, aids: [{kind: \"tunni\", shape, segment, from: [x, y], to: [x, y], point: null | [x, y]} | {kind: \"tension\", shape, segment, at, percent} | {kind: \"length\", shape, segment, at, value} | {kind: \"index\", what: \"contour\" | \"segment\" | \"point\" | \"component\" | \"anchor\", at, text} | {kind: \"comb\", shape, teeth: [{segment, on, tip, curvature}], steps: [{segment, at, before, after}]} | {kind: \"beam\", y, left: null | number, right: null | number} | {kind: \"nudgeRole\", shape, node, at, role: \"moved\" | \"xServant\" | \"yServant\" | \"both\" | \"static\", declared: null | \"x\" | \"y\" | \"both\"}]}",
            has_doc,
            layer_display_aids
        )
        .targets(&[TargetKind::Layer]),
    ]
}

/// The aids the view switches have on, the beam at height `beam`.
fn switched_on(on: &ViewSwitches, beam: f64) -> AidSet {
    let shown = on.indexes;
    AidSet {
        tunni: on.tunni_lines,
        tension: on.curve_tension,
        length: on.curve_length,
        comb: on.curvature.then_some(None),
        indexes: Indexes {
            contours: shown.contours,
            segments: shown.segments,
            points: shown.points,
            components: shown.components,
            anchors: shown.anchors,
        },
        beam: on.metrics_beam.then_some(beam),
        ..AidSet::default()
    }
}

fn pt(p: Point) -> Value {
    json!([p.x, p.y])
}

fn layer_display_aids(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.displayAids", v)?;
    let t = Targets::parse(&p)?;
    if t.has_lists() {
        return Err(p.bad("takes no target lists"));
    }
    let given = p.opt_strings("aids")?;
    let names = given.clone().unwrap_or_default();
    if names.len() > MAX_AID_NAMES {
        return Err(p.bad(format!("`aids` names {} aids; at most {MAX_AID_NAMES}", names.len())));
    }
    let comb_scale = p.opt_f64("combScale")?;
    let beam_y = p.opt_f64("beamY")?;
    if beam_y.is_some_and(|y| !y.is_finite()) || comb_scale.is_some_and(|c| !c.is_finite()) {
        return Err(p.bad("`beamY` and `combScale` must be finite"));
    }
    let doc = s.active().ok_or(EngineError::NoDocument)?;
    let beam = match beam_y {
        Some(y) => y,
        None => beam_height(doc, &t.resolve(&doc.font)?.master.id),
    };
    let mut set = match given {
        Some(_) => AidSet::default(),
        None => switched_on(s.view_switches(), beam),
    };
    for name in names {
        match name {
            "tunni" => set.tunni = true,
            "tension" => set.tension = true,
            "length" => set.length = true,
            "indexes" => set.indexes = Indexes { contours: true, segments: true, points: true, components: true, anchors: true },
            "indexes.contours" => set.indexes.contours = true,
            "indexes.segments" => set.indexes.segments = true,
            "indexes.points" => set.indexes.points = true,
            "indexes.components" => set.indexes.components = true,
            "indexes.anchors" => set.indexes.anchors = true,
            "curvature" => set.comb = Some(comb_scale),
            "beam" => set.beam = Some(beam),
            other => return Err(p.bad(format!("`aids` names `{other}`, which is not an aid"))),
        }
    }
    let moved = role_points(&p)?;
    let power = s.settings().get_bool(super::drag_aids::POWER_NUDGE_SETTING).unwrap_or(false);
    let data = s.glyph_data().ok();
    let font = s.font()?;
    let r = t.resolve(font)?;
    let (layer, d) = display(font, data.as_deref(), r.glyph, r.layer, r.master, t.side);
    // A component's index sits at the centre of its outline; a placeholder has none and uses its origin.
    let centers: Vec<Option<Point>> = layer
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, sh)| matches!(sh, glyphcraft_model::Shape::Component(_)))
        .map(|(i, _)| {
            d.components
                .iter()
                .find(|c| c.shape == i)
                .filter(|c| !c.outline.elements().is_empty())
                .map(|c| glyphcraft_geom::Shape::bounding_box(&c.outline).center())
        })
        .collect();
    let aids = layer_aids(&layer, &centers, &d.outline, layer.width, &set);
    let mut list: Vec<Value> = aids.iter().map(aid_json).collect();
    if let Some(points) = moved {
        for &(shape, node) in &points {
            let on_path = matches!(layer.shapes.get(shape), Some(glyphcraft_model::Shape::Path(path)) if node < path.nodes.len());
            if !on_path {
                return Err(p.bad(format!("`nudgeRoles.points`: the layer has no point [{shape}, {node}]")));
            }
        }
        let mut scene = Scene::new(&r.glyph.name, &r.master.id, &layer);
        scene.locked = r.glyph.info.locked;
        let selection = Selection::from_items(points.into_iter().map(|(shape, node)| Item::Point(shape, node)));
        list.extend(node_roles(&scene, &selection, power, MAX_LABELS).iter().map(role_json));
    }
    Ok(json!({
        "glyph": r.glyph.name,
        "layer": r.layer.id,
        "master": r.master.id,
        "side": if t.side == LayerSide::Background { "background" } else { "foreground" },
        "width": layer.width,
        "aids": list,
    }))
}

/// The `[shape, node]` pairs of `nudgeRoles.points`, when `nudgeRoles` is given.
fn role_points(p: &Params) -> Result<Option<Vec<(usize, usize)>>> {
    let Some(value) = p.get("nudgeRoles").filter(|v| !v.is_null()) else { return Ok(None) };
    let bad = || p.bad("`nudgeRoles` must be {points: [[shape, node]]}");
    let object = value.as_object().ok_or_else(bad)?;
    if object.keys().any(|k| k != "points") {
        return Err(bad());
    }
    let points = object.get("points").and_then(Value::as_array).ok_or_else(bad)?;
    if points.len() > MAX_ROLE_POINTS {
        return Err(p.bad(format!("`nudgeRoles.points` names {} points; at most {MAX_ROLE_POINTS}", points.len())));
    }
    let index = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
    points
        .iter()
        .map(|pair| match pair.as_array().map(Vec::as_slice) {
            Some([shape, node]) => Ok((index(shape).ok_or_else(bad)?, index(node).ok_or_else(bad)?)),
            _ => Err(bad()),
        })
        .collect::<Result<_>>()
        .map(Some)
}

fn axis_name(a: Axis) -> &'static str {
    match a {
        Axis::X => "x",
        Axis::Y => "y",
        Axis::Both => "both",
    }
}

fn role_json(r: &NodeRole) -> Value {
    let role = match r.role {
        NudgeRole::Moved => "moved",
        NudgeRole::Servant(Axis::X) => "xServant",
        NudgeRole::Servant(Axis::Y) => "yServant",
        NudgeRole::Servant(Axis::Both) => "both",
        NudgeRole::Static => "static",
    };
    json!({"kind": "nudgeRole", "shape": r.shape, "node": r.node, "at": pt(r.at), "role": role, "declared": r.declared.map(axis_name)})
}

fn aid_json(a: &Aid) -> Value {
    match a {
        Aid::Tunni { shape, segment, from, to, point } => {
            json!({"kind": "tunni", "shape": shape, "segment": segment, "from": pt(*from), "to": pt(*to), "point": point.map(pt)})
        }
        Aid::Tension { shape, segment, at, percent } => {
            json!({"kind": "tension", "shape": shape, "segment": segment, "at": pt(*at), "percent": percent})
        }
        Aid::Length { shape, segment, at, value } => json!({"kind": "length", "shape": shape, "segment": segment, "at": pt(*at), "value": value}),
        Aid::Index { kind, at, text } => json!({"kind": "index", "what": kind.name(), "at": pt(*at), "text": text}),
        Aid::Comb { shape, teeth, steps } => json!({
            "kind": "comb",
            "shape": shape,
            "teeth": teeth.iter().map(|t| json!({"segment": t.segment, "on": pt(t.on), "tip": pt(t.tip), "curvature": t.curvature})).collect::<Vec<_>>(),
            "steps": steps.iter().map(|t| json!({"segment": t.segment, "at": pt(t.at), "before": t.before, "after": t.after})).collect::<Vec<_>>(),
        }),
        Aid::Beam { y, left, right } => json!({"kind": "beam", "y": y, "left": left, "right": right}),
    }
}
