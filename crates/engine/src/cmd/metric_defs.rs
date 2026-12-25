//! Metric and stem definitions: `font.metrics.list/add/set/remove`, `font.master.setMetric`, `font.stems.list/add/set/remove`, `font.master.setStem`. Adding a definition adds a value to every master; removing one removes them.
//!
//! The font holds the definitions ([`Font::metrics`], [`Font::stems`]); each master holds one
//! value per definition, which belongs to it by its id ([`Master::metric_values`], [`Master::stem_values`]).
//! A master may leave some out: a missing value reads as zero, and a command that writes one writes
//! those before it down as zeros first.
//!
//! A metric is addressed by its index or by a name: its own name, else its category (format
//! spelling or readable label, any case); where several share a category, the one without a name
//! and scope wins. A stem is addressed by its index or its name. Masters are addressed through
//! [`glyphcraft_fontinfo::target`].
//!
//! New documents made from glyph sets take the default metrics of their scripts
//! ([`script_defaults`], `fontInfo.metrics.defaultsByScript`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_fontinfo::target::{self, TargetRef};
use glyphcraft_fontinfo::{MAX_METRIC_DEFS, MAX_STEM_DEFS};
use glyphcraft_hinting::settings::{TTF_STEMS, TTF_ZONES, derived_tt_stems, derived_tt_zones, main_master};
use glyphcraft_hinting::tt::has_tt_instructions;
use glyphcraft_hinting::{StemRef, TtInstruction, TtKind, ZoneRef, set_tt_instructions, tt_instructions};
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_model::{AlignmentZone, Font, Hint, Layer, MAX_NAME_LEN, Master, MetricDef, MetricId, MetricValue, StemDef, StemId, metric};
use serde_json::{Map, Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;

/// The categories a metric may take: the format's spelling and the label people read.
const CATEGORIES: [(&str, &str); 9] = [
    (metric::ASCENDER, "Ascender"),
    (metric::CAP_HEIGHT, "Cap Height"),
    ("slant height", "Slant Height"),
    (metric::X_HEIGHT, "x-Height"),
    ("midHeight", "Mid Height"),
    ("bodyHeight", "Body Height"),
    (metric::DESCENDER, "Descender"),
    (metric::BASELINE, "Baseline"),
    (metric::ITALIC_ANGLE, "Italic Angle"),
];

/// The italic angle, in degrees clockwise.
const ITALIC_RANGE: std::ops::RangeInclusive<f64> = -89.0..=89.0;
/// A stem width, in units.
const STEM_RANGE: std::ops::RangeInclusive<f64> = 0.0..=16_384.0;
/// The name a stem added without one starts from.
const STEM_NAME: &str = "Stem";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.metrics.list",
            "List Metrics",
            [],
            None,
            "{master?: id|name|index} the font's metric definitions in order and, with a master, that master's value for each → {master?: id, metrics: [{index, category, label, name?, scope?, position?, zone?}]}. Italic Angle has a position (degrees clockwise) and no zone",
            has_doc,
            list_metrics
        ),
        cmd!(
            "font.metrics.add",
            "Add Metric",
            [],
            None,
            "{category: string, name?: string, scope?: predicate} append a metric definition and give every master position 0 and zone 0. Categories: ascender, cap height, slant height, x-height, midHeight, bodyHeight, descender, baseline, italic angle (the readable labels such as `Cap Height` work too); an empty category needs a name. A definition equal to an existing one (same category, name and scope) is refused; so is a scope that does not read as a glyph predicate. At most 256 metrics → {index, metric}",
            has_doc,
            add_metric
        ),
        cmd!(
            "font.metrics.set",
            "Edit Metric",
            [],
            None,
            "{metric: index|name, category?: string, name?: string, scope?: predicate} change a metric's category, name or glyph scope; an empty name or scope removes it. Every master keeps its values; a category change those values do not fit (a baseline off 0, an angle beyond ±89°) is refused → {index, metric}",
            has_doc,
            set_metric
        ),
        cmd!(
            "font.metrics.remove",
            "Remove Metric",
            [],
            None,
            "{metric: index|name} delete a metric definition and its value in every master; TrueType instructions that named its alignment zone turn to Auto → {removed: {index, category, label, name?, scope?}, metrics: count}",
            has_doc,
            remove_metric
        ),
        cmd!(
            "font.master.setMetric",
            "Set Master Metric",
            [],
            None,
            "{masters: [id|name|index], metric: index|name, position?: number, zone?: number} set the masters' value for one metric: the position is the offset from the baseline, the zone the size of the alignment zone from that position (negative for a zone below it). At least one of position and zone. The baseline stays at 0; Italic Angle takes a position from -89 to 89 degrees clockwise and no zone. All masters change in one undo step → {metric: index, masters: [{master, position, zone}]}",
            has_doc,
            set_master_metric
        ),
        cmd!(
            query "font.stems.list",
            "List Stems",
            [],
            None,
            "{master?: id|name|index} the font's stem definitions in order and, with a master, that master's width for each → {master?: id, stems: [{index, name, orientation: \"vertical\" | \"horizontal\", scope?, value?}]}",
            has_doc,
            list_stems
        ),
        cmd!(
            "font.stems.add",
            "Add Stem",
            [],
            None,
            "{name?: string, orientation: \"vertical\" | \"horizontal\", scope?: predicate, values?: {master: number}} append a stem definition. A vertical stem is measured left to right, a horizontal one top to bottom. Without a name it is called Stem (Stem.1, Stem.2… while taken); names are unique. Every master gets 0 unless `values` (keyed by master id, name or index) gives its width, from 0 to 16384. At most 256 stems → {index, stem}",
            has_doc,
            add_stem
        ),
        cmd!(
            "font.stems.set",
            "Edit Stem",
            [],
            None,
            "{stem: index|name, name?: string, orientation?: \"vertical\" | \"horizontal\", scope?: predicate} change a stem's name, orientation or glyph scope; an empty scope removes it. A name another stem has is refused → {index, stem}",
            has_doc,
            set_stem
        ),
        cmd!(
            "font.stems.remove",
            "Delete Stem",
            [],
            None,
            "{stem: index|name} delete a stem definition and its width in every master; TrueType instructions that named it turn to Auto → {removed: {index, name, orientation, scope?}, stems: count}",
            has_doc,
            remove_stem
        ),
        cmd!(
            "font.master.setStem",
            "Set Master Stem Value",
            [],
            None,
            "{masters: [id|name|index], stem: index|name, value: number} set the width the masters record for one stem, from 0 to 16384, in one undo step → {stem: index, masters: [{master, value}]}",
            has_doc,
            set_master_stem
        ),
    ]
}

