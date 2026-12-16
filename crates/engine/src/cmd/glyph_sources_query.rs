//! The Glyph Sources panel's rows as a query (H3.q.10): command `interpolation.glyphSources`.
//!
//! It is `view.showSourceInfluence` with the location taken from an instance as well, and with what the
//! panel adds to each source: whether it can be deleted and how it differs from the layers it should
//! interpolate with.

use glyphcraft_fontinfo::target;
use glyphcraft_interp::Designspace;
use glyphcraft_interp::compat::Mismatch;
use serde_json::{Map, Value, json};

use super::glyph_sources::show_source_influence;
use super::*;
use crate::interp_cache::SessionInterpExt as _;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "interpolation.glyphSources",
        "Glyph Sources",
        [],
        None,
        "{glyph: name, location?: {tag: number} (internal coordinates; an axis left out takes the origin master's value), instance?: id|name|index (the location of that instance; not with `location`)} the glyph's sources and each one's share of the interpolated glyph at the location (the variation model's scalar weights, summing to 1), the inactive ones marked, and the masters the glyph has no layer for → {glyph, location: {tag: number}, external: {tag: number}, instance?: {index, name}, sources: [{layer, master, name, kind: \"master\" | \"intermediate\" | \"alternate\", location, active, origin, weight, deletable: bool (no master layer), mismatch: string (how the layer differs from those it should interpolate with; empty when it does not)}], missing: [{master, name}], sourceThere: bool (a master or intermediate source stands at the location)}",
        has_doc,
        glyph_sources
    )]
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * (1.0 + b.abs())
}

fn glyph_sources(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("interpolation.glyphSources", raw)?;
    let glyph = p.str("glyph")?.to_string();
    if p.get("instance").is_some() && p.get("location").is_some() {
        return Err(p.bad("give `location` or `instance`, not both"));
    }
    let font = s.font()?;
    let ds = Designspace::new(font).map_err(|e| p.bad(format!("the font's axes and masters cannot interpolate: {e}")))?;
    let mut params = json!({"glyph": glyph});
    let mut instance = Value::Null;
    if let Some(v) = p.get("instance") {
        let r = target::parse(v).map_err(|e| p.bad(e.to_string()))?;
        let i = target::instance(font, &r).map_err(|e| p.bad(e.to_string()))?;
        let inst = font.instances.get(i).ok_or_else(|| p.bad(format!("there is no instance number {i}")))?;
        let at = ds.instance_location(font, i).map_err(|e| p.bad(format!("instance `{}`: {e}", target::instance_name(inst))))?;
        let mut location = Map::new();
        for (a, v) in ds.axes().iter().zip(&at.0) {
            location.insert(a.tag.clone(), json!(v));
        }
        params.as_object_mut().map(|o| o.insert("location".into(), Value::Object(location)));
        instance = json!({"index": i, "name": target::instance_name(inst)});
    } else if let Some(v) = p.get("location") {
        params.as_object_mut().map(|o| o.insert("location".into(), v.clone()));
    }
    let mut out = show_source_influence(s, &params)?;

    let font = s.font()?.clone();
    let mut external = Map::new();
    let internal: Vec<(String, f64)> = ds
        .axes()
        .iter()
        .map(|a| (a.tag.clone(), out.get("location").and_then(|l| l.get(&a.tag)).and_then(Value::as_f64).unwrap_or(a.internal.default)))
        .collect();
    for (a, (tag, v)) in ds.axes().iter().zip(&internal) {
        external.insert(tag.clone(), json!(a.map.to_user(*v)));
    }
    let compat = if s.compat_indicators() { s.glyph_compat(&glyph) } else { None };
    let mismatch = |layer: &str| -> String {
        let found: Option<&Mismatch> = compat.iter().flat_map(|c| &c.first_mismatch).find(|m| m.layer_b == layer);
        found.map(|m| m.describe(&font)).unwrap_or_default()
    };
    let mut there = false;
    if let Some(sources) = out.get_mut("sources").and_then(Value::as_array_mut) {
        for row in sources {
            let kind = row.get("kind").and_then(Value::as_str).unwrap_or_default().to_string();
            let layer = row.get("layer").and_then(Value::as_str).unwrap_or_default().to_string();
            let here =
                internal.iter().all(|(tag, v)| row.get("location").and_then(|l| l.get(tag)).and_then(Value::as_f64).is_some_and(|x| near(x, *v)));
            there |= kind != "alternate" && here;
            if let Some(o) = row.as_object_mut() {
                o.insert("deletable".into(), json!(kind != "master"));
                o.insert("mismatch".into(), json!(mismatch(&layer)));
            }
        }
    }
    if let Some(o) = out.as_object_mut() {
        o.insert("external".into(), Value::Object(external));
        o.insert("sourceThere".into(), json!(there));
        if !instance.is_null() {
            o.insert("instance".into(), instance);
        }
    }
    Ok(out)
}
