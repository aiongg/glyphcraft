//! Designspace helpers (M9.36). Rows: `font.setMasterLocations`, `glyph.replaceWithInstance`,
//! `font.addVariation`, `font.mergeFontsToMasters`.
//!
//! | Command | What it does |
//! |---|---|
//! | Set Master Locations | maps the design coordinates on one axis through a table, or a scale and an offset |
//! | Adjust by Variation | replaces master layers with the glyph interpolated or extrapolated at another location |
//! | Add Variation | copies a master onto an axis (a new one, or one the font has) and runs commands on the copy |
//! | Merge Fonts to Masters | opens a new document with one master for each single-master font |
//!
//! Every coordinate here is a design (internal) coordinate.
//!
//! Set Master Locations moves the masters and the instances. When it moves the whole font (no
//! `masters` or `instances` list), everything else that holds a design coordinate on the axis
//! moves through the same map, so every source keeps its place relative to the masters: the
//! virtual masters, the intermediate layers, the alternate layers' ranges, the component
//! locations, the internal side of the axis's Axis Mappings (the font's and those of the variable
//! font settings), the cross-axis mappings, the conditions of a designspace's rules, and the Local
//! Interpolation and InterpolationWeightY values.
//!
//! Merge Fonts to Masters places each font by its weight class (`wght`, the class value) and its
//! width class (`wdth`, the percentage the class stands for). An axis is made only for a class
//! the fonts differ in. The new font is a copy of the first font with the masters, metric, stem
//! and number definitions, glyph layers and kerning of all of them, and one instance per font at
//! its master. What a font says of its own axes and of its designspace does not come along, except on
//! an axis that carries over ([`super::merged_layers`]); a glyph has the kerning groups of the first font that has it,
//! and the kerning of the others is made to fit them ([`super::kern_carry`]).

pub use glyphcraft_engine_base::cmd::variation_tools::*;

use std::sync::Arc;

use glyphcraft_fontinfo::{MAX_MASTERS, target};
use glyphcraft_interp::GlyphSources;
use glyphcraft_interp::designspace::{Designspace, Location};
use glyphcraft_interp::instance::{InterpOptions, ModelKind, interpolate_layer, source_weights};
use glyphcraft_interp::params::{self as iparams, AXIS_MAPPINGS, AxisLocationEntry};
use glyphcraft_interp::places::Places;
use glyphcraft_model::axes::{self};
use glyphcraft_model::plist::{Num, Str, Value as PValue};
use glyphcraft_model::{Axis, AxisId, AxisRule, Family, Font, Layer, MAX_COORDINATE, Master, Params as ModelParams, Shape, fc_keys};
use serde_json::{Map, Value, json};

use super::common::{LOCKED, in_range, only_locked};
use super::*;
use crate::EngineError;
use crate::assets::ImageBase;
use crate::params::{Params, kind};

/// Most points a `map` table holds.
pub const MAX_MAP_POINTS: usize = 1_024;
/// Smallest `scale` in size: a smaller one would merge locations that differ.
const MIN_SCALE: f64 = 1e-6;
/// Largest `scale` in size.
const MAX_SCALE: f64 = 1e6;
/// Most commands Add Variation runs on its new master.
pub const MAX_VARIATION_STEPS: usize = 1_000;
/// The text in Add Variation's command parameters that stands for the new master's id.
pub const MASTER_PLACEHOLDER: &str = "$master";

/// How deep into a step's parameters the placeholder is looked for.
const MAX_PLACEHOLDER_DEPTH: usize = 64;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.setMasterLocations",
            "Set Master Locations…",
            ["Font"],
            None,
            "{axis: tag|name, map?: [{from: number, to: number}] (at most 1024), scale?: number, offset?: number, masters?: [id|name|index], instances?: [id|name|index]} change the design coordinates on one axis in one step. `map` is a table: a coordinate equal to a `from` becomes its `to`, one between two entries is placed proportionally, one beyond the ends follows the nearest pair (a single entry shifts every coordinate); the `to` values must rise, or fall, with `from`. Otherwise each coordinate becomes coordinate × scale + offset (scale 1 and offset 0 when left out). Without `masters` and `instances` every master and instance moves, and so do the virtual masters, the intermediate layers, the alternate layers' ranges, the component locations, the internal values of the axis's Axis Mappings (the font's and the variable font settings'), the cross-axis mappings, the conditions of the rules of the designspace the font was read from, and the Local Interpolation and InterpolationWeightY values; with either list only the masters and instances named move. A coordinate pushed beyond ±1000000 is refused → {axis, masters: [id], instances: [index], virtualMasters: number, layers: number, axisMappings: bool}",
            has_doc,
            set_master_locations
        ),
        cmd!(
            "glyph.replaceWithInstance",
            "Adjust by Variation",
            ["Glyph"],
            None,
            "{glyphs?: [name], master?: id|name|index, location: {axisTag: number}, relative?: bool = false} replace each glyph's master layer with the glyph interpolated, or extrapolated, at another design location: absolute coordinates, or offsets from the master's own location when `relative`; axes left out keep the master's value. The width, shapes, anchors and vertical metrics change; the layer keeps everything else. `master` defaults to the first master; without `glyphs`, every glyph with a layer for it. Locked glyphs, glyphs without a layer for the master and glyphs whose layers cannot interpolate are skipped with the reason; when none is left the command is refused, but not when all of them are locked → {master, location: {tag: number}, glyphs: [name], skipped: [{glyph, reason}]}",
            has_doc,
            replace_with_instance
        )
        .targets(&[crate::params::TargetKind::Glyphs]),
        cmd!(
            "font.addVariation",
            "Add Variation…",
            ["Font"],
            None,
            "{axis: tag | {tag: string, name?: string}, location: number, from?: id|name|index, name?: string, start?: number, style?: bool, keepWidths?: bool, commands?: [{command: id, params?: object}] (at most 1000)} copy a master (the first one by default) with its layers and kerning, as font.master.duplicate does, and place the copy at `location` on the axis. An axis the font lacks is added first, with every other master, instance and virtual master at `start` (default 0) on it; an axis the font has takes no `start`. A copy of a master with an Axis Location gets the external coordinate of `location` in it, read off the axis's map and beyond its ends along the nearest segment; on a new axis every Axis Location gets the design coordinate. The copy is called `name`, else the original's name, the axis name and the location. Then each command runs, in order, with every text \"$master\" in its params replaced by the copy's id. At the end the metrics keys are applied in the copy, as glyph.updateMetrics with `keepComposites` does. With `keepWidths` (default false) every glyph of the copy then gets the advance width it has in the original, its left side staying where it is. With `style` (default false) the copy also gets a static instance of its name, so that it becomes a file; a font without static instances gets one for every master, since a font that has any writes only those. One undo step; when a command fails, nothing changes → {master: {id, name, index}, axis: {tag, name, added}, results: [value], warnings: [string]}",
            has_doc,
            add_variation
        )
        .own_text(const { &["results"] }),
        cmd!(
            "font.mergeFontsToMasters",
            "Merge Fonts to Masters",
            ["Font"],
            None,
            "{fonts: [document title, path or reference] (2 to 256), family?: string} open a new font with one master for each font given. Each font needs one master and the same units per em. Each is placed by its weight class (the `weightClass` parameter of its master or font, else its first static instance's class; 400 when it has none) on a `wght` axis and by its width class (as a percentage: 100 is normal) on a `wdth` axis; an axis is made only for a class the fonts differ in, and two fonts at the same place are refused. The new font is a copy of the first one with every font's master (metric, stem and number values matched by definition), glyph layers (background and special layers included; an intermediate or alternate layer on an axis the new font does not have, or has at another place for its font, becomes a backup layer), kerning and one static instance at its master; a master whose name an earlier font's master has is called `name copy`; a glyph some fonts lack has no layer for their masters. A glyph is in the kerning groups it has in the first font that has it: where another font groups it differently, that font's group kerning becomes pairs of glyphs with the same values. Images name the same files on disk. The rules and location labels of a designspace and every Axis Location are left out → {title, axes: [tag], masters: [{id, name, location: {tag: number}}], instances: number, glyphs: number, warnings: [string]}",
            always,
            merge_fonts_to_masters
        )
        .files(const { &[FileParam::read("fonts").document()] }),
    ]
}