// ── metrics ─────────────────────────────────────────────────────────────────────────────────────

fn list_metrics(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.metrics.list", v)?;
    let font = s.font()?;
    let master = one_master(&p, font, "master")?;
    let metrics: Vec<Value> = font
        .metrics
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let mut out = metric_json(i, d);
            if let (Some(m), Some(o)) = (master, out.as_object_mut()) {
                let value = m.metric_values.on(d.id).copied().unwrap_or_default();
                o.insert("position".into(), json!(value.pos));
                if d.kind != metric::ITALIC_ANGLE {
                    o.insert("zone".into(), json!(value.over));
                }
            }
            out
        })
        .collect();
    let mut out = json!({ "metrics": metrics });
    if let (Some(m), Some(o)) = (master, out.as_object_mut()) {
        o.insert("master".into(), json!(m.id));
    }
    Ok(out)
}

fn add_metric(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.metrics.add", v)?;
    let kind = category(&p, p.str("category")?)?;
    let name = opt_name(&p, "name")?;
    let filter = opt_scope(&p)?;
    if kind.is_empty() && name.is_none() {
        return Err(p.bad("a metric without a category needs a `name`"));
    }
    let font = s.font()?;
    if font.metrics.len() >= MAX_METRIC_DEFS {
        return Err(p.bad(format!("the font has {MAX_METRIC_DEFS} metrics, the most it can hold")));
    }
    let def = MetricDef { kind, name, filter, ..MetricDef::new("") };
    if font.metrics.iter().any(|d| same_metric(d, &def)) {
        return Err(p.bad(format!("the font has the metric {} already; give the new one a name or a scope", display(&def))));
    }
    let index = font.metrics.len();
    let out = json!({ "index": index, "metric": metric_json(index, &def) });
    s.edit("Add Metric", |font| {
        font.metrics.edit().push(def);
        write_down_metrics(font);
        Ok(())
    })?;
    Ok(out)
}

fn set_metric(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.metrics.set", v)?;
    let font = s.font()?;
    let index = metric_index(&p, font)?;
    let Some(old) = font.metrics.get(index) else { return Err(p.bad(format!("there is no metric #{index}"))) };
    let mut def = old.clone();
    if let Some(text) = p.opt_str("category")? {
        def.kind = category(&p, text)?;
    }
    if p.get("name").is_some() {
        def.name = opt_name(&p, "name")?;
    }
    if p.get("scope").is_some() {
        def.filter = opt_scope(&p)?;
    }
    if def.kind.is_empty() && def.name.is_none() {
        return Err(p.bad("a metric without a category needs a name"));
    }
    if font.metrics.iter().enumerate().any(|(i, d)| i != index && same_metric(d, &def)) {
        return Err(p.bad(format!("the font has the metric {} already", display(&def))));
    }
    if def.kind != old.kind {
        for m in font.masters.iter() {
            let value = m.metric_values.on(old.id).copied().unwrap_or_default();
            if let Some(problem) = misfit(&def.kind, value.pos, None) {
                return Err(p.bad(format!("master `{}`: {problem}", font.master_label(m))));
            }
        }
    }
    let out = json!({ "index": index, "metric": metric_json(index, &def) });
    s.edit("Edit Metric", |font| {
        let hints = HintLists::of(font);
        if let Some(d) = font.metrics.edit().get_mut(index) {
            *d = def;
        }
        hints.follow(&p, font)
    })?;
    Ok(out)
}

fn remove_metric(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.metrics.remove", v)?;
    let font = s.font()?;
    let index = metric_index(&p, font)?;
    let Some(def) = font.metrics.get(index) else { return Err(p.bad(format!("there is no metric #{index}"))) };
    let (gone, removed) = (def.id, metric_json(index, def));
    let count = font.metrics.len().saturating_sub(1);
    s.edit("Remove Metric", |font| {
        let hints = HintLists::of(font);
        font.metrics.edit().retain(|d| d.id != gone);
        font.forget(gone);
        hints.follow(&p, font)
    })?;
    Ok(json!({ "removed": removed, "metrics": count }))
}

fn set_master_metric(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.master.setMetric", v)?;
    let position = p.opt_f64("position")?;
    let zone = p.opt_f64("zone")?;
    if position.is_none() && zone.is_none() {
        return Err(p.bad("give a `position`, a `zone` or both"));
    }
    let font = s.font()?;
    let masters = masters(&p, font)?;
    let index = metric_index(&p, font)?;
    let Some(def) = font.metrics.get(index) else { return Err(p.bad(format!("there is no metric #{index}"))) };
    let id = def.id;
    if let Some(problem) = misfit(&def.kind, position.unwrap_or(0.0), zone) {
        return Err(p.bad(format!("{}: {problem}", display(def))));
    }
    for n in position.iter().chain(zone.iter()) {
        if !super::common::in_range(*n) {
            return Err(p.bad(format!("{n} is beyond ±{}", glyphcraft_model::MAX_COORDINATE)));
        }
    }
    let mut report = Vec::with_capacity(masters.len());
    for &i in &masters {
        let Some(m) = font.masters.get(i) else { continue };
        let old = m.metric_values.on(id).copied().unwrap_or_default();
        let new = MetricValue { pos: position.unwrap_or(old.pos), over: zone.unwrap_or(old.over) };
        report.push(json!({ "master": m.id, "position": new.pos, "zone": new.over }));
    }
    s.edit("Set Master Metric", |font| {
        let hints = HintLists::of(font);
        for (i, m) in Arc::make_mut(&mut font.masters).iter_mut().enumerate() {
            if !masters.contains(&i) {
                continue;
            }
            if let Some(value) = m.metric_values.entry(&font.metrics, id) {
                if let Some(pos) = position {
                    value.pos = pos;
                }
                if let Some(over) = zone {
                    value.over = over;
                }
            }
        }
        hints.follow(&p, font)
    })?;
    Ok(json!({ "metric": index, "masters": report }))
}

/// Writes down what the masters leave out up to the last metric, which is a new one.
fn write_down_metrics(font: &mut Font) {
    let Some(id) = font.metrics.last().map(|d| d.id) else { return };
    for m in Arc::make_mut(&mut font.masters).iter_mut() {
        m.metric_values.put(&font.metrics, id, MetricValue::default());
    }
}

/// Why `position` (and `zone`, when given) cannot be a value of a metric of category `kind`.
pub(super) fn misfit(kind: &str, position: f64, zone: Option<f64>) -> Option<String> {
    match kind {
        metric::ITALIC_ANGLE if !ITALIC_RANGE.contains(&position) => Some(format!("the italic angle must be from -89 to 89 degrees, got {position}")),
        metric::ITALIC_ANGLE if zone.is_some() => Some("the italic angle has no zone".into()),
        metric::BASELINE if position != 0.0 => Some(format!("the baseline is always at 0, got {position}")),
        _ => None,
    }
}

