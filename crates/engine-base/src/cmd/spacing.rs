//! Spacing: the five metric setters (a number or a metrics key, as typed into the Info box) and
//! the twelve spacing shortcuts of the Text tool, which act on the top and bottom sidebearings in
//! top-to-bottom text. The vertical width and origin setters (`cmd/vertical_metrics.rs`) share
//! [`set_metric`]. Behaviour notes: `docs/spec/08-spacing-kerning.md`
//! § 1 and § 2.

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::follow_width;
use glyphcraft_model::{Font, Glyph, Layer, MAX_COORDINATE, MetricsKeys};
use glyphcraft_spacing::{self as spacing, Entry, Field, Key, Scope, WIDTH_RANGE};
use serde_json::{Map, Value, json};

use super::common::in_range;
use super::hold_parts::hold_parts;
use super::shared::{color_layer_master, move_color_layers, shift_layer, shift_with_right_edge};
use super::*;
use crate::params::Params;

pub fn set_metric(s: &mut Session, v: &Value, id: &'static str, label: &str, field: Field) -> Result<Value> {
    let p = Params::new(id, v)?;
    let font = s.font()?;
    let names = glyph_names(&p, font)?;
    let layer = layer_id(&p, font)?;
    let entry = match p.get("value") {
        Some(Value::String(text)) => spacing::parse_field(text, field, |n| font.glyph(n).is_some()).map_err(|e| p.bad(format!("`value`: {e}")))?,
        Some(_) => Entry::Number(p.f64("value")?),
        None => return Err(p.bad("`value` is required")),
    };
    if let Entry::Number(n) = entry {
        check_value(&p, field, n)?;
    }
    let beam = beam_height(&p, field, &entry)?;
    let keep = p.bool_or("keepComposites", false)?;
    let key = match &entry {
        Entry::Key(k) => Some(k),
        Entry::Number(_) => None,
    };
    if let Some(name) = key.and_then(|k| k.glyph()).filter(|name| font.glyph(name).is_none()) {
        return Err(p.bad(format!("there is no glyph `{name}` to link to, so the value and its link stay as they were")));
    }
    let mut values = Map::new();
    let mut changed = Vec::new();
    let mut skipped = Vec::new();
    // A composite placed by hand is measured once its bases stand where they will stay.
    let mut order = if names.len() > 1 { super::autospace::bases_first(font, names.clone()) } else { names.clone() };
    skipped.extend(take_locked(font, &mut order));
    let data = s.glyph_data()?;
    s.edit(label, |font| {
        for name in &order {
            // The width field of a glyph without this master's layer gives it one.
            if field == Field::Width && is_master(font, &layer) && font.glyph(name).is_some_and(|g| !g.layers.iter().any(|l| l.id == layer)) {
                font.glyph_mut(name)?.layers.push(Layer::new(&layer, 0.0));
            }
            let (glyph, l) = find_layer(&p, font, name, &layer)?;
            if spacing::derived_field(font, &data, glyph, l, field) || offset_gives_width_to_alignment(font, &data, glyph, &layer, field, &entry) {
                set_offset(&p, font, name, &layer, field, &entry)?;
                let value = derived_value(font, &data, name, &layer, field);
                values.insert(name.clone(), json!(value));
                changed.push(name.clone());
                continue;
            }
            let current = match beam {
                Some(y) => spacing::glyph_sidebearings_at_height(font, glyph, l, y)
                    .map(|at| at.map(|(left, right)| if field == Field::Left { left } else { right })),
                None => spacing::glyph_metric(font, glyph, l, field),
            };
            let current = current.map_err(|e| p.bad(format!("glyph `{name}`: {e}")))?;
            let Some(current) = current else {
                skipped.push(name.clone());
                continue;
            };
            let target = match &entry {
                // Whole units unless the font has decimals: a sum or a fraction typed into a field comes as any number.
                // A key's value is rounded by its evaluation.
                Entry::Number(n) if super::common::grid(font) >= 1.0 => spacing::round_half_up(*n),
                Entry::Number(n) => *n,
                Entry::Key(k) => {
                    let interp = super::metrics_keys::KeyInterp::default();
                    let value = spacing::evaluate_key_with(font, &data, Some(&interp), name, &layer, field, k);
                    value.map_err(|e| p.bad(format!("`value` in glyph `{name}`: {e}")))?
                }
            };
            let vertical = match field {
                Field::Top | Field::Bottom => vertical_width(font, glyph, l).map_err(|e| p.bad(format!("glyph `{name}`: {e}")))?,
                Field::VertWidth => Some(current),
                Field::Left | Field::Right | Field::Width | Field::VertOrigin => None,
            };
            let shown = spacing::effective_key(glyph, l, field).map(|(scope, _)| scope);
            let centres = key.is_some_and(|k| spacing::key_centres_in_width(glyph, l, field, k));
            let mut gm = font.glyph_mut(name)?;
            let g: &mut Glyph = &mut gm;
            let l = g.layers.iter_mut().find(|l| l.id == layer).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{layer}`")))?;
            let done = if centres { move_in_width(l, field, target - current) } else { apply(l, field, target - current, vertical) };
            done.map_err(|e| p.bad(format!("glyph `{name}`: {e}")))?;
            let moved = match field {
                Field::Left => target - current,
                Field::Right if centres => current - target,
                _ => 0.0,
            };
            move_color_layers(g, &layer, moved, !centres).map_err(|e| p.bad(format!("glyph `{name}`: {e}")))?;
            let l = g.layers.iter_mut().find(|l| l.id == layer).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{layer}`")))?;
            // A new key counts in all masters at once; one that was there already waits in the others for Update Metrics.
            let mut for_all = false;
            match key {
                // A number replaces the key the field shows, wherever it is stored.
                None => match shown {
                    Some(Scope::Local) => *slot(&mut l.info.metrics_keys, field) = None,
                    Some(Scope::Glyph) => *slot(&mut g.info.metrics_keys, field) = None,
                    None => {}
                },
                Some(k) => match k.scope {
                    Scope::Local => *slot(&mut l.info.metrics_keys, field) = Some(k.stored()),
                    Scope::Glyph if shown == Some(Scope::Glyph) && slot(&mut g.info.metrics_keys, field).as_ref() == Some(&k.stored()) => {}
                    Scope::Glyph => {
                        // The layer's own key would hide the new one on this layer.
                        if shown == Some(Scope::Local) {
                            *slot(&mut l.info.metrics_keys, field) = None;
                        }
                        *slot(&mut g.info.metrics_keys, field) = Some(k.stored());
                        for_all = true;
                    }
                },
            }
            drop(gm);
            if keep {
                hold_parts(font, &data, name, &layer, moved).map_err(|e| p.bad(e))?;
            }
            if for_all {
                super::metrics_keys::set_in_others(font, &data, name, &layer, field, keep);
            }
            values.insert(name.clone(), json!(target));
            changed.push(name.clone());
        }
        Ok(())
    })?;
    // Listed as they were named.
    let at: std::collections::HashMap<&str, usize> = names.iter().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
    for list in [&mut changed, &mut skipped] {
        list.sort_by_key(|n: &String| at.get(n.as_str()).copied());
    }
    let mut out = json!({ "glyphs": changed, "layer": layer, "values": values, "skipped": skipped });
    if let (Some(k), Some(o)) = (key, out.as_object_mut()) {
        o.insert("key".into(), json!(k.display()));
    }
    Ok(out)
}