// ── Shared ──────────────────────────────────────────────────────────────────────────────────────

/// The options instances interpolate with: the model the font's Font Type asks for.
fn interp_options(font: &Font) -> InterpOptions {
    let model = if font.info.settings.font_type.as_deref() == Some("variable") { ModelKind::Variable } else { ModelKind::Default };
    InterpOptions { model, ..InterpOptions::default() }
}

/// The index of the axis `name` gives by tag, else by name.
fn axis_index(p: &Params, font: &Font, key: &str, name: &str) -> Result<usize> {
    font.axes.iter().position(|a| a.tag == name).or_else(|| font.axes.iter().position(|a| a.name == name)).ok_or_else(|| {
        let tags: Vec<&str> = font.axes.iter().map(|a| a.tag.as_str()).collect();
        p.bad(format!("`{key}`: the font has no axis `{name}` (its axes: {})", if tags.is_empty() { "none".to_string() } else { tags.join(", ") }))
    })
}

/// A location as `{tag: value}`, in the font's axis order.
fn location_json(font: &Font, location: &[f64]) -> Value {
    Value::Object(font.axes.iter().zip(location).map(|(a, v)| (a.tag.clone(), json!(v))).collect::<Map<String, Value>>())
}

/// The masters a parameter names, each once; `None` when it is absent.
fn master_list(p: &Params, font: &Font, key: &str) -> Result<Option<Vec<usize>>> {
    let Some(raw) = p.get(key) else { return Ok(None) };
    if let Value::Array(a) = raw
        && a.len() > MAX_MASTERS
    {
        return Err(p.bad(format!("`{key}` holds {} targets; a font has at most {MAX_MASTERS} masters", a.len())));
    }
    let refs = target::parse_list(raw).map_err(|e| p.bad(format!("`{key}`: {e}")))?;
    target::masters(font, &refs).map(Some).map_err(|e| p.bad(format!("`{key}`: {e}")))
}

/// The one master a parameter names; `None` when it is absent.
fn one_master(p: &Params, font: &Font, key: &str) -> Result<Option<usize>> {
    let Some(raw) = p.get(key) else { return Ok(None) };
    let r = target::parse(raw).map_err(|e| p.bad(format!("`{key}`: {e}")))?;
    target::master(font, &r).map(Some).map_err(|e| p.bad(format!("`{key}`: {e}")))
}

// ── font.setMasterLocations ─────────────────────────────────────────────────────────────────────

/// How Set Master Locations moves a coordinate.
#[derive(Clone, Debug, PartialEq)]
pub enum CoordinateMap {
    /// `(from, to)` pairs: `from` strictly rising, `to` strictly rising or strictly falling.
    Table(Vec<(f64, f64)>),
    Linear {
        scale: f64,
        offset: f64,
    },
}

impl CoordinateMap {
    /// Where coordinate `v` goes.
    pub fn apply(&self, v: f64) -> f64 {
        match self {
            Self::Linear { scale, offset } => v * scale + offset,
            Self::Table(points) => table_value(points, v),
        }
    }

    /// Larger coordinates come out smaller: ranges swap their ends.
    pub fn reverses(&self) -> bool {
        match self {
            Self::Linear { scale, .. } => *scale < 0.0,
            Self::Table(points) => match (points.first(), points.last()) {
                (Some(a), Some(b)) => b.1 < a.1,
                _ => false,
            },
        }
    }
}

/// `v` through the table: an entry's own value exactly, proportionally between two entries, and
/// along the nearest pair beyond the ends. One entry shifts every value by `to − from`.
fn table_value(points: &[(f64, f64)], v: f64) -> f64 {
    if let Some(&(_, to)) = points.iter().find(|pt| pt.0 == v) {
        return to;
    }
    match points {
        [] => v,
        [(from, to)] => v + (to - from),
        _ => {
            let last_pair = points.len().saturating_sub(2);
            let i = points.iter().rposition(|pt| pt.0 <= v).unwrap_or(0).min(last_pair);
            let (Some(&(x0, y0)), Some(&(x1, y1))) = (points.get(i), points.get(i + 1)) else { return v };
            if x1 == x0 {
                return y0;
            }
            y0 + (v - x0) * (y1 - y0) / (x1 - x0)
        }
    }
}