/// The index of the metric the `metric` parameter names.
fn metric_index(p: &Params, font: &Font) -> Result<usize> {
    let count = font.metrics.len();
    match p.get("metric") {
        None => Err(p.bad("`metric` is required: an index or a name")),
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .filter(|i| *i < count)
            .ok_or_else(|| p.bad(format!("`metric`: there is no metric #{n}; the font has {count}"))),
        Some(Value::String(text)) => {
            let by_name: Vec<usize> =
                font.metrics.iter().enumerate().filter(|(_, d)| d.name.as_deref() == Some(text.as_str())).map(|(i, _)| i).collect();
            let found = if by_name.is_empty() {
                let by_kind: Vec<usize> =
                    font.metrics.iter().enumerate().filter(|(_, d)| !d.kind.is_empty() && category_matches(&d.kind, text)).map(|(i, _)| i).collect();
                let plain: Vec<usize> =
                    by_kind.iter().copied().filter(|i| font.metrics.get(*i).is_some_and(|d| d.name.is_none() && d.filter.is_none())).collect();
                if by_kind.len() > 1 && plain.len() == 1 { plain } else { by_kind }
            } else {
                by_name
            };
            match found.as_slice() {
                [i] => Ok(*i),
                [] => Err(p.bad(format!("`metric`: the font has no metric `{}`", clip(text)))),
                several => {
                    let list: Vec<String> = several.iter().map(|i| format!("#{i}")).collect();
                    Err(p.bad(format!("`metric`: more than one metric is called `{}`: use one of the indexes {}", clip(text), list.join(", "))))
                }
            }
        }
        Some(_) => Err(p.bad("`metric` is an index or a name")),
    }
}

/// Whether `text` names the category `kind`: its format spelling or its label, in any case.
fn category_matches(kind: &str, text: &str) -> bool {
    kind.eq_ignore_ascii_case(text) || label(kind).eq_ignore_ascii_case(text)
}

/// The format spelling of the category `text` names; empty for none.
fn category(p: &Params, text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(String::new());
    }
    CATEGORIES
        .iter()
        .find(|(kind, label)| kind.eq_ignore_ascii_case(text) || label.eq_ignore_ascii_case(text))
        .map(|(kind, _)| (*kind).to_string())
        .ok_or_else(|| {
            let list: Vec<&str> = CATEGORIES.iter().map(|(kind, _)| *kind).collect();
            p.bad(format!("`category`: `{}` is not a metric category; the categories are {}", clip(text), list.join(", ")))
        })
}

/// The label people read for the category `kind`; the stored spelling for one this list lacks.
fn label(kind: &str) -> &str {
    CATEGORIES.iter().find(|(k, _)| *k == kind).map_or(kind, |(_, label)| label)
}

/// Two definitions the user cannot tell apart.
fn same_metric(a: &MetricDef, b: &MetricDef) -> bool {
    a.kind == b.kind && a.name == b.name && a.filter == b.filter
}

/// A metric as messages quote it.
fn display(def: &MetricDef) -> String {
    match &def.name {
        Some(name) => format!("`{name}`"),
        None => format!("`{}`", label(&def.kind)),
    }
}

fn metric_json(index: usize, def: &MetricDef) -> Value {
    let mut o = Map::new();
    o.insert("index".into(), json!(index));
    o.insert("category".into(), json!(def.kind));
    o.insert("label".into(), json!(label(&def.kind)));
    if let Some(name) = &def.name {
        o.insert("name".into(), json!(name));
    }
    if let Some(filter) = &def.filter {
        o.insert("scope".into(), json!(filter));
    }
    Value::Object(o)
}

// ── stems ───────────────────────────────────────────────────────────────────────────────────────

fn list_stems(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.stems.list", v)?;
    let font = s.font()?;
    let master = one_master(&p, font, "master")?;
    let stems: Vec<Value> = font
        .stems
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let mut out = stem_json(i, d);
            if let (Some(m), Some(o)) = (master, out.as_object_mut()) {
                o.insert("value".into(), json!(m.stem_values.on(d.id).copied().unwrap_or(0.0)));
            }
            out
        })
        .collect();
    let mut out = json!({ "stems": stems });
    if let (Some(m), Some(o)) = (master, out.as_object_mut()) {
        o.insert("master".into(), json!(m.id));
    }
    Ok(out)
}

fn add_stem(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.stems.add", v)?;
    let horizontal = orientation(&p)?.ok_or_else(|| p.bad("`orientation` is required: \"vertical\" or \"horizontal\""))?;
    let filter = opt_scope(&p)?;
    let font = s.font()?;
    if font.stems.len() >= MAX_STEM_DEFS {
        return Err(p.bad(format!("the font has {MAX_STEM_DEFS} stems, the most it can hold")));
    }
    let name = match opt_name(&p, "name")? {
        Some(name) if stem_named(font, &name, None) => return Err(p.bad(format!("the font has a stem called `{name}` already"))),
        Some(name) => name,
        None => free_stem_name(font),
    };
    let mut values = vec![0.0; font.masters.len()];
    if let Some(given) = p.opt_object("values")? {
        if given.len() > glyphcraft_fontinfo::MAX_MASTERS {
            return Err(p.bad(format!("`values` names more than {} masters", glyphcraft_fontinfo::MAX_MASTERS)));
        }
        for (key, value) in given {
            let i = target::master(font, &TargetRef::Key(key.clone())).map_err(|e| p.bad(format!("`values`: {e}")))?;
            let width =
                value.as_f64().filter(|n| n.is_finite()).ok_or_else(|| p.bad(format!("`values`: the width for `{}` must be a number", clip(key))))?;
            stem_width(&p, width)?;
            if let Some(slot) = values.get_mut(i) {
                *slot = width;
            }
        }
    }
    let index = font.stems.len();
    let def = StemDef { name, horizontal, filter, ..StemDef::default() };
    let out = json!({ "index": index, "stem": stem_json(index, &def) });
    s.edit("Add Stem", |font| {
        font.stems.edit().push(def);
        let Some(id) = font.stems.last().map(|d| d.id) else { return Ok(()) };
        for (m, width) in Arc::make_mut(&mut font.masters).iter_mut().zip(values) {
            m.stem_values.put(&font.stems, id, width);
        }
        Ok(())
    })?;
    Ok(out)
}

