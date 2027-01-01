//! Part of `cmd::metrics_keys`: what more than one area uses of it.

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, Master};
use glyphcraft_spacing::{EvalError, Field, Key, KeyError, Scope, Slot, effective_key, glyph_metric, parse_stored};
use serde_json::{Value, json};

use super::hold_parts::hold_parts;
use super::*;
use crate::EngineError;
use crate::params::Params;

pub use glyphcraft_compile::followers::KeyInterp;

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

/// Sets one metric to its key's value; with `keep`, glyphs that hold a shape of this one keep their drawing
/// ([`hold_parts`]). `Ok(None)`: no key applies, or the metric is in sync. An error leaves `font` as it was.
pub fn update_slot(font: &mut Font, data: &GlyphData, slot: &Slot, keep: bool) -> std::result::Result<Option<(f64, f64)>, String> {
    let Some(step) = glyphcraft_spacing::set::step(font, data, Some(&KeyInterp::default()), slot)? else { return Ok(None) };
    let moved = step.moved();
    let before = (keep && moved != 0.0).then(|| font.clone());
    step.take(font, slot)?;
    if let Some(before) = before
        && let Err(e) = hold_parts(font, data, &slot.glyph, &slot.layer, moved)
    {
        *font = before;
        return Err(e);
    }
    Ok(Some((step.actual, step.value)))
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
            // The command that asked fails then, and nothing of this is kept.
            if crate::work::check().is_err() {
                return Ok(());
            }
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