/// Reads `map`, or `scale` and `offset`.
fn parse_map(p: &Params) -> Result<CoordinateMap> {
    let table = p.opt_array("map")?;
    let scale = p.opt_f64("scale")?;
    let offset = p.opt_f64("offset")?;
    match (table, scale, offset) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => Err(p.bad("give `map`, or `scale` and `offset`, not both")),
        (None, None, None) => Err(p.bad("give `map`, or `scale` and `offset`")),
        (None, scale, offset) => {
            let scale = scale.unwrap_or(1.0);
            if !(MIN_SCALE..=MAX_SCALE).contains(&scale.abs()) {
                return Err(p.bad(format!("`scale` must be from {MIN_SCALE} to {MAX_SCALE} in size (positive or negative), got {scale}")));
            }
            let offset = offset.unwrap_or(0.0);
            if offset.abs() > 2.0 * MAX_COORDINATE {
                return Err(p.bad(format!("`offset` must be from -{} to {}", 2.0 * MAX_COORDINATE, 2.0 * MAX_COORDINATE)));
            }
            Ok(CoordinateMap::Linear { scale, offset })
        }
        (Some(list), None, None) => {
            if list.is_empty() {
                return Err(p.bad("`map` is empty"));
            }
            if list.len() > MAX_MAP_POINTS {
                return Err(p.bad(format!("`map` holds {} entries; at most {MAX_MAP_POINTS} are allowed", list.len())));
            }
            let mut points = Vec::with_capacity(list.len());
            for (i, item) in list.iter().enumerate() {
                let Value::Object(o) = item else {
                    return Err(p.bad(format!("`map[{i}]` must be an object {{from, to}}, got {}", kind(item))));
                };
                let number = |key: &str| o.get(key).and_then(Value::as_f64).filter(|v| in_range(*v));
                let (Some(from), Some(to)) = (number("from"), number("to")) else {
                    return Err(p.bad(format!("`map[{i}]` needs `from` and `to`, numbers from -{MAX_COORDINATE} to {MAX_COORDINATE}")));
                };
                points.push((from, to));
            }
            points.sort_by(|a, b| a.0.total_cmp(&b.0));
            if let Some([a, _]) = points.windows(2).find(|w| matches!(w, [a, b] if a.0 == b.0)) {
                return Err(p.bad(format!("`map` gives coordinate {} twice", a.0)));
            }
            let rising = points.windows(2).all(|w| matches!(w, [a, b] if b.1 > a.1));
            let falling = points.windows(2).all(|w| matches!(w, [a, b] if b.1 < a.1));
            if !rising && !falling {
                return Err(p.bad("`map` must keep the coordinates in order: its `to` values must all rise, or all fall, as `from` rises"));
            }
            Ok(CoordinateMap::Table(points))
        }
    }
}

/// `v` through `map`, refused when the result is beyond the coordinate limit.
fn move_value(p: &Params, map: &CoordinateMap, v: f64, what: impl FnOnce() -> String) -> Result<f64> {
    let out = map.apply(v);
    if in_range(out) { Ok(out) } else { Err(p.bad(format!("{}: coordinate {v} would become {out}, beyond ±{MAX_COORDINATE}", what()))) }
}

/// Whether a layer has a coordinate or a range on `axis`.
fn layer_on_axis(layer: &Layer, axis: AxisId) -> bool {
    let a = &layer.info.attrs;
    a.coordinates.on(axis).is_some_and(Option::is_some) || a.axis_rules.on(axis).is_some_and(|r| r.min.is_some() || r.max.is_some())
}

/// Whether a component of the layer or its background is drawn at a location that names axis `tag`.
fn component_on_axis(layer: &Layer, tag: &str) -> bool {
    let names = |shapes: &[Shape]| shapes.iter().any(|s| matches!(s, Shape::Component(c) if c.location().is_some_and(|at| at.contains_key(tag))));
    names(&layer.shapes) || layer.info.background.as_ref().is_some_and(|b| names(&b.shapes))
}

/// Moves the coordinate on axis `tag` of the locations `shapes`' components are drawn at.
fn move_component_locations(shapes: &mut [Shape], tag: &str, moved: impl Fn(f64) -> Result<f64>) -> Result<()> {
    for shape in shapes {
        let Shape::Component(c) = shape else { continue };
        let Some(mut at) = c.location() else { continue };
        let Some(value) = at.get_mut(tag) else { continue };
        *value = moved(*value)?;
        c.set_location(&at);
    }
    Ok(())
}

/// `params` (the font's, or a variable font setting's) with the internal values of axis `tag`'s
/// Axis Mappings moved; `None` when they map no such axis.
fn moved_axis_mappings(p: &Params, map: &CoordinateMap, font: &Font, params: &ModelParams, tag: &str) -> Result<Option<ModelParams>> {
    if params.get(AXIS_MAPPINGS).is_none() {
        return Ok(None);
    }
    let mut lite = font.clone();
    Arc::make_mut(&mut lite.info).params = params.clone();
    let mappings = iparams::axis_mappings(&lite).map_err(|e| p.bad(e.to_string()))?;
    let Some((_, points)) = mappings.iter().find(|(t, _)| t == tag) else { return Ok(None) };
    let points = points
        .iter()
        .map(|&(external, internal)| -> Result<(f64, f64)> {
            Ok((external, move_value(p, map, internal, || format!("the Axis Mappings point at {external}"))?))
        })
        .collect::<Result<Vec<_>>>()?;
    iparams::set_axis_mappings(params, tag, &points).map(Some).map_err(|e| p.bad(e.to_string()))
}

/// `params` with the design coordinates its Local Interpolation (one value per axis in the font's
/// order) and, for the weight axis, its InterpolationWeightY give on axis `axis` moved; `None`
/// when nothing changes. Values that do not read as coordinates stay as written.
fn moved_interpolation_values(p: &Params, map: &CoordinateMap, params: &ModelParams, axis: usize, tag: &str) -> Result<Option<ModelParams>> {
    let mut out = params.clone();
    for param in &mut out.0 {
        if param.name == LOCAL_INTERPOLATION {
            let Some(text) = param.value.as_str() else { continue };
            let mut parts: Vec<String> = text.split(';').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
            let Some(slot) = parts.iter_mut().filter(|t| !t.starts_with("include:")).nth(axis) else { continue };
            let Some(value) = slot.parse::<f64>().ok().filter(|v| in_range(*v)) else { continue };
            *slot = move_value(p, map, value, || format!("a {LOCAL_INTERPOLATION} value"))?.to_string();
            param.value = PValue::String(Str::new(parts.join("; ")));
        } else if param.name == INTERPOLATION_WEIGHT_Y && tag == "wght" {
            let Some(value) = param_number(&param.value).filter(|v| in_range(*v)) else { continue };
            let new = move_value(p, map, value, || format!("an {INTERPOLATION_WEIGHT_Y} value"))?;
            if let Some(new) = glyphcraft_model::axes::number_value(new) {
                param.value = new;
            }
        }
    }
    Ok((out != *params).then_some(out))
}

