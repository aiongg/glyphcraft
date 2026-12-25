//! Metrics keys: evaluating them, listing the ones out of sync, and Update Metrics.
//!
//! The parser, the evaluator and the out-of-sync scan are in `glyphcraft_spacing`; the scan's
//! cache lives on the session ([`SessionSpacingExt::metrics_sync`]). Updating a metric sets it
//! to its key's value the way the setters do: a left sidebearing moves everything drawn in the
//! layer (`shared::shift_with_right_edge`) and keeps the right sidebearing; a right sidebearing or a
//! width moves the right edge; a top sidebearing moves the vertical origin and keeps the bottom one; a
//! bottom sidebearing or a vertical width changes the vertical width; a vertical origin moves the
//! vertical box and keeps its height. `=|` in a sidebearing whose width has a key as well moves the
//! outline to the middle of that width, which stays (`spacing::move_in_width`).
//!
//! A key on an intermediate (brace) layer reads the referenced glyph at that layer's location:
//! its layer there, else the glyph interpolated there ([`KeyInterp`], the `LayerAt` this module
//! hands to `glyphcraft_spacing`).

use std::cell::OnceCell;
use std::collections::HashSet;

use glyphcraft_interp::instance::{InterpOptions, ModelKind, interpolate_layer_in};
use glyphcraft_interp::{Designspace, GlyphSources, Location};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::{BothGuides, follow_width};
use glyphcraft_model::{Font, Glyph, Layer, Master};
use glyphcraft_spacing::{
    EvalError, Field, Finding, Key, KeyError, LayerAt, Problem, Scope, Slot, WIDTH_RANGE, effective_key, glyph_metric, parse_field, parse_stored,
};
use serde_json::{Value, json};

use super::hold_parts::hold_parts;
use super::*;
use crate::EngineError;
use crate::params::{Params, TargetKind};
use crate::prelude::*;