/// Sets `field` of a layer whose metrics automatic alignment derives: only an offset key
/// (`=+N`, `=-N`) on a sidebearing is taken, stored where it was typed for; alignment applies it
/// when the command ends (`Session::realign_after`). A glyph-wide `=+0` or `=-0` removes the
/// field's offset. Anything else is refused, naming the glyph.
fn set_offset(p: &Params, font: &mut Font, name: &str, layer: &str, field: Field, entry: &Entry) -> Result<()> {
    let what = match field {
        Field::Left => "left sidebearing",
        Field::Right => "right sidebearing",
        Field::Width | Field::Top | Field::Bottom | Field::VertWidth | Field::VertOrigin => "width",
    };
    let key = match entry {
        Entry::Key(k) if spacing::is_offset(k, field) => k,
        _ if field == Field::Width => {
            return Err(p.bad(format!(
                "glyph `{name}` is aligned automatically: its width comes from its components; add space with =+N or =-N in a sidebearing field, or disable automatic alignment of its components"
            )));
        }
        _ => {
            return Err(p.bad(format!(
                "glyph `{name}` is aligned automatically: its {what} comes from its components; type =+N or =-N to add to it or take from it, or disable automatic alignment of its components"
            )));
        }
    };
    let mut gm = font.glyph_mut(name)?;
    store_offset(&mut gm, layer, field, key).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{layer}`")))
}

/// Stores the offset `key` in place of the key that `field` shows on `layer`; `None` when `g` has no such layer.
fn store_offset(g: &mut Glyph, layer: &str, field: Field, key: &Key) -> Option<()> {
    let zero = spacing::aligned::offset_amount(key, field) == Some(0.0);
    let l = g.layers.iter_mut().find(|l| l.id == layer)?;
    match key.scope {
        Scope::Local => *slot(&mut l.info.metrics_keys, field) = Some(key.stored()),
        Scope::Glyph => {
            // The layer's own key would hide the glyph's on this layer.
            if slot(&mut l.info.metrics_keys, field).is_some() {
                *slot(&mut l.info.metrics_keys, field) = None;
            }
            *slot(&mut g.info.metrics_keys, field) = if zero { None } else { Some(key.stored()) };
        }
    }
    Some(())
}

/// Whether alignment sets `field` once the offset `entry` has taken the place of the key there: a figure that is alone in its
/// glyph is aligned unless a key such as `=n` gives it a width of its own.
fn offset_gives_width_to_alignment(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &str, field: Field, entry: &Entry) -> bool {
    let Entry::Key(key) = entry else { return false };
    if !spacing::is_offset(key, field) {
        return false;
    }
    let mut then = glyph.clone();
    store_offset(&mut then, layer, field, key).is_some()
        && then.layers.iter().find(|l| l.id == layer).is_some_and(|l| spacing::derived_field(font, data, &then, l, field))
}

/// The value alignment gives `field` of `name`'s layer `layer`; `None` when the components cannot be aligned.
fn derived_value(font: &Font, data: &GlyphData, name: &str, layer: &str, field: Field) -> Option<f64> {
    let derived = glyphcraft_components::metrics::derived_metrics(font, data, name, layer).ok().flatten()?;
    match field {
        Field::Left => derived.lsb,
        Field::Right => derived.rsb,
        Field::Width | Field::Top | Field::Bottom | Field::VertWidth | Field::VertOrigin => Some(derived.width),
    }
}

/// `beam`: the height a left or right sidebearing given as a number is measured at (the metrics
/// beam) instead of the outline's bounds. A layer whose outline does not reach it is skipped.
fn beam_height(p: &Params, field: Field, entry: &Entry) -> Result<Option<f64>> {
    let Some(y) = p.opt_f64("beam")? else { return Ok(None) };
    if !matches!(field, Field::Left | Field::Right) {
        return Err(p.bad("`beam` applies to the left and right sidebearings"));
    }
    if matches!(entry, Entry::Key(_)) {
        return Err(p.bad("`beam` takes a number `value`; a metrics key measures at the bounds"));
    }
    if !in_range(y) {
        return Err(p.bad(format!("`beam` must be a height within ±{MAX_COORDINATE}, got {y}")));
    }
    Ok(Some(y))
}

/// A typed number must lie in the field's range.
fn check_value(p: &Params, field: Field, n: f64) -> Result<()> {
    let range = field.range();
    if range.contains(&n) { Ok(()) } else { Err(p.bad(format!("`value` must be between {} and {}, got {n}", range.start(), range.end()))) }
}

/// The layer's vertical width as its sidebearings measure it: top, bottom and the outline's
/// height. `None` for an empty layer.
fn vertical_width(font: &Font, glyph: &Glyph, layer: &Layer) -> std::result::Result<Option<f64>, spacing::EvalError> {
    let Some(b) = spacing::measure::glyph_bounds(font, glyph, layer)? else { return Ok(None) };
    let top = spacing::glyph_metric(font, glyph, layer, Field::Top)?;
    let bottom = spacing::glyph_metric(font, glyph, layer, Field::Bottom)?;
    Ok(top.zip(bottom).map(|(t, bt)| t + bt + (b.y1 - b.y0)))
}

/// Changes one metric of `layer` by `delta`. A left sidebearing moves the contents and the width
/// with them; a right one moves the width; a top one moves the vertical origin up and lengthens
/// the vertical width; a bottom one or the vertical width itself lengthens the vertical width;
/// the vertical origin moves the vertical box and keeps its height. `vertical` is the current
/// vertical width (needed for top, bottom and the vertical width); `both` is the document's rule.
pub fn apply(layer: &mut Layer, field: Field, delta: f64, vertical: Option<f64>) -> std::result::Result<(), String> {
    if delta == 0.0 {
        return Ok(());
    }
    match field {
        Field::Left => {
            shift_with_right_edge(layer, delta)?;
            set_layer_width(layer, layer.width + delta)
        }
        Field::Right | Field::Width => {
            let before = layer.width;
            set_layer_width(layer, layer.width + delta)?;
            follow_width(layer, before);
            Ok(())
        }
        Field::VertOrigin => set_vert_origin(layer, layer.info.vert_origin.unwrap_or(0.0) + delta),
        Field::Top | Field::Bottom | Field::VertWidth => {
            let vw = vertical.ok_or("the layer is empty, so it has no vertical sidebearings")? + delta;
            if !WIDTH_RANGE.contains(&vw) {
                return Err(format!("the vertical width would be {vw}, outside {} to {}", WIDTH_RANGE.start(), WIDTH_RANGE.end()));
            }
            if field == Field::Top {
                set_vert_origin(layer, layer.info.vert_origin.unwrap_or(0.0) - delta)?;
            }
            layer.info.vert_width = Some(vw);
            Ok(())
        }
    }
}

/// Changes a sidebearing of `layer` by `delta` by moving the outline inside the width, or for the top and bottom ones
/// inside the vertical width, which stays; the opposite sidebearing changes by as much the other way.
pub fn move_in_width(layer: &mut Layer, field: Field, delta: f64) -> std::result::Result<(), String> {
    let origin = layer.info.vert_origin.unwrap_or(0.0);
    match field {
        Field::Left => shift_layer(layer, delta),
        Field::Right => shift_layer(layer, -delta),
        Field::Top => set_vert_origin(layer, origin - delta),
        Field::Bottom => set_vert_origin(layer, origin + delta),
        Field::Width | Field::VertWidth | Field::VertOrigin => Err("only a sidebearing is centered in the width".into()),
    }
}

fn set_vert_origin(layer: &mut Layer, origin: f64) -> std::result::Result<(), String> {
    if !in_range(origin) {
        return Err(format!("the vertical origin would be {origin}, beyond ±{MAX_COORDINATE}"));
    }
    layer.info.vert_origin = Some(origin);
    Ok(())
}

pub fn set_layer_width(layer: &mut Layer, width: f64) -> std::result::Result<(), String> {
    if !WIDTH_RANGE.contains(&width) {
        return Err(format!("the width would be {width}, outside {} to {}", WIDTH_RANGE.start(), WIDTH_RANGE.end()));
    }
    layer.width = width;
    Ok(())
}

/// The stored key of one field.
pub fn slot(keys: &mut MetricsKeys, field: Field) -> &mut Option<String> {
    match field {
        Field::Left => &mut keys.left,
        Field::Right => &mut keys.right,
        Field::Width => &mut keys.width,
        Field::Top => &mut keys.top,
        Field::Bottom => &mut keys.bottom,
        Field::VertWidth => &mut keys.vert_width,
        Field::VertOrigin => &mut keys.vert_origin,
    }
}

// ── Derived metrics ────────────────────────────────────────────────────────────────────────────

pub fn get_derived_metrics(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("spacing.getDerivedMetrics", v)?;
    let font = s.font()?;
    let name = p.str("glyph")?;
    let g = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
    let id = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    let l = g.layers.iter().find(|l| l.id == id).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{id}`")))?;
    let mut out = json!({ "glyph": name, "layer": id, "aligned": false, "width": null, "left": null, "right": null, "offsets": { "left": null, "right": null } });
    if !spacing::derives_metrics(font, &*s.glyph_data()?, g, l) {
        return Ok(out);
    }
    let derived = match glyphcraft_components::metrics::derived_metrics(font, &*s.glyph_data()?, name, &id) {
        Ok(Some(d)) => d,
        Ok(None) => return Ok(out),
        Err(e) => {
            if let Some(o) = out.as_object_mut() {
                o.insert("error".into(), json!(e.to_string()));
            }
            return Ok(out);
        }
    };
    let offset = |field: Field| -> Value {
        spacing::effective_key(g, l, field)
            .and_then(|(scope, text)| spacing::parse_stored(text, scope, field, |n| font.glyph(n).is_some()).ok())
            .filter(|k| spacing::is_offset(k, field))
            .map_or(Value::Null, |k| json!(k.display()))
    };
    out = json!({
        "glyph": name, "layer": id, "aligned": true, "width": derived.width, "left": derived.lsb, "right": derived.rsb,
        "offsets": { "left": offset(Field::Left), "right": offset(Field::Right) },
    });
    Ok(out)
}