/// Moves what the font's cross-axis mappings say of axis `tag`, on both sides.
fn move_cross_axis_mappings(p: &Params, map: &CoordinateMap, font: &mut Font, tag: &str) -> Result<()> {
    let Some(before) = font.info.user_data.get(fc_keys::CROSS_AXIS_MAPPINGS).and_then(PValue::as_dict) else { return Ok(()) };
    let mut root = before.clone();
    let Some(PValue::Array(list)) = root.get_mut("mappings") else { return Ok(()) };
    for (n, item) in list.items.iter_mut().enumerate() {
        let PValue::Dict(mapping) = item else { continue };
        for side in ["input", "output"] {
            let Some(PValue::Dict(at)) = mapping.get_mut(side) else { continue };
            let Some(value) = at.get(tag).and_then(PValue::as_num).map(Num::as_f64).filter(|v| in_range(*v)) else { continue };
            let new = move_value(p, map, value, || format!("the {side} of cross-axis mapping {}", n + 1))?;
            if let Some(new) = glyphcraft_model::axes::number_value(new) {
                at.insert(tag, new);
            }
        }
    }
    Arc::make_mut(&mut font.info).user_data.0.insert(fc_keys::CROSS_AXIS_MAPPINGS, PValue::Dict(root));
    Ok(())
}

fn set_master_locations(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.setMasterLocations", v)?;
    let font = s.font()?;
    let axis = axis_index(&p, font, "axis", p.str("axis")?)?;
    let map = parse_map(&p)?;
    let named_masters = master_list(&p, font, "masters")?;
    let named_instances = match p.get("instances") {
        None => None,
        Some(raw) => {
            let refs = target::parse_list(raw).map_err(|e| p.bad(format!("`instances`: {e}")))?;
            Some(target::instances(font, &refs).map_err(|e| p.bad(format!("`instances`: {e}")))?)
        }
    };
    let whole = named_masters.is_none() && named_instances.is_none();
    // With either list given, the other names nothing.
    let masters = named_masters.unwrap_or_else(|| if whole { (0..font.masters.len()).collect() } else { Vec::new() });
    let instances = named_instances.unwrap_or_else(|| if whole { (0..font.instances.len()).collect() } else { Vec::new() });
    let (tag, axis_name) = font.axes.get(axis).map(|a| (a.tag.clone(), a.name.clone())).unwrap_or_default();
    let reverses = map.reverses();

    let (master_ids, virtual_masters, layers, mapped) = s.edit("Set Master Locations", |font| {
        let mut master_ids = Vec::with_capacity(masters.len());
        let list = Arc::make_mut(&mut font.masters);
        for &i in &masters {
            let Some(m) = list.get_mut(i) else { continue };
            let label = if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
            if let Some((id, old)) = font.axes.get(axis).and_then(|a| Some((a.id, *m.location.on(a.id)?))) {
                m.location.set(id, move_value(&p, &map, old, || format!("master `{label}`"))?);
            }
            master_ids.push(m.id.clone());
        }
        let list = Arc::make_mut(&mut font.instances);
        for &i in &instances {
            let Some(inst) = list.get_mut(i) else { continue };
            let label = if inst.name.is_empty() { format!("#{i}") } else { inst.name.clone() };
            if let Some((id, old)) = font.axes.get(axis).and_then(|a| Some((a.id, *inst.location.on(a.id)?))) {
                inst.location.set(id, move_value(&p, &map, old, || format!("instance `{label}`"))?);
            }
        }
        let (mut virtual_masters, mut layers, mut mapped) = (0usize, 0usize, false);
        if !whole {
            return Ok((master_ids, virtual_masters, layers, mapped));
        }

        let entries = iparams::virtual_masters(font).map_err(|e| p.bad(e.to_string()))?;
        let mut moved = entries.clone();
        for (n, entry) in moved.iter_mut().enumerate() {
            for (name, value) in entry.coordinates.iter_mut().filter(|(name, _)| *name == axis_name) {
                *value = move_value(&p, &map, *value, || format!("virtual master {} ({name})", n + 1))?;
                virtual_masters += 1;
            }
        }
        if moved != entries {
            let params = iparams::set_virtual_masters(&font.info.params, &moved).map_err(|e| p.bad(e.to_string()))?;
            Arc::make_mut(&mut font.info).params = params;
        }

        if let Some(params) = moved_axis_mappings(&p, &map, font, &font.info.params, &tag)? {
            Arc::make_mut(&mut font.info).params = params;
            mapped = true;
        }
        if let Some(params) = moved_interpolation_values(&p, &map, &font.info.params, axis, &tag)? {
            Arc::make_mut(&mut font.info).params = params;
        }
        for i in 0..font.instances.len() {
            let Some(own) = font.instances.get(i).map(|inst| &inst.params) else { continue };
            let with_mappings = moved_axis_mappings(&p, &map, font, own, &tag)?;
            mapped |= with_mappings.is_some();
            let with_values = moved_interpolation_values(&p, &map, with_mappings.as_ref().unwrap_or(own), axis, &tag)?;
            if let Some(params) = with_values.or(with_mappings)
                && let Some(inst) = Arc::make_mut(&mut font.instances).get_mut(i)
            {
                inst.params = params;
            }
        }
        move_cross_axis_mappings(&p, &map, font, &tag)?;
        if whole {
            glyphcraft_model::particles::move_places(font, &tag, |v| move_value(&p, &map, v, || "a name building block".to_string()))?;
        }
        super::axis_refs::move_document_rules(font, &axis_name, reverses, |v| {
            move_value(&p, &map, v, || "a condition of a designspace rule".to_string())
        })?;

        let Some(on) = font.axes.get(axis).map(|a| a.id) else { return Ok((master_ids, virtual_masters, layers, mapped)) };
        for gi in 0..font.glyphs.len() {
            let touched = font.glyphs.as_arcs().get(gi).is_some_and(|g| g.layers.iter().any(|l| layer_on_axis(l, on) || component_on_axis(l, &tag)));
            if !touched {
                continue;
            }
            let Some(mut g) = font.glyphs.get_mut_at(gi) else { continue };
            let glyph = g.name.clone();
            for layer in g.layers.iter_mut().filter(|l| layer_on_axis(l, on)) {
                let what = || format!("a special layer of glyph `{glyph}`");
                let attrs = &mut layer.info.attrs;
                if let Some(Some(value)) = attrs.coordinates.on(on).copied() {
                    attrs.coordinates.set(on, Some(move_value(&p, &map, value, what)?));
                }
                if let Some(rule) = attrs.axis_rules.on(on).copied() {
                    let min = rule.min.map(|v| move_value(&p, &map, v, what)).transpose()?;
                    let max = rule.max.map(|v| move_value(&p, &map, v, what)).transpose()?;
                    let (min, max) = if reverses { (max, min) } else { (min, max) };
                    attrs.axis_rules.set(on, AxisRule { min, max });
                }
                layers += 1;
            }
            let moved = |v: f64| move_value(&p, &map, v, || format!("a component of glyph `{glyph}`"));
            for layer in g.layers.iter_mut().filter(|l| component_on_axis(l, &tag)) {
                move_component_locations(&mut layer.shapes, &tag, moved)?;
                if let Some(background) = &mut layer.info.background {
                    move_component_locations(&mut background.shapes, &tag, moved)?;
                }
            }
        }
        Ok((master_ids, virtual_masters, layers, mapped))
    })?;
    Ok(json!({
        "axis": tag,
        "masters": master_ids,
        "instances": instances,
        "virtualMasters": virtual_masters,
        "layers": layers,
        "axisMappings": mapped,
    }))
}

