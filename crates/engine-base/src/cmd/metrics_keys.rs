//! Part of `cmd::metrics_keys`: what more than one area uses of it.

use std::cell::OnceCell;

use glyphcraft_interp::instance::{InterpOptions, ModelKind, interpolate_layer_in};
use glyphcraft_interp::{Designspace, GlyphSources, Location};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::{BothGuides, follow_width};
use glyphcraft_model::{Font, Glyph, Layer, Master};
use glyphcraft_spacing::{EvalError, Field, Key, KeyError, LayerAt, Scope, Slot, WIDTH_RANGE, effective_key, glyph_metric, parse_stored};
use serde_json::{Value, json};

use super::hold_parts::hold_parts;
use super::*;
use crate::EngineError;
use crate::params::Params;

/// Interpolates a referenced glyph at an intermediate layer's location, as an instance would. The
/// designspace is built from the first font asked about, on the first call: keep one only while
/// the font's axes, masters and info stay.
#[derive(Default)]
pub struct KeyInterp {
    designspace: OnceCell<std::result::Result<Designspace, String>>,
}

impl LayerAt for KeyInterp {
    fn layer_at(&self, font: &Font, glyph: &Glyph, location: &[f64]) -> std::result::Result<Layer, String> {
        // A discrete axis gives each location its own sub-space.
        let own = glyphcraft_interp::regions::has_discrete_axes(font)
            .then(|| Designspace::for_static(font, location).map(|(ds, _)| ds).map_err(|e| e.to_string()))
            .transpose()?;
        let ds = match &own {
            Some(ds) => ds,
            None => self
                .designspace
                .get_or_init(|| Designspace::for_static(font, &[]).map(|(ds, _)| ds).map_err(|e| e.to_string()))
                .as_ref()
                .map_err(Clone::clone)?,
        };
        // As an instance: a glyph the master the model starts from lacks starts from the declared origin.
        let declared;
        let ds = if ds.origin().is_some_and(|m| glyph.layer(&m.id).is_none()) {
            declared = Designspace::for_discrete(font, location).map_err(|e| e.to_string())?;
            &declared
        } else {
            ds
        };
        let at: Option<Vec<f64>> = ds.axes().iter().map(|a| location.get(a.font_axis).copied()).collect();
        let at = Location(at.ok_or("the location has no value on an axis that interpolates")?);
        let sources = GlyphSources::of(font, ds, &glyph.name).map_err(|e| e.to_string())?;
        let model = if font.info.settings.font_type.as_deref() == Some("variable") { ModelKind::Variable } else { ModelKind::Default };
        interpolate_layer_in(font, ds, &sources, &at, &InterpOptions { model, ..InterpOptions::default() }).map_err(|e| e.to_string())
    }
}

