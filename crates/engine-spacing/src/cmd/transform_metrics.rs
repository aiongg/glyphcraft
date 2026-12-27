//! Part of `cmd::transform_metrics`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::transform_metrics::*;

use std::collections::HashMap;

use glyphcraft_model::guide_follow::BothGuides;
use glyphcraft_model::{Glyph, Layer, Shape, Transform};
use glyphcraft_spacing::{SIDEBEARING_RANGE, WIDTH_RANGE};
use serde_json::{Value, json};

use super::common::{each_layer, grid, scope};
use super::*;
use crate::params::{Params, TargetKind};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.transformMetrics",
            "Transform Metrics",
            ["Glyph"],
            None,
            "{glyph: name | glyphs: [names], layer?: id | layers?: [ids] (default: the first master's layer), width?: number (0 to 65535), onBothSides?: bool = false, lsb?: number, rsb?: number, relative?: bool = false} with `width`, give every layer that advance width: the outline keeps its coordinates, or with `onBothSides` it moves by half the change, so both sidebearings share it. Without `width`, set the sidebearings given (`lsb`, `rsb` or both, from -32768 to 32767): `relative` adds them to the current ones, otherwise they replace them. `width` does not combine with `lsb` or `rsb`. The outline, components, anchors, guides, annotations, image and background move together; shifts and new widths are rounded to the grid. A component whose base glyph is changed too does not move twice. A layer without an outline has no sidebearings and is skipped in sidebearing mode → {glyphs: [names], skipped: [{glyph, layer?, reason}], mode: \"width\" | \"sidebearings\"}",
            has_doc,
            transform_metrics
        )
        .targets(&[TargetKind::Glyphs, TargetKind::Layer]),
    ]
}

fn read_mode(p: &Params) -> Result<Mode> {
    let (lsb, rsb) = (p.opt_f64("lsb")?, p.opt_f64("rsb")?);
    let both = p.bool_or("onBothSides", false)?;
    let relative = p.bool_or("relative", false)?;
    if let Some(width) = p.opt_f64("width")? {
        if lsb.is_some() || rsb.is_some() {
            return Err(p.bad("`width` does not combine with `lsb` or `rsb`: give `width` to set the width, or leave it out to set sidebearings"));
        }
        if !WIDTH_RANGE.contains(&width) {
            return Err(p.bad(format!("`width` must be between 0 and 65535, got {width}")));
        }
        return Ok(Mode::Width { width: Shift { value: width, relative: false }, both });
    }
    if lsb.is_none() && rsb.is_none() {
        return Err(p.bad("give `width`, or `lsb` and/or `rsb`"));
    }
    for (key, value) in [("lsb", lsb), ("rsb", rsb)] {
        if let Some(v) = value
            && !SIDEBEARING_RANGE.contains(&v)
        {
            return Err(p.bad(format!("`{key}` must be between -32768 and 32767, got {v}")));
        }
    }
    let shift = |value: f64| Shift { value, relative };
    Ok(Mode::Sides { lsb: lsb.map(shift), rsb: rsb.map(shift) })
}

fn transform_metrics(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.transformMetrics", v)?;
    let mode = read_mode(&p)?;
    let font = s.font()?;
    let scope = scope(&p, font)?;
    let step = grid(font);
    let mut shifts = Shifts::default();
    let mut plans: HashMap<(String, String), std::result::Result<Change, String>> = HashMap::new();
    for name in &scope.glyphs {
        // A locked glyph is refused or skipped whatever its metrics would be.
        let Some(glyph) = font.glyph(name).filter(|g| !g.info.locked) else { continue };
        for layer in glyph.layers.iter().filter(|l| scope.layers.contains(&l.id)) {
            let change = plan(&p, font, glyph, layer, mode, step)?;
            if let Ok(change) = &change {
                shifts.add(name, &layer.id, change.dx);
            }
            plans.insert((name.clone(), layer.id.clone()), change);
        }
    }
    let mut corrections: HashMap<(String, String), Corrections> = HashMap::new();
    if !shifts.0.is_empty() {
        for (name, id) in plans.keys() {
            let Some(layer) = font.glyph(name).and_then(|g| g.layers.iter().find(|l| l.id == *id)) else { continue };
            corrections.insert((name.clone(), id.clone()), shifts.corrections(font, layer));
        }
    }
    let none = Corrections::default();
    let out = s.edit("Transform Metrics", |font| {
        let both = BothGuides::of(font);
        each_layer(font, &scope, "glyph.transformMetrics", |glyph, layer| {
            let key = (glyph.to_string(), layer.id.clone());
            match plans.get(&key) {
                Some(Ok(change)) => Ok(change_layer(layer, *change, corrections.get(&key).unwrap_or(&none), both).err()),
                Some(Err(reason)) => Ok(Some(reason.clone())),
                None => Ok(Some("the layer was not measured".into())),
            }
        })
    })?;
    let mut v = out.to_json();
    if let Some(o) = v.as_object_mut() {
        o.insert("mode".into(), json!(if matches!(mode, Mode::Width { .. }) { "width" } else { "sidebearings" }));
    }
    Ok(v)
}