// ── glyph.replaceWithInstance ───────────────────────────────────────────────────────────────────

fn replace_with_instance(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.replaceWithInstance", v)?;
    let font = s.font()?;
    let index = one_master(&p, font, "master")?.unwrap_or(0);
    let master = font.masters.get(index).ok_or_else(|| p.bad("the font has no masters"))?;
    let master_id = master.id.clone();
    let ds = Designspace::new(font).map_err(|e| p.bad(format!("the font's axes and masters cannot interpolate: {e}")))?;
    let base = ds
        .master(&master_id)
        .ok_or_else(|| p.bad(format!("master `{}` takes no part in interpolation", font.master_label(master))))?
        .location
        .clone();
    let given = p.opt_object("location")?.ok_or_else(|| p.bad("`location` is required"))?;
    if given.is_empty() {
        return Err(p.bad("`location` names no axis"));
    }
    let relative = p.bool_or("relative", false)?;
    let mut values = base.0;
    for (tag, value) in given {
        let (i, _) = ds.axis(tag).ok_or_else(|| p.bad(format!("`location`: the font has no axis `{tag}`")))?;
        let n = value
            .as_f64()
            .filter(|n| in_range(*n))
            .ok_or_else(|| p.bad(format!("`location.{tag}` must be a number from -{MAX_COORDINATE} to {MAX_COORDINATE}, got {}", kind(value))))?;
        let slot = values.get_mut(i).ok_or_else(|| p.bad(format!("the master has no coordinate on axis `{tag}`")))?;
        let new = if relative { *slot + n } else { n };
        if !in_range(new) {
            return Err(p.bad(format!("`location.{tag}`: the master's coordinate plus {n} is beyond ±{MAX_COORDINATE}")));
        }
        *slot = new;
    }
    let location = Location(values);
    ds.to_normalized(&location).map_err(|e| p.bad(e.to_string()))?;
    let names: Vec<String> = match p.opt_glyphs("glyphs", font)? {
        Some(list) if list.is_empty() => return Err(p.bad("`glyphs` is empty")),
        Some(list) => list,
        None => font.glyphs.iter().filter(|g| g.layer(&master_id).is_some()).map(|g| g.name.clone()).collect(),
    };
    let options = interp_options(font);
    let mut replaced: Vec<(String, Layer)> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    for name in &names {
        let mut skip = |reason: String| skipped.push(json!({"glyph": name, "reason": reason}));
        let Some(glyph) = font.glyph(name) else { continue };
        if glyph.info.locked {
            skip(LOCKED.into());
            continue;
        }
        let Some(layer) = glyph.layer(&master_id) else {
            skip(format!("the glyph has no layer for master `{}`", font.master_label(master)));
            continue;
        };
        let sources = match GlyphSources::of(font, &ds, name) {
            Ok(sources) => sources,
            Err(e) => {
                skip(e.to_string());
                continue;
            }
        };
        match interpolate_layer(font, &sources, &location, &options) {
            Ok(new) => {
                let mut out = layer.clone();
                out.width = new.width;
                out.shapes = new.shapes;
                out.anchors = new.anchors;
                out.info.vert_width = new.info.vert_width;
                out.info.vert_origin = new.info.vert_origin;
                let weights = source_weights(font, &sources, &location, &options).unwrap_or_default();
                glyphcraft_interp::marks::put_back(&mut out, &super::special_layers::with_a_part(glyph, &weights));
                replaced.push((name.clone(), out));
            }
            Err(e) => skip(e.to_string()),
        }
    }
    if replaced.is_empty() && !only_locked(&skipped) {
        let why =
            skipped.first().and_then(|v| v.get("reason")).and_then(Value::as_str).unwrap_or("the font has no glyph with a layer for the master");
        return Err(p.bad(format!("no glyph was adjusted: {why}")));
    }
    let location_out = location_json(font, &location.0);
    let glyphs: Vec<String> = replaced.iter().map(|(n, _)| n.clone()).collect();
    s.edit("Adjust by Variation", |font| {
        for (name, layer) in replaced {
            let mut g = font.glyph_mut(&name)?;
            if let Some(slot) = g.layer_mut(&layer.id) {
                *slot = layer;
            }
        }
        Ok(())
    })?;
    Ok(json!({"master": master_id, "location": location_out, "glyphs": glyphs, "skipped": skipped}))
}

// ── font.addVariation ───────────────────────────────────────────────────────────────────────────

/// `value` with every text equal to [`MASTER_PLACEHOLDER`] replaced by `id`.
fn put_master(value: &mut Value, id: &str, depth: usize) {
    if depth > MAX_PLACEHOLDER_DEPTH {
        return;
    }
    match value {
        Value::String(text) if *text == MASTER_PLACEHOLDER => *text = id.to_string(),
        Value::Array(items) => items.iter_mut().for_each(|v| put_master(v, id, depth + 1)),
        Value::Object(map) => map.values_mut().for_each(|v| put_master(v, id, depth + 1)),
        _ => {}
    }
}

/// The master's Axis Location, when it states a coordinate.
fn stated_location(m: &Master) -> Option<Vec<AxisLocationEntry>> {
    iparams::axis_location(&m.params).ok().flatten().filter(|entries| !entries.is_empty())
}

/// Sets the coordinate on the axis called `axis` in the Axis Location of `m`. A master without one
/// stays without.
fn state_location(p: &Params, m: &mut Master, axis: &str, location: f64) -> Result<()> {
    let Some(mut entries) = stated_location(m) else { return Ok(()) };
    match entries.iter_mut().find(|e| e.axis == axis) {
        Some(e) => e.location = location,
        None => entries.push(AxisLocationEntry { axis: axis.to_string(), location }),
    }
    m.params = iparams::set_axis_location(&m.params, &entries).map_err(|e| p.bad(e.to_string()))?;
    Ok(())
}

/// Where the drawings a font has usually stand on a new axis with this tag, and where one goes from there first. The
/// text size of a font nobody gave one is 12.
pub fn usual_places(tag: &str) -> (f64, f64) {
    match tag {
        "wght" => (400.0, 700.0),
        "wdth" => (100.0, 75.0),
        "opsz" => (12.0, 72.0),
        "slnt" => (0.0, -10.0),
        "ital" => (0.0, 1.0),
        _ => (0.0, 100.0),
    }
}