fn set_stem(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.stems.set", v)?;
    let font = s.font()?;
    let index = stem_index(&p, font)?;
    let Some(old) = font.stems.get(index) else { return Err(p.bad(format!("there is no stem #{index}"))) };
    let mut def = old.clone();
    if p.get("name").is_some() {
        let name = opt_name(&p, "name")?.ok_or_else(|| p.bad("`name`: a stem's name must not be empty"))?;
        if stem_named(font, &name, Some(index)) {
            return Err(p.bad(format!("the font has a stem called `{name}` already")));
        }
        def.name = name;
    }
    if let Some(horizontal) = orientation(&p)? {
        def.horizontal = horizontal;
    }
    if p.get("scope").is_some() {
        def.filter = opt_scope(&p)?;
    }
    let out = json!({ "index": index, "stem": stem_json(index, &def) });
    s.edit("Edit Stem", |font| {
        if let Some(d) = font.stems.edit().get_mut(index) {
            *d = def;
        }
        Ok(())
    })?;
    Ok(out)
}

fn remove_stem(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.stems.remove", v)?;
    let font = s.font()?;
    let index = stem_index(&p, font)?;
    let Some(def) = font.stems.get(index) else { return Err(p.bad(format!("there is no stem #{index}"))) };
    let (gone, removed) = (def.id, stem_json(index, def));
    let count = font.stems.len().saturating_sub(1);
    s.edit("Delete Stem", |font| {
        let hints = HintLists::of(font);
        font.stems.edit().retain(|d| d.id != gone);
        font.forget(gone);
        hints.follow(&p, font)
    })?;
    Ok(json!({ "removed": removed, "stems": count }))
}

fn set_master_stem(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.master.setStem", v)?;
    let width = p.f64("value")?;
    stem_width(&p, width)?;
    let font = s.font()?;
    let masters = masters(&p, font)?;
    let index = stem_index(&p, font)?;
    let Some(id) = font.stems.get(index).map(|d| d.id) else { return Err(p.bad(format!("there is no stem #{index}"))) };
    let report: Vec<Value> = masters.iter().filter_map(|i| font.masters.get(*i)).map(|m| json!({ "master": m.id, "value": width })).collect();
    s.edit("Set Master Stem Value", |font| {
        for (i, m) in Arc::make_mut(&mut font.masters).iter_mut().enumerate() {
            if masters.contains(&i) {
                m.stem_values.put(&font.stems, id, width);
            }
        }
        Ok(())
    })?;
    Ok(json!({ "stem": index, "masters": report }))
}

/// The index of the stem the `stem` parameter names.
fn stem_index(p: &Params, font: &Font) -> Result<usize> {
    let count = font.stems.len();
    match p.get("stem") {
        None => Err(p.bad("`stem` is required: an index or a name")),
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .filter(|i| *i < count)
            .ok_or_else(|| p.bad(format!("`stem`: there is no stem #{n}; the font has {count}"))),
        Some(Value::String(text)) => {
            let found: Vec<usize> = font.stems.iter().enumerate().filter(|(_, d)| !d.name.is_empty() && d.name == *text).map(|(i, _)| i).collect();
            match found.as_slice() {
                [i] => Ok(*i),
                [] => Err(p.bad(format!("`stem`: the font has no stem `{}`", clip(text)))),
                several => {
                    let list: Vec<String> = several.iter().map(|i| format!("#{i}")).collect();
                    Err(p.bad(format!("`stem`: more than one stem is called `{}`: use one of the indexes {}", clip(text), list.join(", "))))
                }
            }
        }
        Some(_) => Err(p.bad("`stem` is an index or a name")),
    }
}

/// Whether a stem other than `except` is called `name`.
fn stem_named(font: &Font, name: &str, except: Option<usize>) -> bool {
    font.stems.iter().enumerate().any(|(i, d)| Some(i) != except && d.name == name)
}

/// `Stem`, or `Stem.1`, `Stem.2`… while the name is taken.
fn free_stem_name(font: &Font) -> String {
    if !stem_named(font, STEM_NAME, None) {
        return STEM_NAME.to_string();
    }
    // At most MAX_STEM_DEFS names are taken, so one of the first MAX_STEM_DEFS + 1 is free.
    (1..=MAX_STEM_DEFS + 1)
        .map(|n| format!("{STEM_NAME}.{n}"))
        .find(|name| !stem_named(font, name, None))
        .unwrap_or_else(|| format!("{STEM_NAME}.{}", font.stems.len() + 1))
}

/// `orientation`: true for horizontal; `None` when not given.
fn orientation(p: &Params) -> Result<Option<bool>> {
    match p.opt_str("orientation")? {
        None => Ok(None),
        Some(text) => match text.trim().to_ascii_lowercase().as_str() {
            "vertical" => Ok(Some(false)),
            "horizontal" => Ok(Some(true)),
            _ => Err(p.bad(format!("`orientation` is \"vertical\" or \"horizontal\", got `{}`", clip(text)))),
        },
    }
}

pub(super) fn stem_width(p: &Params, width: f64) -> Result<()> {
    if STEM_RANGE.contains(&width) {
        Ok(())
    } else {
        Err(p.bad(format!("a stem width must be from {} to {}, got {width}", STEM_RANGE.start(), STEM_RANGE.end())))
    }
}

fn stem_json(index: usize, def: &StemDef) -> Value {
    let mut o = Map::new();
    o.insert("index".into(), json!(index));
    o.insert("name".into(), json!(def.name));
    o.insert("orientation".into(), json!(if def.horizontal { "horizontal" } else { "vertical" }));
    if let Some(filter) = &def.filter {
        o.insert("scope".into(), json!(filter));
    }
    Value::Object(o)
}

// ── TrueType instructions ───────────────────────────────────────────────────────────────────────

/// Where a zone of [`HintLists`] comes from.
#[derive(Clone, Copy, PartialEq)]
enum ZoneSource {
    /// A metric with a zone.
    Metric(MetricId),
    /// One of the master's own zones, by index.
    Own(usize),
}

/// The TT zones and stems of the main master where it takes them from the font's metrics and
/// stems (`derived_tt_zones`, `derived_tt_stems`). TrueType instructions name them by their place
/// in these lists, so an edit that adds or removes an entry, or makes another master the main one,
/// re-points the instructions.
pub(super) struct HintLists {
    /// The main master's id.
    main: String,
    /// The names of its zones and stems, listed by itself or not, when a master of the font lists
    /// its own; empty otherwise.
    names: [Vec<String>; 2],
    /// `None` when the master lists its zones itself (TTFZones).
    zones: Option<Vec<ZoneSource>>,
    /// The stems the font defines; `None` when the master lists its stems itself (TTFStems).
    stems: Option<Vec<StemId>>,
}

