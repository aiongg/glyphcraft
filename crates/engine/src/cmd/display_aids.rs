//! `layer.displayAids`: the display aids the canvas draws in front of a layer's outline (Tunni lines, handle
//! tension, curve lengths, index numbers, the metrics beam and the curvature comb) as data. The window's overlay
//! calls the same `glyphcraft_tools::aids::layer_aids`.

use glyphcraft_geom::Point;
use glyphcraft_model::LayerSide;
use glyphcraft_tools::aids::{Aid, AidSet, Indexes, layer_aids};
use serde_json::{Value, json};

use super::layer_display::display;
use super::*;
use crate::params::{Params, TargetKind, Targets};

/// Most aid names in one request.
const MAX_AID_NAMES: usize = 32;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "layer.displayAids",
            "Describe Display Aids",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", aids: [\"tunni\" | \"tension\" | \"length\" | \"indexes\" | \"indexes.contours\" | \"indexes.segments\" | \"indexes.points\" | \"indexes.components\" | \"indexes.anchors\" | \"curvature\" | \"beam\"], combScale?: tooth length per unit of curvature (default 10000), beamY?: beam height (default 0)} → {glyph, layer, master, side, width, aids: [{kind: \"tunni\", shape, segment, from: [x, y], to: [x, y], point: null | [x, y]} | {kind: \"tension\", shape, segment, at, percent} | {kind: \"length\", shape, segment, at, value} | {kind: \"index\", what: \"contour\" | \"segment\" | \"point\" | \"component\" | \"anchor\", at, text} | {kind: \"comb\", shape, teeth: [{segment, on, tip, curvature}], steps: [{segment, at, before, after}]} | {kind: \"beam\", y, left: null | number, right: null | number}]}",
            has_doc,
            layer_display_aids
        )
        .targets(&[TargetKind::Layer]),
    ]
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
    let names = p.strings("aids")?;
    if names.len() > MAX_AID_NAMES {
        return Err(p.bad(format!("`aids` names {} aids; at most {MAX_AID_NAMES}", names.len())));
    }
    let comb_scale = p.opt_f64("combScale")?;
    let beam_y = p.opt_f64("beamY")?.unwrap_or(0.0);
    if !beam_y.is_finite() || comb_scale.is_some_and(|c| !c.is_finite()) {
        return Err(p.bad("`beamY` and `combScale` must be finite"));
    }
    let mut set = AidSet::default();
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
            "beam" => set.beam = Some(beam_y),
            other => return Err(p.bad(format!("`aids` names `{other}`, which is not an aid"))),
        }
    }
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
    Ok(json!({
        "glyph": r.glyph.name,
        "layer": r.layer.id,
        "master": r.master.id,
        "side": if t.side == LayerSide::Background { "background" } else { "foreground" },
        "width": layer.width,
        "aids": aids.iter().map(aid_json).collect::<Vec<_>>(),
    }))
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