/// The width class, 1 to 9, nearest to a width in percent of the normal one.
pub fn width_class(percent: f64) -> u8 {
    let far = |class: u8| axes::width_class_value(f64::from(class)).map_or(f64::INFINITY, |v| (v - percent).abs());
    (1..=9).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(5)
}

/// Gives the master `copy` a static instance, or every master one in a font without any. On the axis `tag` the classes
/// are those of its place; otherwise they are those of the instance at `original`, which `copy` was made from.
fn add_styles(s: &mut Session, copy: &str, original: &str, tag: &str) -> Result<()> {
    let font = s.font()?;
    let count = font.axes.len();
    let place = |location: &[f64]| (0..count).map(|i| axes::design_value(location, i)).collect::<Vec<f64>>();
    let fixed = || font.instances.iter().filter(|i| i.kind.is_none());
    let alone = fixed().next().is_none();
    let like = font
        .masters
        .iter()
        .find(|m| m.id == original)
        .and_then(|m| fixed().find(|i| place(&i.location.in_order(&font.axes)) == place(&m.location.in_order(&font.axes))));
    let mut steps = Vec::new();
    for m in font.masters.iter().filter(|m| alone || m.id == copy) {
        // The class a master's place on the axis `of` stands for; the one of the instance beside it, on another axis.
        let class = |of: &str, usual: f64| {
            let known = like.map(|i| axes::instance_class_value(i, of)).filter(|_| tag != of);
            let there = || font.axes.iter().position(|a| a.tag == of).map(|i| axes::mapping(font, i).to_user(m.location.design(&font.axes, i)));
            known.or_else(there).filter(|v| v.is_finite()).unwrap_or(usual)
        };
        let name = if m.name.trim().is_empty() { &m.id } else { &m.name };
        steps.push(json!({
            "styleName": name,
            "axes": location_json(font, &place(&m.location.in_order(&font.axes))),
            "weightClass": class("wght", 400.0).round().clamp(1.0, 1000.0),
            "widthClass": width_class(class("wdth", 100.0)),
        }));
    }
    for step in steps {
        s.execute("font.instance.add", &step)?;
    }
    Ok(())
}

/// Gives every glyph of the master `copy` the advance width it has in the master `original`. The left side stays where it
/// is, so the right one takes what the commands or a metrics key changed.
fn keep_advance_widths(s: &mut Session, copy: &str, original: &str) -> Result<()> {
    let mut changes: Vec<(String, f64)> = Vec::new();
    for g in s.font()?.glyphs.iter() {
        if let Some((own, wanted)) = g.layer(copy).zip(g.layer(original)).map(|(own, wanted)| (own.width, wanted.width))
            && own != wanted
        {
            changes.push((g.name.clone(), wanted));
        }
    }
    if changes.is_empty() {
        return Ok(());
    }
    s.edit("Add Variation", |font| {
        for (name, width) in changes {
            if let Some(layer) = font.glyph_mut(&name)?.layer_mut(copy) {
                layer.width = width;
            }
        }
        Ok(())
    })
}