impl HintLists {
    /// The lists as `font` has them: read before the edit.
    pub(super) fn of(font: &Font) -> Self {
        let main = main_master(font);
        let Some(m) = font.masters.iter().find(|m| m.id == main) else {
            return Self { main, names: Default::default(), zones: None, stems: None };
        };
        let zones = m.params.get(TTF_ZONES).is_none().then(|| {
            let zone = |d: &MetricDef| d.kind != metric::ITALIC_ANGLE && m.metric_values.on(d.id).is_some_and(|v| v.over != 0.0);
            let metrics = font.metrics.iter().filter(|d| zone(d)).map(|d| ZoneSource::Metric(d.id));
            metrics.chain((0..m.zones.len()).map(ZoneSource::Own)).collect()
        });
        let names = [TTF_ZONES, TTF_STEMS]
            .map(|key| if font.masters.iter().any(|m| m.params.get(key).is_some()) { list_names(font, m, key) } else { Vec::new() });
        Self { names, zones, stems: m.params.get(TTF_STEMS).is_none().then(|| font.stems.iter().map(|d| d.id).collect()), main }
    }

    /// [`HintLists::follow`] for an edit that only may have made another master the main one.
    pub(super) fn follow_main(&self, p: &Params, font: &mut Font) -> Result<()> {
        if main_master(font) == self.main { Ok(()) } else { self.follow(p, font) }
    }

    /// Re-points the instructions of every layer after an edit of `font`. Those of a removed definition
    /// turn to Auto. The lists of two main masters are matched as the masters of a font are: metric for metric,
    /// and by name when one of them lists its own (`glyphcraft_hinting::settings::laid_out`).
    pub(super) fn follow(&self, p: &Params, font: &mut Font) -> Result<()> {
        let now = Self::of(font);
        // The master that lists its own may be gone, so the names are read whether one is left or not.
        let by_name = |list: usize, key: &str| -> Vec<Option<usize>> {
            let main = font.masters.iter().find(|m| m.id == now.main && self.main != now.main);
            let (Some(was), Some(main)) = (self.names.get(list), main) else { return Vec::new() };
            let new = list_names(font, main, key);
            was.iter().map(|name| new.iter().position(|n| n == name && !n.is_empty())).collect()
        };
        let zones: Vec<Option<usize>> = match (&self.zones, &now.zones) {
            (Some(was), Some(now)) => places(was, now),
            _ => by_name(0, TTF_ZONES),
        };
        let stems: Vec<Option<usize>> = match (&self.stems, &now.stems) {
            (Some(was), Some(now)) => places(was, now),
            _ => by_name(1, TTF_STEMS),
        };
        if zones.iter().enumerate().chain(stems.iter().enumerate()).all(|(i, to)| *to == Some(i)) {
            return Ok(());
        }
        // An index past the list named nothing before either, and stays.
        let to = |list: &[Option<usize>], i: usize| list.get(i).copied().filter(|to| *to != Some(i));
        change_references(Some(p.command()), font, |_, named| match named {
            Named::Zone(zone) => {
                let ZoneRef::Index(i) = zone else { return false };
                let Some(to) = to(&zones, *i) else { return false };
                *zone = to.map_or(ZoneRef::Auto, ZoneRef::Index);
                true
            }
            Named::Stem(stem) => {
                let StemRef::Index(i) = stem else { return false };
                let Some(to) = to(&stems, *i) else { return false };
                *stem = to.map_or(StemRef::Auto, StemRef::Index);
                true
            }
        })?;
        Ok(())
    }
}