// ── Shared ─────────────────────────────────────────────────────────────────────────────────────

/// `glyphs`: required, not empty, every name in the font.
pub fn glyph_names(p: &Params, font: &Font) -> Result<Vec<String>> {
    let names = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    Ok(names)
}

/// Takes the locked glyphs out of `names` and returns their names: `skipped` lists names here.
pub fn take_locked(font: &Font, names: &mut Vec<String>) -> Vec<String> {
    let (locked, rest) = std::mem::take(names).into_iter().partition(|n| font.glyph(n).is_some_and(|g| g.info.locked));
    *names = rest;
    locked
}

fn is_master(font: &Font, id: &str) -> bool {
    font.masters.iter().any(|m| m.id == id)
}

/// `layer`: a layer id, the first master's by default. A color layer of one of `glyphs` stands for its master. A master that shows another master's
/// metrics is refused, naming that master.
pub fn layer_id(p: &Params, font: &Font) -> Result<String> {
    let layer = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    let names = p.opt_glyphs("glyphs", font)?.unwrap_or_default();
    let layer = names.iter().find_map(|n| color_layer_master(font.glyph(n)?, &layer)).map_or(layer.clone(), str::to_owned);
    if let Some(source) = spacing::metrics_source(font, &layer)
        && source.id != layer
    {
        let name = font.masters.iter().find(|m| m.id == layer).map_or(layer.as_str(), |m| font.master_label(m));
        return Err(p.bad(format!("`layer`: master `{name}` takes its widths from master `{}`; edit that master instead", font.master_label(source))));
    }
    Ok(layer)
}

/// Glyph `name` and its layer `layer`.
pub fn find_layer<'f>(p: &Params, font: &'f Font, name: &str, layer: &str) -> Result<(&'f Glyph, &'f Layer)> {
    font.glyph(name)
        .and_then(|g| g.layers.iter().find(|l| l.id == layer).map(|l| (g.as_ref(), l)))
        .ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{layer}`")))
}