/// Most master ids `spacing.listOutOfSyncMetrics` takes.
const MAX_MASTER_IDS: usize = 1_000;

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

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "spacing.updateMetricsKey",
            "Update Metrics Key",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), field: \"left\" | \"right\" | \"width\" | \"top\" | \"bottom\" | \"vertWidth\" | \"vertOrigin\", keepComposites?: bool (default false)} set that metric of the layer to the value of the metrics key that applies to it (the layer's own key, else the glyph's). With `keepComposites`, components placed by hand that show the glyph are moved back by as much, so that the glyphs holding them keep their drawing. Refused when the field has no key, the key cannot be evaluated, the layer is empty (for a sidebearing), the glyph is locked, or the layer's master takes its metrics from another master. A metric already in sync is left as it is → {glyph, layer, field, value, previous, changed: bool}",
            has_doc,
            update_metrics_key
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "glyph.updateMetrics",
            "Update Metrics",
            ["Glyph"],
            Some("Cmd+Ctrl+M"),
            "{glyphs?: [names] (default: every glyph), layer?: id (default: the first master's layer), keepComposites?: bool (default false)} set every metric of that layer of each glyph that has a metrics key to the key's value, in dependency order, so a chain of keys settles in one run. With `keepComposites`, components placed by hand that show a changed glyph are moved back by as much, so that the glyphs holding them keep their drawing. Keys that cannot be evaluated, empty layers, locked glyphs and glyphs without the layer are skipped and listed. Refused when the layer is a master that takes its metrics from another master → {glyphs: [names changed], updated: [{glyph, layer, field, from, to}], skipped: [{glyph, layer?, field?, reason}]}",
            has_doc,
            update_metrics
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "glyph.updateMetricsForAllMasters",
            "Update Metrics for All Masters",
            ["Glyph"],
            Some("Cmd+Ctrl+Alt+M"),
            "{glyphs?: [names] (default: every glyph), keepComposites?: bool (default false)} Update Metrics on every master layer of each glyph and on its layers with attributes (intermediate, alternate, color, smart), leaving out masters that take their metrics from another master → {glyphs: [names changed], updated: [{glyph, layer, field, from, to}], skipped: [{glyph, layer?, field?, reason}]}",
            has_doc,
            update_metrics_all_masters
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            query "spacing.getMetrics",
            "Get Metrics",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer)} the layer's width and sidebearings (null for a sidebearing of an empty layer), and for each field the metrics key that applies, where it is stored, its value (the metric itself where automatic alignment sets it) and whether the metric matches it, within the tolerance spacing.listOutOfSyncMetrics uses → {glyph, layer, master, linkedTo: master id | null, width, left, right, top, bottom, vertWidth, vertOrigin (the stored values, else the ascender to descender and 0), keys: {left|right|width|top|bottom|vertWidth|vertOrigin: {key (as a field shows it, `==` for a layer's own key), scope: \"glyph\" | \"local\", value: number | null, inSync: bool | null, error: string | null} | null}, derived: [fields that automatic alignment sets on this layer, shown grayed: width, left, right]}",
            has_doc,
            get_metrics
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            query "spacing.evaluateMetricsKey",
            "Evaluate Metrics Key",
            [],
            None,
            "{key: string (a number, a glyph name, `=…` or `==…`; at most 256 bytes), glyph: name, layer?: id (default: the first master's layer), field: \"left\" | \"right\" | \"width\" | \"top\" | \"bottom\" | \"vertWidth\" | \"vertOrigin\"} the value the text gives in that field of the layer, rounded half up for a key, without changing anything. A key that cannot be read names the byte where reading stopped → {value, key: text as a field shows it | null (a plain number), scope: \"glyph\" | \"local\" | null}",
            has_doc,
            evaluate_metrics_key
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            query "spacing.listOutOfSyncMetrics",
            "List Out-of-Sync Metrics",
            [],
            None,
            "{glyphs?: [names] (default: every glyph), masters?: [ids] (default: every master)} every metrics key whose value differs from the layer's metric rounded half up, every key that names a missing glyph and every key that cannot be evaluated, in glyph order. Master layers and layers with attributes are listed; masters that take their metrics from another master are not → {count, findings: [{glyph, layer, master, field, key, scope: \"glyph\" | \"local\", problem: \"outOfSync\" | \"unlinked\" | \"error\", value?, actual?, missing?, message?}]}",
            has_doc,
            list_out_of_sync
        ),
        cmd!(
            query "fields.parseNumber",
            "Parse Number Field Text",
            [],
            None,
            "{text: string} read text typed into a number field: a number, or an arithmetic expression with `+ - * /`, signs and parentheses (`(500-20)/2`; at most 256 bytes and 32 levels deep) → {value: number | null, error?: string (why the text is not a number), text: the number as a field shows it (at most two decimals) | null}",
            always,
            parse_number_text
        ),
        cmd!(
            query "metrics.commitValue",
            "Metrics Field Commit Value",
            [],
            None,
            "{text: string (what was typed into the metric's key-or-number field), glyph: name, layer?: id (default: the first master's layer), field: \"left\" | \"right\" | \"width\" | \"top\" | \"bottom\" | \"vertWidth\" | \"vertOrigin\"} the `value` parameter that committing the text sets for that metric: a number (arithmetic is evaluated), a key (`=H`, `==40`), the metric's current number for an emptied field that held a key (which removes the key), or `=+0` for an emptied field of a metric that automatic alignment derives. Changes nothing → {value: number | string | null (null: nothing to set), shown: the text the field shows now}",
            has_doc,
            commit_value
        )
        .targets(&[TargetKind::Layer]),
    ]
}

// ── Reading parameters ──────────────────────────────────────────────────────────────────────────

fn field(p: &Params) -> Result<Field> {
    let name = p.str("field")?;
    Field::from_name(name).ok_or_else(|| {
        p.bad(format!("`field` must be \"left\", \"right\", \"width\", \"top\", \"bottom\", \"vertWidth\" or \"vertOrigin\", got \"{name}\""))
    })
}

/// `glyph` and `layer?`, checked against `font`.
fn glyph_layer<'f>(p: &Params, font: &'f Font) -> Result<(&'f Glyph, &'f Layer)> {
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
pub(super) fn shown_key(font: &Font, g: &Glyph, l: &Layer, f: Field) -> Option<(Scope, std::result::Result<Key, KeyError>, String)> {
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
fn linked_to<'f>(font: &'f Font, master: &str) -> Option<&'f Master> {
    glyphcraft_spacing::metrics_source(font, master).filter(|m| m.id != master)
}