/// What a TrueType instruction names of the main master's lists.
enum Named<'a> {
    Zone(&'a mut ZoneRef),
    Stem(&'a mut StemRef),
}

/// Runs `change` on the zone or stem of every instruction of `font`, with the glyph's name; it says whether it changed it.
/// Instructions that cannot be read are left alone. Those that cannot be written are an error of `command`, or without one left alone too.
/// Returns the glyph's name and the hints of each layer left alone.
fn change_references(command: Option<&str>, font: &mut Font, mut change: impl FnMut(&str, Named<'_>) -> bool) -> Result<Vec<(String, Vec<Hint>)>> {
    let mut left = Vec::new();
    for at in 0..font.glyphs.len() {
        crate::work::check()?;
        let Some(glyph) = font.glyphs.as_arcs().get(at) else { continue };
        let mut changes: Vec<(usize, Vec<TtInstruction>)> = Vec::new();
        for (l, layer) in glyph.layers.iter().enumerate() {
            if layer.info.hints.is_empty() {
                continue;
            }
            let Ok(read) = tt_instructions(layer) else {
                if has_tt_instructions(layer) {
                    left.push((glyph.name.clone(), layer.info.hints.clone()));
                }
                continue;
            };
            let mut list: Vec<TtInstruction> = read.into_iter().map(|(_, t)| t).collect();
            let mut changed = false;
            for t in &mut list {
                changed |= match &mut t.kind {
                    TtKind::Snap { zone } => change(&glyph.name, Named::Zone(zone)),
                    TtKind::Stem { stem, .. } => change(&glyph.name, Named::Stem(stem)),
                    _ => false,
                };
            }
            if changed {
                changes.push((l, list));
            }
        }
        if changes.is_empty() {
            continue;
        }
        let Some(mut glyph) = font.glyphs.get_mut_at(at) else { continue };
        let name = glyph.name.clone();
        for (l, list) in changes {
            if let Some(layer) = glyph.layers.get_mut(l) {
                match (set_tt_instructions(layer, &list), command) {
                    (Ok(()), _) => {}
                    (Err(e), Some(command)) => {
                        return Err(EngineError::BadParams { command: command.into(), message: format!("glyph `{name}`: {e}") });
                    }
                    (Err(_), None) => left.push((name.clone(), layer.info.hints.clone())),
                }
            }
        }
    }
    Ok(left)
}

/// Whether the instructions of two layers are the same but for the zones and stems they name.
pub(super) fn same_but_references(one: &Layer, other: &Layer) -> bool {
    let without = |layer: &Layer| -> Option<Vec<Hint>> {
        let mut list: Vec<TtInstruction> = tt_instructions(layer).ok()?.into_iter().map(|(_, t)| t).collect();
        for t in &mut list {
            match &mut t.kind {
                TtKind::Snap { zone } => *zone = ZoneRef::Auto,
                TtKind::Stem { stem, .. } => *stem = StemRef::Auto,
                _ => {}
            }
        }
        let mut layer = layer.clone();
        set_tt_instructions(&mut layer, &list).ok()?;
        Some(layer.info.hints.clone())
    };
    without(one).is_some_and(|hints| Some(hints) == without(other))
}

/// A list of zones or stems: the definitions of its entries, where the font's make it, and their names.
#[derive(Clone)]
struct NamedList<T> {
    ids: Option<Vec<T>>,
    names: Vec<String>,
}

impl<T: PartialEq> NamedList<T> {
    fn len(&self) -> usize {
        self.ids.as_ref().map_or(self.names.len(), Vec::len)
    }

    /// Where each entry stands in `to`: that of the same definition, which `same` finds, or, where a master of either font lists its own,
    /// the one of the same name. The names of derived lists are no help between two of them: those of unnamed stems are made from their
    /// places.
    fn places(&self, to: &Self, same: fn(&[T], &[T]) -> Vec<Option<usize>>) -> Vec<Option<usize>> {
        if let (Some(was), Some(now)) = (&self.ids, &to.ids) {
            return same(was, now);
        }
        let once = |list: &[String], name: &str| !name.is_empty() && list.iter().filter(|other| *other == name).count() == 1;
        let place = |(i, name): (usize, &String)| {
            if once(&self.names, name) && once(&to.names, name) {
                return to.names.iter().position(|other| other == name);
            }
            // Nothing tells several with one name apart, or those without, but their places, and these only while none came or went.
            (self.names.len() == to.names.len() && to.names.get(i) == Some(name)).then_some(i)
        };
        self.names.iter().enumerate().map(place).collect()
    }
}

/// A zone of a derived list, as it can be found in the list of another font.
#[derive(Clone, Copy, PartialEq)]
enum ZoneKey {
    Metric(MetricId),
    Own(AlignmentZone),
}

/// Where each zone of `was` stands in `now`. One of a master's own is the one at the same position with the same size, or, where both
/// masters have as many, the one in its turn that `was` does not have: it was edited there.
fn zone_places(was: &[ZoneKey], now: &[ZoneKey]) -> Vec<Option<usize>> {
    let place = |(i, zone): (usize, &ZoneKey)| if now.get(i) == Some(zone) { Some(i) } else { now.iter().position(|other| other == zone) };
    let mut found: Vec<Option<usize>> = was.iter().enumerate().map(place).collect();
    let own =
        |list: &[ZoneKey]| -> Vec<usize> { list.iter().enumerate().filter(|(_, zone)| matches!(zone, ZoneKey::Own(_))).map(|(i, _)| i).collect() };
    let (before, after) = (own(was), own(now));
    if before.len() == after.len() {
        for (i, to) in before.into_iter().zip(after) {
            if let Some(place) = found.get_mut(i)
                && place.is_none()
                && now.get(to).is_some_and(|zone| !was.contains(zone))
            {
                *place = Some(to);
            }
        }
    }
    found
}

/// The two lists that the TrueType instructions of a font name by place, for fonts whose glyphs come together ([`JoinedReferences`]).
#[derive(Clone)]
pub(super) struct ReferenceLists {
    zones: NamedList<ZoneKey>,
    stems: NamedList<StemId>,
}

impl ReferenceLists {
    pub(super) fn of(font: &Font) -> Self {
        let HintLists { main, zones, stems, .. } = HintLists::of(font);
        let main = font.masters.iter().find(|m| m.id == main);
        let names = |key: &str| main.map(|m| list_names(font, m, key)).unwrap_or_default();
        let key = |zone: ZoneSource| match zone {
            ZoneSource::Metric(id) => ZoneKey::Metric(id),
            ZoneSource::Own(i) => ZoneKey::Own(main.and_then(|m| m.zones.get(i)).copied().unwrap_or_default()),
        };
        let zones = zones.map(|zones| zones.into_iter().map(key).collect());
        Self { zones: NamedList { ids: zones, names: names(TTF_ZONES) }, stems: NamedList { ids: stems, names: names(TTF_STEMS) } }
    }
}

/// Gives the layers of `font` the instructions of the file where they store the same hints as there: a comparison by what is stored does
/// not list such a layer, though the file can mean another zone or stem by the same number. `font` is `stored` with its instructions
/// pointed at other lists, and `counterpart` returns the file's layer for one of `stored` (by the index of its glyph), as it is stored
/// and as it was pointed at those lists. A locked glyph takes only what leaves it as it is stored.
pub(super) fn take_unlisted<'f>(font: &mut Font, stored: &Font, counterpart: impl Fn(usize, &Layer) -> Option<(&'f Layer, &'f Layer)>) -> Result<()> {
    for at in 0..stored.glyphs.len() {
        crate::work::check()?;
        let Some((was, now)) = stored.glyphs.as_arcs().get(at).zip(font.glyphs.as_arcs().get(at)) else { continue };
        let mut changes: Vec<(usize, Vec<Hint>)> = Vec::new();
        for (l, (layer, now)) in was.layers.iter().zip(&now.layers).enumerate() {
            if layer.info.hints.is_empty() {
                continue;
            }
            let Some((theirs, pointed)) = counterpart(at, layer) else { continue };
            let pointed = &pointed.info.hints;
            let held = was.info.locked && *pointed != layer.info.hints;
            if held || theirs.info.hints != layer.info.hints || now.info.hints == *pointed {
                continue;
            }
            let mut hints = layer.info.hints.clone();
            hints.iter_mut().zip(pointed).for_each(|(hint, by)| hint.say(by.clone()));
            changes.push((l, hints));
        }
        if changes.is_empty() {
            continue;
        }
        let Some(mut glyph) = font.glyphs.get_mut_at(at) else { continue };
        for (l, hints) in changes {
            if let Some(layer) = glyph.layers.get_mut(l) {
                layer.info.hints = hints;
            }
        }
    }
    Ok(())
}

/// The first of the places that stand for a zone or stem the joined font does not have, until [`JoinedReferences::finish`].
/// Hinting refuses lists far shorter than this.
const NO_PLACE: usize = 1 << 24;

/// The zones and stems that instructions name, where a font takes glyphs from another one: each font's instructions count by its own
/// lists, and the result has one. Both are pointed at the lists of the result before the glyphs come together, so that it does not
/// matter which side an instruction is from. Fonts that are pointed at the same lists by one of these can also be compared: what those
/// lists do not have gets one place, whichever of the fonts names it.
#[derive(Default)]
pub(super) struct JoinedReferences {
    /// What the places from [`NO_PLACE`] on stand for: "zone" or "stem", and the name; `None` for a number that named nothing.
    missing: Vec<(&'static str, Option<String>)>,
    /// Whether an instruction has such a place.
    used: bool,
    /// The glyph's name and the hints of each layer whose instructions could not be pointed at other lists.
    left: Vec<(String, Vec<Hint>)>,
    /// The lists of the fonts so far, with the places their zones and stems got.
    seen: Vec<(ReferenceLists, [Vec<usize>; 2])>,
}

impl JoinedReferences {
    /// Points the instructions of the glyphs of `font`, which count by the lists `from`, at the lists `to`. Whether that can have
    /// changed any.
    pub(super) fn point(&mut self, font: &mut Font, from: &ReferenceLists, to: &ReferenceLists) -> Result<bool> {
        let mut zones = from.zones.places(&to.zones, zone_places);
        let mut stems = from.stems.places(&to.stems, places);
        for (lists, [of_zones, of_stems]) in &self.seen {
            fill_in(&mut zones, &from.zones.places(&lists.zones, zone_places), of_zones);
            fill_in(&mut stems, &from.stems.places(&lists.stems, places), of_stems);
        }
        let zones = self.targets("zone", zones, &from.zones.names);
        let stems = self.targets("stem", stems, &from.stems.names);
        self.seen.push((from.clone(), [zones.0.clone(), stems.0.clone()]));
        let stays = |(targets, _): &(Vec<usize>, usize), was: usize, now: usize| now <= was && targets.iter().enumerate().all(|(i, to)| *to == i);
        if stays(&zones, from.zones.len(), to.zones.len()) && stays(&stems, from.stems.len(), to.stems.len()) {
            return Ok(false);
        }
        // An index past the list named nothing. It stays, unless there is an entry at that place now.
        let target = |(targets, nothing): &(Vec<usize>, usize), now: usize, i: usize| {
            targets.get(i).copied().unwrap_or(if i < now || i >= NO_PLACE { *nothing } else { i })
        };
        let used = &mut self.used;
        let mut repoint = |place: &mut usize, to: usize| {
            *used |= to >= NO_PLACE;
            std::mem::replace(place, to) != to
        };
        let left = change_references(None, font, |_, named| match named {
            Named::Zone(ZoneRef::Index(i)) => {
                let to = target(&zones, to.zones.len(), *i);
                repoint(i, to)
            }
            Named::Stem(StemRef::Index(i)) => {
                let to = target(&stems, to.stems.len(), *i);
                repoint(i, to)
            }
            _ => false,
        })?;
        self.left.extend(left);
        Ok(true)
    }

    /// The places of the entries of a list, called `names`, with one that stands for its entry where there is none, and the place for what
    /// named nothing.
    fn targets(&mut self, kind: &'static str, places: Vec<Option<usize>>, names: &[String]) -> (Vec<usize>, usize) {
        let missing = &mut self.missing;
        let mut new = |name: Option<String>| {
            missing.push((kind, name));
            NO_PLACE.saturating_add(missing.len()).saturating_sub(1)
        };
        let to = |(i, to): (usize, Option<usize>)| to.unwrap_or_else(|| new(Some(names.get(i).cloned().unwrap_or_default())));
        let targets = places.into_iter().enumerate().map(to).collect();
        let nothing = missing.iter().position(|(of, name)| *of == kind && name.is_none());
        let nothing = nothing.unwrap_or_else(|| {
            missing.push((kind, None));
            missing.len().saturating_sub(1)
        });
        (targets, NO_PLACE.saturating_add(nothing))
    }

    /// Sets the instructions of `font`, the result, that name a zone or stem it does not have to Auto, and returns what to tell the user.
    /// Those of `file`, the font it took glyphs from, change alike, so that the two can still be compared.
    pub(super) fn finish(self, font: &mut Font, file: &mut Font) -> Result<Vec<String>> {
        if !self.used && self.left.is_empty() {
            return Ok(Vec::new());
        }
        let mut glyphs: BTreeMap<(&'static str, Option<&str>), BTreeSet<String>> = BTreeMap::new();
        let mut to_auto = |glyph: &str, named: Named<'_>, told: bool| {
            let i = match &named {
                Named::Zone(ZoneRef::Index(i)) | Named::Stem(StemRef::Index(i)) => *i,
                _ => return false,
            };
            let Some((kind, name)) = i.checked_sub(NO_PLACE).and_then(|nth| self.missing.get(nth)) else { return false };
            if told {
                glyphs.entry((*kind, name.as_deref())).or_default().insert(glyph.to_string());
            }
            match named {
                Named::Zone(zone) => *zone = ZoneRef::Auto,
                Named::Stem(stem) => *stem = StemRef::Auto,
            }
            true
        };
        change_references(None, font, |glyph, named| to_auto(glyph, named, true))?;
        change_references(None, file, |glyph, named| to_auto(glyph, named, false))?;
        let say = |((kind, name), glyphs): (&(&'static str, Option<&str>), &BTreeSet<String>)| {
            let which = match name {
                None => format!("a {kind} by a number that stood for none"),
                Some("") => format!("a {kind} without a name, which the font does not have now"),
                Some(name) => format!("the {kind} `{name}`, which the font does not have now"),
            };
            format!("the TrueType instructions of {} name {which}: they are set to Auto", first_and_more(glyphs.iter().map(String::as_str)))
        };
        let mut told: Vec<String> = glyphs.iter().map(say).collect();
        let stays = |(name, hints): &&(String, Vec<Hint>)| font.glyph(name).is_some_and(|g| g.layers.iter().any(|l| l.info.hints == *hints));
        let left: BTreeSet<&str> = self.left.iter().filter(stays).map(|(name, _)| name.as_str()).collect();
        if !left.is_empty() {
            let of = first_and_more(left.into_iter());
            told.push(format!("the TrueType instructions of {of} cannot be read and stay as they are: they can name other zones and stems now"));
        }
        Ok(told)
    }
}

/// Most zones or stems [`list_names`] names; hinting refuses longer lists.
const MAX_LIST_NAMES: usize = 1_024;

/// The names of master `m`'s TTFZones or TTFStems (`key`), or of the zones or stems it has without.
fn list_names(font: &Font, m: &Master, key: &str) -> Vec<String> {
    match m.params.get(key) {
        Some(list) => {
            let name = |entry: &Plist| match entry {
                Plist::Dict(d) => d.get("name").and_then(Plist::as_str).unwrap_or_default().to_string(),
                _ => String::new(),
            };
            list.as_array().map(|a| a.items.iter().take(MAX_LIST_NAMES).map(name).collect()).unwrap_or_default()
        }
        None if font.metrics.len().saturating_add(m.zones.len()).max(font.stems.len()) > MAX_LIST_NAMES => Vec::new(),
        None if key == TTF_ZONES => derived_tt_zones(font, m).into_iter().map(|z| z.name).collect(),
        None => derived_tt_stems(font, m).into_iter().map(|s| s.name).collect(),
    }
}

/// Gives the entries of a list that have no place the one that `places`, theirs in another list, got (`targets`).
fn fill_in(found: &mut [Option<usize>], places: &[Option<usize>], targets: &[usize]) {
    for (found, place) in found.iter_mut().zip(places) {
        *found = found.or_else(|| targets.get((*place)?).copied());
    }
}

/// "`A`", "`A` and 2 more glyphs".
pub(super) fn first_and_more<'a>(mut glyphs: impl ExactSizeIterator<Item = &'a str>) -> String {
    let first = glyphs.next().unwrap_or_default();
    match glyphs.len() {
        0 => format!("`{first}`"),
        1 => format!("`{first}` and 1 more glyph"),
        n => format!("`{first}` and {n} more glyphs"),
    }
}

/// Where each entry of `was` stands in `now`.
fn places<T: PartialEq>(was: &[T], now: &[T]) -> Vec<Option<usize>> {
    was.iter().map(|one| now.iter().position(|other| other == one)).collect()
}

// ── shared ──────────────────────────────────────────────────────────────────────────────────────

/// The masters the `masters` parameter names, each once; at least one.
fn masters(p: &Params, font: &Font) -> Result<Vec<usize>> {
    let value = p.get("masters").ok_or_else(|| p.bad("`masters` is required: master ids, names or indexes"))?;
    let refs = target::parse_list(value).map_err(|e| p.bad(format!("`masters`: {e}")))?;
    let found = target::masters(font, &refs).map_err(|e| p.bad(format!("`masters`: {e}")))?;
    if found.is_empty() {
        return Err(p.bad("`masters` names no master"));
    }
    Ok(found)
}

/// The master the optional parameter `key` names.
fn one_master<'f>(p: &Params, font: &'f Font, key: &str) -> Result<Option<&'f Master>> {
    let Some(value) = p.get(key) else { return Ok(None) };
    let r = target::parse(value).map_err(|e| p.bad(format!("`{key}`: {e}")))?;
    let i = target::master(font, &r).map_err(|e| p.bad(format!("`{key}`: {e}")))?;
    font.masters.get(i).map(Some).ok_or_else(|| p.bad(format!("`{key}`: there is no master #{i}")))
}