fn add_variation(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.addVariation", v)?;
    let font = s.font()?;
    let from = one_master(&p, font, "from")?.unwrap_or(0);
    let original = font.masters.get(from).ok_or_else(|| p.bad("the font has no masters"))?;
    let (tag, axis_name) = match p.get("axis") {
        None => return Err(p.bad("`axis` is required")),
        Some(Value::String(t)) => (t.clone(), None),
        Some(Value::Object(o)) => {
            let tag = o.get("tag").and_then(Value::as_str).ok_or_else(|| p.bad("`axis.tag` is required"))?;
            let name = match o.get("name") {
                None | Some(Value::Null) => None,
                Some(Value::String(n)) => Some(n.trim().to_string()),
                Some(other) => return Err(p.bad(format!("`axis.name` must be a string, got {}", kind(other)))),
            };
            (tag.to_string(), name)
        }
        Some(other) => return Err(p.bad(format!("`axis` must be a tag or {{tag, name?}}, got {}", kind(other)))),
    };
    let location = p.f64("location")?;
    if !in_range(location) {
        return Err(p.bad(format!("`location` must be from -{MAX_COORDINATE} to {MAX_COORDINATE}")));
    }
    let given_start = p.opt_f64("start")?.unwrap_or(0.0);
    if !in_range(given_start) {
        return Err(p.bad(format!("`start` must be from -{MAX_COORDINATE} to {MAX_COORDINATE}")));
    }
    let style = p.bool_or("style", false)?;
    let keep_widths = p.bool_or("keepWidths", false)?;
    let name = p.opt_str("name")?.map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
    let steps = p.opt_array("commands")?.map(Vec::as_slice).unwrap_or_default();
    if steps.len() > MAX_VARIATION_STEPS {
        return Err(p.bad(format!("`commands` holds {} entries; at most {MAX_VARIATION_STEPS} are allowed", steps.len())));
    }
    for (i, step) in steps.iter().enumerate() {
        match step.get("command").and_then(Value::as_str) {
            None => return Err(p.bad(format!("`commands[{i}]` has no `command`"))),
            Some(id @ ("edit.undo" | "edit.redo")) => return Err(p.bad(format!("`commands[{i}]`: `{id}` cannot run inside Add Variation"))),
            Some(id) if super::registry::find(id).is_none() => return Err(p.bad(format!("`commands[{i}]`: there is no command `{id}`"))),
            Some(_) => {}
        }
        if let Some(params) = step.get("params")
            && !params.is_object()
            && !params.is_null()
        {
            return Err(p.bad(format!("`commands[{i}].params` must be an object, got {}", kind(params))));
        }
    }
    let existing = font.axes.iter().position(|a| a.tag == tag);
    if let (Some(i), Some(n)) = (existing, &axis_name)
        && let Some(axis) = font.axes.get(i)
        && axis.name != *n
    {
        return Err(p.bad(format!("the font's axis `{tag}` is called `{}`, not `{n}`", axis.name)));
    }
    let start = match existing {
        Some(i) => original.location.in_order(&font.axes).get(i).copied().unwrap_or(0.0),
        None => given_start,
    };
    if start == location {
        return Err(p.bad(format!("master `{}` is already at {location} on `{tag}`: give another location", font.master_label(original))));
    }
    if let Some(there) = existing.and_then(|axis| super::masters::beside_copy(font, &original.id, axis, location)) {
        return Err(
            p.bad(format!("`location` places the copy of `{}` where master `{there}` is: give another location", font.master_label(original)))
        );
    }
    let (from_id, from_name) = (original.id.clone(), original.name.clone());
    // A new axis has no map yet: its external coordinates are the design coordinates.
    let external = existing.map_or(location, |i| external_at(&axes::mapping(font, i), location));

    let run = |s: &mut Session| -> Result<Value> {
        if existing.is_none() {
            let mut axis = Map::new();
            axis.insert("tag".into(), json!(tag));
            if let Some(n) = &axis_name {
                axis.insert("name".into(), json!(n));
            }
            axis.insert("value".into(), json!(0));
            s.execute("font.axes.add", &Value::Object(axis))?;
            if start != 0.0 {
                s.execute("font.setMasterLocations", &json!({"axis": tag, "offset": start}))?;
            }
        }
        // The copy is made at its place, which tells the intermediate layers that come along from those that stay.
        let mut at = Map::new();
        at.insert(tag.clone(), json!(location));
        let copy = s.execute("font.master.duplicate", &json!({"masters": [{"id": from_id}], "axes": at}))?;
        let id = copy.pointer("/masters/0/id").and_then(Value::as_str).map(str::to_string);
        let index = copy.pointer("/masters/0/index").and_then(Value::as_u64);
        let (Some(id), Some(index)) = (id, index) else {
            return Err(EngineError::Internal("copying the master reported no id".into()));
        };
        let axis_label = s.font()?.axes.iter().find(|a| a.tag == tag).map_or_else(|| tag.clone(), |a| a.name.clone());
        let new_name = name.clone().unwrap_or_else(|| format!("{from_name} {axis_label} {location}"));
        s.execute("font.master.set", &json!({"masters": [{"id": id}], "name": new_name}))?;
        // The copy came with the external coordinates of the original. On a new axis every master
        // states its own: a master that states none there has the one of its weight or width class.
        s.edit("Add Variation", |font| {
            let at = font.axes.iter().position(|a| a.tag == tag).unwrap_or(font.axes.len());
            for m in Arc::make_mut(&mut font.masters).iter_mut() {
                if m.id == id {
                    state_location(&p, m, &axis_label, external)?;
                } else if existing.is_none() {
                    let own = m.location.design(&font.axes, at);
                    state_location(&p, m, &axis_label, own)?;
                }
            }
            Ok(())
        })?;
        let mut results = Vec::with_capacity(steps.len());
        for (i, step) in steps.iter().enumerate() {
            let command = step.get("command").and_then(Value::as_str).unwrap_or_default();
            let mut params = step.get("params").filter(|v| !v.is_null()).cloned().unwrap_or_else(|| json!({}));
            put_master(&mut params, &id, 0);
            // Each step is a request of its own while automation roots are in force.
            if let (Some(roots), Some(spec)) = (crate::file_access::current(), super::registry::find(command)) {
                params = crate::file_access::command::check(s, spec, &params, &roots)
                    .map_err(|e| p.bad(format!("`commands[{i}]` (`{command}`) failed: {e}")))?;
            }
            let failed = |e: String| p.bad(format!("`commands[{i}]` (`{command}`) failed: {e}"));
            super::host_steps::refuse(s, command, &params).map_err(|e| failed(e.to_string()))?;
            let value = s.execute(command, &params).map_err(|e| match e {
                EngineError::Cancelled => e,
                e => failed(e.to_string()),
            })?;
            // The reply does not say which command gave which answer.
            let value = crate::file_access::told(command, value);
            crate::macros::hold_result(s.extensions_mut(), &value).map_err(failed)?;
            results.push(value);
        }
        let mut warnings: Vec<Value> = copy.get("warnings").and_then(Value::as_array).cloned().unwrap_or_default();
        // The commands may have moved a side without those linked to it.
        warnings.extend(super::metrics_keys::settle_new(s, &id)?.into_iter().map(Value::from));
        if keep_widths {
            keep_advance_widths(s, &id, &from_id)?;
        }
        if style {
            add_styles(s, &id, &from_id, &tag)?;
        }
        Ok(json!({
            "warnings": warnings,
            "master": {"id": id, "name": new_name, "index": index},
            "axis": {"tag": tag, "name": axis_label, "added": existing.is_none()},
            "results": results,
        }))
    };
    super::session::holding_results(s, |s| s.one_step("Add Variation", run))
}

// ── font.mergeFontsToMasters ────────────────────────────────────────────────────────────────────

/// The font of the open document `r`, the parameter `what`, names, else of the font file `r`, for a document
/// that was never saved: its images name their files on disk. The second is how many image files
/// have no place on disk.
fn font_ref(s: &Session, p: &Params, what: &str, r: &str) -> Result<(Arc<Font>, usize)> {
    if let Some(d) = super::shared::open_document(s, p, what, r)? {
        return Ok(with_images_on_disk(&d.font, &ImageBase::of(d)));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = std::path::Path::new(r);
        let (font, _) = crate::io::open(path, None)?;
        let from = ImageBase::of_file(path, &font);
        Ok(with_images_on_disk(&font, &from))
    }
    #[cfg(target_arch = "wasm32")]
    Err(crate::EngineError::Io(format!("no open document is called `{r}`")))
}

fn with_images_on_disk(font: &Font, from: &ImageBase) -> (Arc<Font>, usize) {
    let mut out = crate::image_carry::keyed(font).unwrap_or_else(|| font.clone());
    let unfiled = crate::image_carry::settle_on_disk(&mut out, from.path.as_deref());
    crate::image_carry::settle(&mut out, &font.files);
    crate::assets::carry_image_paths(&mut out, from, &ImageBase { path: None, in_ufo: false });
    (Arc::new(out), unfiled)
}

fn merge_fonts_to_masters(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.mergeFontsToMasters", v)?;
    if let Some(Value::Array(a)) = p.get("fonts")
        && a.len() > MAX_MASTERS
    {
        return Err(p.bad(format!("`fonts` names {} fonts; a font has at most {MAX_MASTERS} masters", a.len())));
    }
    let refs = p.strings("fonts")?;
    if refs.len() < 2 {
        return Err(p.bad("`fonts` must name at least two fonts"));
    }
    let family = p.opt_str("family")?.map(str::trim).filter(|f| !f.is_empty()).map(str::to_string);
    let mut fonts = Vec::with_capacity(refs.len());
    let mut warnings = Vec::new();
    for r in &refs {
        let (font, unfiled) = font_ref(s, &p, "fonts", r)?;
        let label = crate::doc_ref::spoken(s, r);
        if unfiled > 0 {
            warnings.push(format!(
                "`{label}`: {unfiled} {files} no file here; save that font as a .ufo folder or a .designspace first",
                files = glyphcraft_model::noun(
                    unfiled,
                    "image file is in a compressed or unsaved UFO, so its images of it name",
                    "image files are in a compressed or unsaved UFO, so its images of them name"
                )
            ));
        }
        fonts.push((label, font));
    }
    let (mut merged, notes) = merge_with_notes(&fonts).map_err(|e| p.bad(e))?;
    warnings.extend(notes);
    if let Some(f) = family {
        let mut before = merged.clone();
        merged.family_name = f;
        glyphcraft_io_glyphs::follow_names(&mut before, &mut merged);
        warnings.extend(super::made_names::follow(&before, &mut merged));
    }
    let axes: Vec<&str> = merged.axes.iter().map(|a| a.tag.as_str()).collect();
    let masters: Vec<Value> = merged
        .masters
        .iter()
        .map(|m| json!({"id": m.id, "name": m.name, "location": location_json(&merged, &m.location.in_order(&merged.axes))}))
        .collect();
    let mut out = json!({"axes": axes, "masters": masters, "instances": merged.instances.len(), "glyphs": merged.glyphs.len(), "warnings": warnings});
    s.add_document(merged, None)?;
    let title = s.doc()?.title.clone();
    if let Some(o) = out.as_object_mut() {
        o.insert("title".into(), json!(title));
    }
    Ok(out)
}

