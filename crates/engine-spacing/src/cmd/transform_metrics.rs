//! Part of `cmd::transform_metrics`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::transform_metrics::*;

use std::collections::{HashMap, HashSet};

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::BothGuides;
use glyphcraft_model::{Font, Glyph, Layer};
use glyphcraft_spacing::{Field, SIDEBEARING_RANGE, WIDTH_RANGE, derives_metrics, effective_key, metrics_source};
use serde_json::{Value, json};

use super::common::{Scope, each_layer, grid, scope};
use super::hold_parts::hold_parts;
use super::*;
use crate::params::{Params, TargetKind};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.transformMetrics",
            "Transform Metrics",
            ["Glyph"],
            None,
            "{glyph: name | glyphs: [names], layer?: id | layers?: [ids] (default: the first master's layer), width?: number (0 to 65535; with `relative`, -65535 to 65535), onBothSides?: bool = false, difference?: 'right' (default) | 'left' | 'both' (with `width`), lsb?: number, rsb?: number, relative?: bool = false, keepLinked?: bool = false, keepComposites?: bool = false} with `width`, give every layer that advance width: the outline keeps its coordinates, or with `onBothSides` it moves by half the change, so both sidebearings share it. `difference` names the side that takes the change instead: `both` is `onBothSides`, and `left` moves the outline by all of it. With `relative` the width is an amount added to each layer's own. Without `width`, set the sidebearings given (`lsb`, `rsb` or both, from -32768 to 32767): `relative` adds them to the current ones, otherwise they replace them. `width` does not combine with `lsb` or `rsb`. The outline, components, anchors, guides, annotations, image and background move together; shifts and new widths are rounded to the grid. A component whose base glyph is changed too does not move twice. With `keepComposites`, every component placed by hand that shows a changed glyph is moved back by as much, so that the glyphs holding them keep their drawing. Glyphs of width 0, such as combining marks, are skipped unless all the glyphs given are. A layer without an outline has no sidebearings and is skipped in sidebearing mode. With `keepLinked`, so is a layer whose width or a side that would change has a metrics key, one that takes its metrics from its components by automatic alignment, and one of a master that takes its widths from another → {glyphs: [names], skipped: [{glyph, layer?, reason}], mode: \"width\" | \"sidebearings\"}",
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
        let least = if relative { -WIDTH_RANGE.end() } else { *WIDTH_RANGE.start() };
        if !(least..=*WIDTH_RANGE.end()).contains(&width) {
            return Err(p.bad(format!("`width` must be between {least} and 65535, got {width}")));
        }
        let difference = match p.opt_str("difference")? {
            None if both => Difference::Both,
            None | Some("right") if !both => Difference::Right,
            Some("left") if !both => Difference::Left,
            Some("both") => Difference::Both,
            Some("left" | "right") => return Err(p.bad("`onBothSides` does not combine with another `difference`")),
            other => return Err(p.bad(format!("`difference` must be right, left or both, got `{}`", other.unwrap_or("")))),
        };
        return Ok(Mode::Width { width: Shift { value: width, relative }, difference });
    }
    if p.get("difference").is_some() {
        return Err(p.bad("`difference` says where the change of a `width` goes: give it with `width`"));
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

/// Why `keepLinked` leaves the layer alone: something else sets a metric the change is about.
fn linked(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer, mode: Mode) -> Option<&'static str> {
    if derives_metrics(font, data, glyph, layer) {
        return Some("automatic alignment sets its metrics");
    }
    if metrics_source(font, &layer.id).is_some_and(|source| source.id != layer.id) {
        return Some("its master takes its widths from another one");
    }
    let has_key = |field| effective_key(glyph, layer, field).is_some();
    let (left, right) = match mode {
        Mode::Width { difference, .. } => (difference != Difference::Right, difference != Difference::Left),
        Mode::Sides { lsb, rsb } => (lsb.is_some(), rsb.is_some()),
    };
    if has_key(Field::Width) {
        Some("its width has a metrics key")
    } else if (left && has_key(Field::Left)) || (right && has_key(Field::Right)) {
        Some("a sidebearing has a metrics key")
    } else {
        None
    }
}

/// The glyphs of `scope` whose layers all have the width 0, as combining marks have, when it holds others too: a width would
/// push the letters around an accent apart.
fn without_width<'a>(font: &Font, scope: &'a Scope) -> HashSet<&'a str> {
    let has_none = |name: &&String| {
        font.glyph(name).is_some_and(|glyph| {
            let mut widths = glyph.layers.iter().filter(|layer| scope.layers.contains(&layer.id)).map(|layer| layer.width).peekable();
            widths.peek().is_some() && widths.all(|width| width == 0.0)
        })
    };
    let marks: HashSet<&str> = scope.glyphs.iter().filter(has_none).map(String::as_str).collect();
    if scope.glyphs.iter().all(|name| marks.contains(name.as_str())) { HashSet::new() } else { marks }
}

fn transform_metrics(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.transformMetrics", v)?;
    let mode = read_mode(&p)?;
    let keep_linked = p.bool_or("keepLinked", false)?;
    let keep_composites = p.bool_or("keepComposites", false)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let scope = scope(&p, font)?;
    let step = grid(font);
    let marks = without_width(font, &scope);
    let mut shifts = Shifts::default();
    let mut plans: HashMap<(String, String), std::result::Result<Change, String>> = HashMap::new();
    for name in &scope.glyphs {
        // A locked glyph is refused or skipped whatever its metrics would be.
        let Some(glyph) = font.glyph(name).filter(|g| !g.info.locked) else { continue };
        for layer in glyph.layers.iter().filter(|l| scope.layers.contains(&l.id)) {
            let kept = if marks.contains(name.as_str()) {
                Some("its width is 0")
            } else if keep_linked {
                linked(font, &data, glyph, layer, mode)
            } else {
                None
            };
            let change = match kept {
                Some(why) => Err(why.to_owned()),
                None => plan(&p, font, glyph, layer, mode, step)?,
            };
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
            let own = shifts.corrections(font, layer);
            corrections.insert((name.clone(), id.clone()), if keep_composites { own.of_background() } else { own });
        }
    }
    let none = Corrections::default();
    let out = s.edit("Transform Metrics", |font| {
        let both = BothGuides::of(font);
        let out = each_layer(font, &scope, "glyph.transformMetrics", |glyph, layer| {
            let key = (glyph.to_string(), layer.id.clone());
            match plans.get(&key) {
                Some(Ok(change)) => Ok(change_layer(layer, *change, corrections.get(&key).unwrap_or(&none), both).err()),
                Some(Err(reason)) => Ok(Some(reason.clone())),
                None => Ok(Some("the layer was not measured".into())),
            }
        })?;
        for (glyph, layers) in &shifts.0 {
            for (layer, dx) in layers {
                let mut g = font.glyph_mut(glyph)?;
                super::shared::move_color_layers(&mut g, layer, *dx, true, both).map_err(|e| p.bad(format!("glyph `{glyph}`: {e}")))?;
            }
        }
        if keep_composites {
            for (glyph, layers) in &shifts.0 {
                for (layer, dx) in layers {
                    hold_parts(font, &data, glyph, layer, *dx).map_err(|e| p.bad(e))?;
                }
            }
        }
        Ok(out)
    })?;
    let mut v = out.to_json();
    if let Some(o) = v.as_object_mut() {
        o.insert("mode".into(), json!(if matches!(mode, Mode::Width { .. }) { "width" } else { "sidebearings" }));
    }
    Ok(v)
}