/// A name parameter: `None` when absent or empty, else a usable name.
fn opt_name(p: &Params, key: &str) -> Result<Option<String>> {
    let Some(text) = p.opt_str(key)? else { return Ok(None) };
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.len() > MAX_NAME_LEN {
        return Err(p.bad(format!("`{key}` is longer than {MAX_NAME_LEN} bytes")));
    }
    if text.chars().any(char::is_control) {
        return Err(p.bad(format!("`{key}` contains a control character")));
    }
    Ok(Some(text.to_string()))
}

/// The `scope` parameter: `None` when absent or empty, else a glyph predicate that parses.
fn opt_scope(p: &Params) -> Result<Option<String>> {
    let Some(text) = p.opt_str("scope")? else { return Ok(None) };
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    glyphcraft_glyphquery::parse_predicate(text).map_err(|e| p.bad(format!("`scope`: {e}")))?;
    Ok(Some(text.to_string()))
}

/// At most 64 characters of untrusted text, for messages.
fn clip(text: &str) -> String {
    let mut out: String = text.chars().take(64).collect();
    if out.len() < text.len() {
        out.push('…');
    }
    out
}

// ── new documents ───────────────────────────────────────────────────────────────────────────────

/// The Arabic default metrics at 1000 units per em: category (empty for a named metric without
/// one), name, position, zone.
const ARABIC: [(&str, Option<&str>, f64, f64); 6] = [
    (metric::ASCENDER, None, 800.0, 16.0),
    ("", Some("Alef Height"), 700.0, 16.0),
    ("", Some("Joining Line"), 150.0, 0.0),
    (metric::BASELINE, None, 0.0, -16.0),
    (metric::DESCENDER, None, -200.0, -16.0),
    ("", Some("Meem Depth"), -250.0, -16.0),
];

