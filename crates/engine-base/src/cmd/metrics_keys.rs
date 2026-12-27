//! Part of `cmd::metrics_keys`: what more than one area uses of it.

use std::cell::OnceCell;

use glyphcraft_interp::instance::{InterpOptions, ModelKind, interpolate_layer_in};
use glyphcraft_interp::{Designspace, GlyphSources, Location};
use glyphcraft_model::{Font, Glyph, Layer, Master};
use glyphcraft_spacing::{EvalError, Field, Key, KeyError, LayerAt, Scope, effective_key, glyph_metric, parse_stored};
use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;
use crate::prelude::*;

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