/// One multi-master font from single-master fonts (`(label, font)`, the label naming the font in
/// messages), as Merge Fonts to Masters builds it; the first problem when they cannot merge.
pub fn merge_fonts(fonts: &[(String, Arc<Font>)]) -> std::result::Result<Font, String> {
    merge_with_notes(fonts).map(|(font, _)| font)
}

/// [`merge_fonts`], with what the caller should tell the user.
fn merge_with_notes(fonts: &[(String, Arc<Font>)]) -> std::result::Result<(Font, Vec<String>), String> {
    let (base, sources) = merge_sources(fonts)?;
    merge_by_style(base, sources)
}

fn merge_by_style(base: &Font, sources: Vec<MergeSource<'_>>) -> std::result::Result<(Font, Vec<String>), String> {
    let differ = |f: fn(&MergeSource<'_>) -> f64| sources.iter().any(|s| sources.first().is_some_and(|first| f(s) != f(first)));
    let (has_weight, has_width) = (differ(|s| s.weight), differ(|s| s.width));
    if !has_weight && !has_width {
        return Err("the fonts have the same weight class and width class: nothing places them apart in a designspace".into());
    }
    for (i, a) in sources.iter().enumerate() {
        if let Some(b) = sources.iter().skip(i + 1).find(|b| b.weight == a.weight && b.width == a.width) {
            return Err(format!("`{}` and `{}` have the same weight class and width class", a.label, b.label));
        }
    }
    let mut axes = Vec::new();
    if has_weight {
        axes.push(Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
    }
    if has_width {
        axes.push(Axis { name: "Width".into(), tag: "wdth".into(), ..Default::default() });
    }
    let location = |s: &MergeSource<'_>| -> Vec<f64> {
        let mut l = Vec::with_capacity(2);
        if has_weight {
            l.push(s.weight);
        }
        if has_width {
            l.push(s.width);
        }
        l
    };
    let mut notes = Vec::new();
    let mut fitted = Vec::with_capacity(sources.len());
    for s in &sources {
        let label = s.label;
        let own = super::merged_layers::fit(s.font, &axes, &location(s));
        if own.set_aside > 0 {
            notes.push(format!(
                "`{label}`: {} {layers} on an axis the merged font does not have, or has at another place for this font; {layers_word}",
                own.set_aside,
                layers = glyphcraft_model::noun(own.set_aside, "intermediate or alternate layer is", "intermediate and alternate layers are"),
                layers_word = glyphcraft_model::noun(own.set_aside, "it is a backup layer now", "they are backup layers now")
            ));
        }
        if own.moved_components > 0 {
            notes.push(format!(
                "`{label}`: components of {} {layers} drawn at the master now",
                own.moved_components,
                layers = glyphcraft_model::noun(
                    own.moved_components,
                    "layer were drawn at a location on such an axis; they are",
                    "layers were drawn at a location on such an axis; they are"
                )
            ));
        }
        if glyphcraft_interp::doc_rules::document_rules(s.font).is_some() {
            notes.push(format!("`{label}`: the rules of its designspace are left out"));
        }
        fitted.push(own.font);
    }
    let mut on_axes = Vec::with_capacity(sources.len());
    for (s, font) in sources.iter().zip(&fitted) {
        let master = font.masters.first().ok_or_else(|| format!("`{}` has no master", s.label))?;
        on_axes.push(MergeSource { label: s.label, font, master, weight: s.weight, width: s.width });
    }
    let (mut out, kerned) = assemble(fitted.first().unwrap_or(base), &on_axes, axes, location, None)?;
    notes.extend(kerned);
    let places = Places::of(&out);
    let mut crowded = 0usize;
    for gi in 0..out.glyphs.len() {
        if !out.glyphs.as_arcs().get(gi).is_some_and(|g| g.layers.iter().any(|l| !l.is_master_layer() && !l.info.attrs.coordinates.is_empty())) {
            continue;
        }
        if let Some(mut g) = out.glyphs.get_mut_at(gi) {
            crowded = crowded.saturating_add(super::merged_layers::set_aside_crowded(&places, &mut g.layers));
        }
    }
    if crowded > 0 {
        notes.push(format!(
            "{crowded} {layers}",
            layers = glyphcraft_model::noun(
                crowded,
                "intermediate layer stands where a master or an intermediate layer of another font does; it is a backup layer now",
                "intermediate layers stand where a master or an intermediate layer of another font does; they are backup layers now"
            )
        ));
    }
    leave_designspaces(&mut out);
    Ok((out, notes))
}

/// Takes out what the merged fonts say of the designspaces they come from: the first font's kept
/// document, its location labels and the default source it gave, the masters' files there, and
/// the external coordinates of masters and instances on the fonts' own axes. The glyphs hold the
/// kerning groups of every master, so the groups file of a later font goes too.
fn leave_designspaces(out: &mut Font) {
    let read_origin = out.extra.get(Family::Designspace, axes::ORIGIN_READ).is_some();
    Arc::make_mut(&mut out.extra).retain(|e| e.family != Family::Designspace);
    let info = Arc::make_mut(&mut out.info);
    if read_origin {
        info.params.remove(axes::ORIGIN);
    }
    info.location_labels.clear();
    for (i, m) in Arc::make_mut(&mut out.masters).iter_mut().enumerate() {
        m.extra.retain(|e| e.family != Family::Designspace);
        if i > 0 {
            m.extra.remove(Family::Ufo, "groups.plist");
        }
        m.params.remove(axes::AXIS_LOCATION);
    }
    for inst in Arc::make_mut(&mut out.instances).iter_mut() {
        inst.params.remove(axes::AXIS_LOCATION);
    }
}