/// Gives a new font the default metrics of the scripts chosen for it: the Arabic set when the
/// scripts include Arabic and not Latin, else the font's own set with Italic Angle (0°) added.
pub(crate) fn script_defaults<'a>(font: &mut Font, scripts: impl IntoIterator<Item = &'a str>) {
    let (mut arabic, mut latin) = (false, false);
    for script in scripts {
        arabic |= script.eq_ignore_ascii_case("arabic");
        latin |= script.eq_ignore_ascii_case("latin");
    }
    if arabic && !latin {
        font.metrics = ARABIC.iter().map(|(kind, name, _, _)| MetricDef { name: name.map(str::to_string), ..MetricDef::new(kind) }).collect();
        let values = font.metrics.at(ARABIC.iter().map(|(_, _, pos, over)| MetricValue { pos: *pos, over: *over }));
        for m in Arc::make_mut(&mut font.masters).iter_mut() {
            m.metric_values = values.clone();
        }
    } else if !font.metrics.iter().any(|d| d.kind == metric::ITALIC_ANGLE) {
        font.metrics.edit().push(MetricDef::new(metric::ITALIC_ANGLE));
        write_down_metrics(font);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_of_a_master_is_found_by_what_it_is_and_an_edited_one_in_its_turn() {
        let own = |pos: f64, size: f64| ZoneKey::Own(AlignmentZone { pos, size });
        let metric = ZoneKey::Metric(MetricId::default());
        let was = [metric, own(-16.0, -10.0), own(500.0, 10.0)];
        assert_eq!(zone_places(&was, &[own(-200.0, -10.0), own(-16.0, -10.0), own(500.0, 10.0)]), [None, Some(1), Some(2)]);
        assert_eq!(zone_places(&was, &[own(500.0, 10.0), own(-16.0, -10.0)]), [None, Some(1), Some(0)]);
        assert_eq!(zone_places(&was, &[metric, own(-18.0, -10.0), own(500.0, 10.0)]), [Some(0), Some(1), Some(2)]);
        assert_eq!(zone_places(&was, &[metric, own(500.0, 10.0), own(700.0, 10.0)]), [Some(0), None, Some(1)]);
        let twice = [own(500.0, 10.0), own(500.0, 10.0)];
        assert_eq!(zone_places(&twice, &twice), [Some(0), Some(1)]);
    }

    #[test]
    fn entries_without_a_name_of_their_own_go_by_place_only_while_none_came_or_went() {
        let list = |names: &[&str]| NamedList::<StemId> { ids: None, names: names.iter().map(|name| name.to_string()).collect() };
        let was = list(&["", "thin", "bar", "bar"]);
        assert_eq!(was.places(&list(&["", "bar", "thin", "bar"]), places), [Some(0), Some(2), None, Some(3)]);
        assert_eq!(was.places(&list(&["", "", "thin", "bar", "bar"]), places), [None, Some(2), None, None]);
    }
}