fn linked_message(font: &Font, master: &str, source: &Master) -> String {
    let name = font.masters.iter().find(|m| m.id == master).map_or(master, |m| font.master_label(m));
    format!("master `{name}` takes its metrics from master `{}`: edit that master instead", font.master_label(source))
}

fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::Glyph => "glyph",
        Scope::Local => "local",
    }
}

/// The layers the out-of-sync scan covers: master layers and layers with attributes.
fn scanned(layer: &Layer) -> bool {
    layer.is_master_layer() || !layer.info.attrs.is_empty()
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
fn update_slot(font: &mut Font, data: &GlyphData, slot: &Slot, keep: bool) -> std::result::Result<Option<(f64, f64)>, String> {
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
    drop(g);
    if let Some(before) = before
        && let Err(e) = hold_parts(font, data, &slot.glyph, &slot.layer, moved)
    {
        *font = before;
        return Err(e);
    }
    Ok(Some((actual, value)))
}

// ── Update Metrics Key ──────────────────────────────────────────────────────────────────────────

fn update_metrics_key(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("spacing.updateMetricsKey", v)?;
    let field = field(&p)?;
    let font = s.font()?;
    let (g, l) = glyph_layer(&p, font)?;
    if g.info.locked {
        return Err(EngineError::Locked(g.name.clone()));
    }
    if let Some(source) = linked_to(font, &l.master) {
        return Err(p.bad(linked_message(font, &l.master, source)));
    }
    if effective_key(g, l, field).is_none() {
        return Err(p.bad(format!("the {} of glyph `{}` has no metrics key on layer `{}`", field.name(), g.name, l.id)));
    }
    let slot = Slot { glyph: g.name.clone(), layer: l.id.clone(), field };
    let current = glyph_metric(font, g, l, field).ok().flatten();
    let keep = p.bool_or("keepComposites", false)?;
    let data = s.glyph_data()?;
    let done = s.edit("Update Metrics Key", |font| {
        update_slot(font, &data, &slot, keep).map_err(|m| EngineError::BadParams { command: "spacing.updateMetricsKey".into(), message: m })
    })?;
    let (previous, value) = match done {
        Some(pair) => pair,
        None => {
            let value =
                glyphcraft_spacing::evaluate_with(s.font()?, &data, Some(&KeyInterp::default()), &slot.glyph, &slot.layer, field).ok().flatten();
            (current.unwrap_or_default(), value.or(current).unwrap_or_default())
        }
    };
    Ok(json!({"glyph": slot.glyph, "layer": slot.layer, "field": field.name(), "value": value, "previous": previous, "changed": done.is_some()}))
}

// ── Update Metrics ──────────────────────────────────────────────────────────────────────────────

/// Which layers of each glyph Update Metrics sets.
enum Layers {
    One(String),
    Scanned,
}

fn update_metrics(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.updateMetrics", v)?;
    let font = s.font()?;
    let layer = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    if let Some(source) = linked_to(font, &layer) {
        return Err(p.bad(linked_message(font, &layer, source)));
    }
    run_update(s, &p, "Update Metrics", Layers::One(layer))
}

fn update_metrics_all_masters(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.updateMetricsForAllMasters", v)?;
    run_update(s, &p, "Update Metrics for All Masters", Layers::Scanned)
}

/// Brings the metrics of a drawing just made for the master `master` in line with their keys, in every glyph; those that
/// hold a shape of a changed one keep their drawing. The new master is good without it, so what keeps the keys from being
/// applied comes back as a warning. A master that takes its metrics from another one has none of its own to set.
pub(super) fn settle_new(s: &mut Session, master: &str) -> Result<Option<String>> {
    if linked_to(s.font()?, master).is_some() {
        return Ok(None);
    }
    match s.execute("glyph.updateMetrics", &json!({"layer": master, "keepComposites": true})) {
        Ok(_) => Ok(None),
        Err(EngineError::Cancelled) => Err(EngineError::Cancelled),
        Err(e) => Ok(Some(format!("the metrics keys were not applied in the new master: {e}"))),
    }
}

fn run_update(s: &mut Session, p: &Params, label: &str, which: Layers) -> Result<Value> {
    let keep = p.bool_or("keepComposites", false)?;
    let font = s.font()?;
    let names = match p.opt_glyphs("glyphs", font)? {
        Some(n) if n.is_empty() => return Err(p.bad("`glyphs` is empty")),
        Some(n) => n,
        None => font.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect(),
    };
    let mut skipped = Vec::new();
    let mut slots = Vec::new();
    for name in &names {
        let Some(g) = font.glyph(name) else { continue };
        if g.info.locked {
            skipped.push(json!({"glyph": name, "reason": "the glyph is locked"}));
            continue;
        }
        let layers: Vec<&Layer> = match &which {
            Layers::One(id) => match g.layers.iter().find(|l| l.id == *id) {
                Some(l) => vec![l],
                None => {
                    skipped.push(json!({"glyph": name, "layer": id, "reason": "the glyph has no such layer"}));
                    continue;
                }
            },
            Layers::Scanned => g.layers.iter().filter(|l| scanned(l)).collect(),
        };
        for l in layers {
            if let Some(source) = linked_to(font, &l.master) {
                if matches!(which, Layers::One(_)) {
                    skipped.push(json!({"glyph": name, "layer": l.id, "reason": linked_message(font, &l.master, source)}));
                }
                continue;
            }
            for field in Field::ALL {
                if effective_key(g, l, field).is_some() {
                    slots.push(Slot { glyph: name.clone(), layer: l.id.clone(), field });
                }
            }
        }
    }
    let data = s.glyph_data()?;
    let batches = glyphcraft_spacing::update_batches_with(font, &data, &slots, Some(&KeyInterp::default()));
    let (updated, changed, failed) = s.edit(label, |font| {
        let mut updated = Vec::new();
        let mut changed: Vec<String> = Vec::new();
        let mut seen = HashSet::new();
        let mut failed = Vec::new();
        let mut aligned = font.clone();
        for (n, batch) in batches.iter().enumerate() {
            // The keys of a later batch read composites that follow what the batches before it changed.
            if n > 0 {
                *font = glyphcraft_components::expressions::follow_changes(&aligned, font.clone(), &data).map_err(|e| {
                    EngineError::Disabled(label.to_string(), format!("the composites that follow this change cannot be aligned: {e}"))
                })?;
                aligned = font.clone();
            }
            for slot in batch {
                match update_slot(font, &data, slot, keep) {
                    Ok(None) => {}
                    Ok(Some((from, to))) => {
                        updated.push(json!({"glyph": slot.glyph, "layer": slot.layer, "field": slot.field.name(), "from": from, "to": to}));
                        if seen.insert(slot.glyph.clone()) {
                            changed.push(slot.glyph.clone());
                        }
                    }
                    Err(reason) => {
                        failed.push(json!({"glyph": slot.glyph, "layer": slot.layer, "field": slot.field.name(), "reason": reason}));
                    }
                }
            }
        }
        Ok((updated, changed, failed))
    })?;
    skipped.extend(failed);
    // Changed glyphs in the order the font lists them, like the other glyph commands.
    let font = s.font()?;
    let changed_set: HashSet<&str> = changed.iter().map(String::as_str).collect();
    let glyphs: Vec<&str> = font.glyphs.as_arcs().iter().map(|g| g.name.as_str()).filter(|n| changed_set.contains(n)).collect();
    Ok(json!({"glyphs": glyphs, "updated": updated, "skipped": skipped}))
}

// ── Queries ─────────────────────────────────────────────────────────────────────────────────────

pub(super) fn get_metrics(s: &mut Session, v: &Value) -> Result<Value> {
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

fn parse_number_text(_s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fields.parseNumber", v)?;
    let text = p.str("text")?;
    Ok(match glyphcraft_engine_core::field_text::parse_number(text) {
        Ok(n) => json!({"value": n, "text": glyphcraft_engine_core::field_text::format_number(n)}),
        Err(e) => json!({"value": null, "error": e.to_string(), "text": null}),
    })
}

fn commit_value(s: &mut Session, v: &Value) -> Result<Value> {
    use glyphcraft_engine_core::field_text::{KeyedValue, commit_key_or_number, format_number};
    let p = Params::new("metrics.commitValue", v)?;
    let text = p.str("text")?;
    let f = field(&p)?;
    let font = s.font()?;
    let (g, l) = glyph_layer(&p, font)?;
    let value = glyph_metric(font, g, l, f).map_err(|e| p.bad(e.to_string()))?;
    let key = shown_key(font, g, l, f).map(|(_, _, shown)| shown);
    let derived = glyphcraft_spacing::derived_field(font, &*s.glyph_data()?, g, l, f);
    let current = KeyedValue { value, key, derived };
    let shown = match (&current.key, current.value) {
        (Some(key), Some(n)) if derived => format!("{key} ({})", format_number(n)),
        (Some(key), None) if derived => format!("{key} ()"),
        (Some(key), _) => key.clone(),
        (None, Some(n)) => format_number(n),
        (None, None) => String::new(),
    };
    Ok(json!({"value": commit_key_or_number(text, &current), "shown": shown}))
}

fn evaluate_metrics_key(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("spacing.evaluateMetricsKey", v)?;
    let text = p.str("key")?;
    let field = field(&p)?;
    let font = s.font()?;
    let (g, l) = glyph_layer(&p, font)?;
    match parse_field(text, field, |n| font.glyph(n).is_some()).map_err(|e| p.bad(format!("`key`: {e}")))? {
        glyphcraft_spacing::Entry::Number(n) => Ok(json!({"value": n, "key": null, "scope": null})),
        glyphcraft_spacing::Entry::Key(k) => {
            let value = glyphcraft_spacing::evaluate_key_with(font, &*s.glyph_data()?, Some(&KeyInterp::default()), &g.name, &l.id, field, &k)
                .map_err(|e| p.bad(format!("`key`: {e}")))?;
            Ok(json!({"value": value, "key": k.display(), "scope": scope_name(k.scope)}))
        }
    }
}

fn finding_json(font: &Font, f: &Finding) -> Value {
    let master = font.glyph(&f.glyph).and_then(|g| g.layers.iter().find(|l| l.id == f.layer)).map(|l| l.master.clone());
    let mut v = json!({
        "glyph": f.glyph,
        "layer": f.layer,
        "master": master,
        "field": f.field.name(),
        "key": f.key,
        "scope": scope_name(f.scope),
    });
    if let Some(o) = v.as_object_mut() {
        match &f.problem {
            Problem::OutOfSync { value, actual } => {
                o.insert("problem".into(), json!("outOfSync"));
                o.insert("value".into(), json!(value));
                o.insert("actual".into(), json!(actual));
            }
            Problem::Unlinked { glyph } => {
                o.insert("problem".into(), json!("unlinked"));
                o.insert("missing".into(), json!(glyph));
            }
            Problem::Error(e) => {
                o.insert("problem".into(), json!("error"));
                o.insert("message".into(), json!(e.to_string()));
            }
        }
    }
    v
}

fn list_out_of_sync(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("spacing.listOutOfSyncMetrics", v)?;
    let font = s.doc()?.font.clone();
    let glyphs = p.opt_glyphs("glyphs", &font)?;
    if let Some(Value::Array(a)) = p.get("masters")
        && a.len() > MAX_MASTER_IDS
    {
        return Err(p.bad(format!("`masters` holds {} ids; at most {MAX_MASTER_IDS} are allowed", a.len())));
    }
    let masters: Option<HashSet<String>> = match p.opt_strings("masters")? {
        Some(ids) => {
            let mut set = HashSet::new();
            for id in ids {
                set.insert(font.master(id).map_err(|_| p.bad(format!("`masters`: there is no master `{id}`")))?.id.clone());
            }
            Some(set)
        }
        None => None,
    };
    let cache = s.metrics_sync()?;
    let wanted: Option<HashSet<&str>> = glyphs.as_ref().map(|g| g.iter().map(String::as_str).collect());
    let findings: Vec<Value> = cache
        .all(&font)
        .filter(|f| wanted.as_ref().is_none_or(|w| w.contains(f.glyph.as_str())))
        .map(|f| finding_json(&font, f))
        .filter(|j| masters.as_ref().is_none_or(|m| j.get("master").and_then(Value::as_str).is_some_and(|id| m.contains(id))))
        .collect();
    Ok(json!({"count": findings.len(), "findings": findings}))
}