/// `glyph` and `layer?`, checked against `font`.
pub fn glyph_layer<'f>(p: &Params, font: &'f Font) -> Result<(&'f Glyph, &'f Layer)> {
    let name = p.str("glyph")?;
    let g = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
    let id = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    let id = super::shared::color_layer_master(g, &id).map_or(id.clone(), str::to_owned);
    let l = g.layers.iter().find(|l| l.id == id).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{id}`")))?;
    Ok((g, l))
}

/// The metrics key that applies to `f` of the layer, read, and the text its field shows: `==…`
/// for the layer's own key, the stored text when it cannot be read.
pub fn shown_key(font: &Font, g: &Glyph, l: &Layer, f: Field) -> Option<(Scope, std::result::Result<Key, KeyError>, String)> {
    effective_key(g, l, f).map(|(scope, text)| {
        let parsed = parse_stored(text, scope, f, |n| font.glyph(n).is_some());
        let shown = match (&parsed, scope) {
            (Ok(k), _) => k.display(),
            (Err(_), Scope::Local) => format!("=={}", text.trim_start_matches('=')),
            (Err(_), Scope::Glyph) => text.to_string(),
        };
        (scope, parsed, shown)
    })
}

/// The master `master` takes its metrics from, when that is another master.
pub fn linked_to<'f>(font: &'f Font, master: &str) -> Option<&'f Master> {
    glyphcraft_spacing::metrics_source(font, master).filter(|m| m.id != master)
}

pub fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::Glyph => "glyph",
        Scope::Local => "local",
    }
}

// ── Applying a value ────────────────────────────────────────────────────────────────────────────

/// What setting one metric does to a layer.
enum Change {
    /// Move everything sideways by `dx` and add it to the width.
    Left(f64),
    Width(f64),
    /// The vertical origin and the vertical width.
    Vertical {
        origin: Option<f64>,
        width: f64,
    },
    /// The vertical origin alone: the vertical box moves and keeps its height.
    Origin(f64),
    /// The sidebearing `field` by `delta`, the outline moving inside a width that stays.
    InWidth {
        field: Field,
        delta: f64,
    },
}

/// How to bring `field` of `layer` from `actual` to `value`.
fn plan(font: &Font, glyph: &Glyph, layer: &Layer, field: Field, value: f64, actual: f64) -> std::result::Result<Change, String> {
    let delta = value - actual;
    if glyphcraft_spacing::centres_in_width(font, glyph, layer, field) {
        return Ok(Change::InWidth { field, delta });
    }
    let width = |w: f64| {
        if WIDTH_RANGE.contains(&w) { Ok(w) } else { Err(format!("the width would be {w}, outside 0 to 65535")) }
    };
    match field {
        Field::Left => {
            width(layer.width + delta)?;
            Ok(Change::Left(delta))
        }
        Field::Right => Ok(Change::Width(width(layer.width + delta)?)),
        Field::Width => Ok(Change::Width(width(value)?)),
        Field::Top | Field::Bottom => {
            let m = |f: Field| glyph_metric(font, glyph, layer, f).ok().flatten();
            let bounds = glyphcraft_spacing::measure::glyph_bounds(font, glyph, layer).ok().flatten();
            let (Some(top), Some(bottom), Some(b)) = (m(Field::Top), m(Field::Bottom), bounds) else {
                return Err("the layer is empty, so it has no sidebearing".into());
            };
            let current = top + bottom + (b.y1 - b.y0);
            let vertical = current + delta;
            if !WIDTH_RANGE.contains(&vertical) {
                return Err(format!("the vertical width would be {vertical}, outside 0 to 65535"));
            }
            let origin = match field {
                Field::Top => Some(layer.info.vert_origin.unwrap_or(0.0) - delta),
                _ => layer.info.vert_origin,
            };
            Ok(Change::Vertical { origin, width: vertical })
        }
        Field::VertWidth => {
            if !WIDTH_RANGE.contains(&value) {
                return Err(format!("the vertical width would be {value}, outside 0 to 65535"));
            }
            Ok(Change::Vertical { origin: layer.info.vert_origin, width: value })
        }
        Field::VertOrigin => Ok(Change::Origin(value)),
    }
}

fn apply(layer: &mut Layer, change: &Change, both: BothGuides) -> std::result::Result<(), String> {
    match *change {
        Change::Left(dx) => {
            super::shared::shift_with_right_edge(layer, dx, both)?;
            layer.width += dx;
        }
        Change::Width(w) => {
            let before = layer.width;
            layer.width = w;
            follow_width(layer, before, both);
        }
        Change::Vertical { origin, width } => {
            if layer.info.vert_origin != origin {
                layer.info.vert_origin = origin;
            }
            layer.info.vert_width = Some(width);
        }
        Change::Origin(origin) => layer.info.vert_origin = Some(origin),
        Change::InWidth { field, delta } => super::spacing::move_in_width(layer, field, delta, both)?,
    }
    Ok(())
}

/// Sets one metric to its key's value; with `keep`, glyphs that hold a shape of this one keep their drawing
/// ([`hold_parts`]). `Ok(None)`: no key applies, or the metric is in sync. An error leaves `font` as it was.
pub fn update_slot(font: &mut Font, data: &GlyphData, slot: &Slot, keep: bool) -> std::result::Result<Option<(f64, f64)>, String> {
    let value = match glyphcraft_spacing::evaluate_with(font, data, Some(&KeyInterp::default()), &slot.glyph, &slot.layer, slot.field) {
        Ok(Some(v)) => v,
        Ok(None) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let glyph = font.glyph(&slot.glyph).ok_or_else(|| format!("there is no glyph `{}`", slot.glyph))?;
    let layer = glyph.layers.iter().find(|l| l.id == slot.layer).ok_or_else(|| format!("glyph `{}` has no layer `{}`", slot.glyph, slot.layer))?;
    let actual = match glyph_metric(font, glyph, layer, slot.field) {
        Ok(Some(a)) => a,
        Ok(None) => return Err("the layer is empty, so it has no sidebearing".into()),
        Err(e) => return Err(e.to_string()),
    };
    if glyphcraft_spacing::round_half_up(actual) == value {
        return Ok(None);
    }
    let change = plan(font, glyph, layer, slot.field, value, actual)?;
    let moved = match change {
        Change::Left(dx) => dx,
        Change::InWidth { field: Field::Left, delta } => delta,
        Change::InWidth { field: Field::Right, delta } => -delta,
        _ => 0.0,
    };
    let both = BothGuides::of(font);
    let before = (keep && moved != 0.0).then(|| font.clone());
    let mut g = font.glyph_mut(&slot.glyph).map_err(|e| e.to_string())?;
    let layer = g.layers.iter_mut().find(|l| l.id == slot.layer).ok_or_else(|| format!("glyph `{}` has no layer `{}`", slot.glyph, slot.layer))?;
    apply(layer, &change, both)?;
    super::shared::move_color_layers(&mut g, &slot.layer, moved, matches!(change, Change::Left(_)), both)?;
    drop(g);
    if let Some(before) = before
        && let Err(e) = hold_parts(font, data, &slot.glyph, &slot.layer, moved)
    {
        *font = before;
        return Err(e);
    }
    Ok(Some((actual, value)))
}

/// [`update_slot`] for each of `slots`, the ones other keys read first, with the composites that follow aligned wherever a
/// later key reads one. `told` hears what became of each. The composites that follow the last ones are the caller's.
pub fn update_slots(
    font: &mut Font,
    data: &GlyphData,
    slots: &[Slot],
    keep: bool,
    mut told: impl FnMut(&Slot, std::result::Result<Option<(f64, f64)>, String>),
) -> std::result::Result<(), glyphcraft_components::ComponentsError> {
    let batches = glyphcraft_spacing::update_batches_with(font, data, slots, Some(&KeyInterp::default()));
    let mut aligned = font.clone();
    for (n, batch) in batches.iter().enumerate() {
        // The keys of a later batch read composites that follow what the batches before it changed.
        if n > 0 {
            *font = glyphcraft_components::expressions::follow_changes(&aligned, font.clone(), data)?;
            aligned = font.clone();
        }
        for slot in batch {
            told(slot, update_slot(font, data, slot, keep));
        }
    }
    Ok(())
}

/// Sets `field` to the value of the glyph's key in the drawings of `glyph` besides `layer` that the key counts for: the other
/// masters and the layers with attributes. Where the key has no value the metric stays.
pub(super) fn set_in_others(font: &mut Font, data: &GlyphData, glyph: &str, layer: &str, field: Field, keep: bool) {
    let Some(g) = font.glyph(glyph) else { return };
    let counts = |l: &&Layer| {
        l.id != layer
            && (l.is_master_layer() || !l.info.attrs.is_empty())
            && linked_to(font, &l.master).is_none()
            && effective_key(g, l, field).is_some_and(|(scope, _)| scope == Scope::Glyph)
            && !glyphcraft_spacing::derived_field(font, data, g, l, field)
    };
    let slots: Vec<Slot> = g.layers.iter().filter(counts).map(|l| Slot { glyph: glyph.to_string(), layer: l.id.clone(), field }).collect();
    for slot in slots {
        let _ = update_slot(font, data, &slot, keep);
    }
}

/// Brings the metrics of a drawing just made for the master `master` in line with their keys, in every glyph; those that
/// hold a shape of a changed one keep their drawing. The new master is good without it, so what keeps the keys from being
/// applied comes back as a warning. A master that takes its metrics from another one has none of its own to set.
pub fn settle_new(s: &mut Session, master: &str) -> Result<Option<String>> {
    if linked_to(s.font()?, master).is_some() {
        return Ok(None);
    }
    match s.execute("glyph.updateMetrics", &json!({"layer": master, "keepComposites": true})) {
        Ok(_) => Ok(None),
        Err(EngineError::Cancelled) => Err(EngineError::Cancelled),
        Err(e) => Ok(Some(format!("the metrics keys were not applied in the new master: {e}"))),
    }
}

// ── Queries ─────────────────────────────────────────────────────────────────────────────────────

pub fn get_metrics(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("spacing.getMetrics", v)?;
    let font = s.font()?;
    let (g, l) = glyph_layer(&p, font)?;
    let measured = |f: Field| glyph_metric(font, g, l, f).map_err(|e| p.bad(e.to_string()));
    let mut out = serde_json::Map::new();
    let mut keys = serde_json::Map::new();
    let interp = KeyInterp::default();
    let data = s.glyph_data()?;
    let aligned = glyphcraft_spacing::derives_metrics(font, &data, g, l);
    let is_derived = |f: Field| aligned && glyphcraft_spacing::aligned::is_derived_field(f);
    for f in Field::ALL {
        let actual = measured(f)?;
        out.insert(f.name().into(), json!(actual));
        let entry = shown_key(font, g, l, f).map(|(scope, parsed, shown)| {
            // Alignment sets a derived field, an offset key's amount included.
            if is_derived(f) {
                return json!({"key": shown, "scope": scope_name(scope), "value": actual, "inSync": true, "error": null});
            }
            let value = parsed
                .map_err(EvalError::from)
                .and_then(|k| glyphcraft_spacing::evaluate_key_with(font, &data, Some(&interp), &g.name, &l.id, f, &k));
            let (value, error) = match value {
                Ok(v) => (Some(v), None),
                Err(e) => (None, Some(e.to_string())),
            };
            let in_sync = glyphcraft_spacing::in_sync_with(font, &data, Some(&interp), g, l, f);
            json!({"key": shown, "scope": scope_name(scope), "value": value, "inSync": in_sync, "error": error})
        });
        keys.insert(f.name().into(), entry.unwrap_or(Value::Null));
    }
    out.insert("glyph".into(), json!(g.name));
    out.insert("layer".into(), json!(l.id));
    out.insert("master".into(), json!(l.master));
    out.insert("linkedTo".into(), json!(linked_to(font, &l.master).map(|m| m.id.clone())));
    out.insert("keys".into(), Value::Object(keys));
    let derived: Vec<&str> = Field::ALL.iter().filter(|&&f| is_derived(f)).map(|f| f.name()).collect();
    out.insert("derived".into(), json!(derived));
    Ok(Value::Object(out))
}
