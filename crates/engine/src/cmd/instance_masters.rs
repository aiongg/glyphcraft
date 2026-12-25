//! Instance and master commands (M9.18).
//!
//! Rows: `font.instance.addForEachMaster`, `font.instance.toMaster`,
//! `font.instance.addVariableFontSetting`, `font.master.addFromOtherFont`,
//! `file.generateInstances`, `open.fontsAsMasters`, `switching.renameGlyphsAtExport` (static
//! half). Generate Instances creates at most `glyphcraft_interp::MAX_GENERATED_INSTANCES`
//! documents per run.
//!
//! Instance as Master and Generate Instances interpolate through
//! [`glyphcraft_compile::hinted_instance_font`], which interpolates and hints as static export
//! does, so a master made from an instance holds what that instance exports. Rename Glyphs at
//! export is applied by the compiler's export filters (`glyphcraft_compile::export_params`); a
//! generated document keeps its instance's parameters, so it exports the same way.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_compile::hinted_instance_font;
use glyphcraft_fontinfo::{MAX_FIELD_BYTES, MAX_INSTANCES, MAX_MASTERS, target};
use glyphcraft_interp::instance::{master_weights, options_for};
use glyphcraft_interp::params::set_axis_mappings;
use glyphcraft_interp::{Designspace, GlyphSources, InterpOptions, MAX_GENERATED_INSTANCES};
#[cfg(not(target_arch = "wasm32"))]
use glyphcraft_io_ufo::ufo::FilesFrom;
#[cfg(not(target_arch = "wasm32"))]
use glyphcraft_model::SourceFormat;
use glyphcraft_model::axes::{design_for_user, design_value, mapping, mapping_parameter};
use glyphcraft_model::{Family, Font, Instance, Kerning, Layer, Master, MetricValue};
use serde_json::json;

use super::*;
use crate::EngineError;
use crate::assets::ImageBase;
use crate::carried_on;
use crate::params::Params;
use crate::stated_placement::Copies;

/// The kind a variable font setting has in `Instance::kind`.
const VARIABLE: &str = "variable";
/// The name a new variable font setting gets.
const DEFAULT_SETTING_NAME: &str = "Regular";
/// Instance parameters that only steer interpolation; a generated document has interpolated
/// already, so its instance drops them.
const INTERPOLATION_PARAMS: [&str; 2] = ["InterpolationWeightY", "Local Interpolation"];
/// Font parameters that name a master of the source font, which a generated document lacks.
const MASTER_NAMING_FONT_PARAMS: [&str; 1] = ["Variable Font Origin"];
/// Two coordinates this close are one location.
const SAME_LOCATION: f64 = 1e-9;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.instance.addForEachMaster",
            "Add Instance for Each Master",
            [],
            None,
            "{masters?: [id|name|index]} add one active static instance per master (default: every master, in master order), named after the master and at the master's axis coordinates, each placed in the list as font.instance.add places one; an instance is added even when one already sits there → {instances: [{index, name, master}], warnings: [string]}",
            has_doc,
            add_for_each_master
        ),
        cmd!(
            "font.instance.toMaster",
            "Instance as Master",
            [],
            None,
            "{instance: id|name|index} add a master at the end of the list, named after the static instance and at its coordinates, holding the instance's interpolated outlines, metrics, stems, numbers and kerning. Instances on either side then interpolate with the new master and the instance itself uses it unchanged. An intermediate layer at the same location is replaced by the new master's layer. Metrics keys are applied in the new master, as glyph.updateMetrics with `keepComposites` does. Beyond the masters the outlines lie on the font's grid; where a handle would point back, the handles are stretched with their segments instead, and a glyph that would cross itself or close up goes three, two or one quarter of the way from the nearest master, else none, and is named in `limited` with that share. Refused for a variable font setting, and when a master already sits at the instance's location → {master: {index, id, name}, removedLayers: [{glyph, layer}], warnings: [string], limited?: [{glyph, layer, share: 0 to 0.75}]}",
            has_doc,
            instance_to_master
        ),
        cmd!(
            "font.instance.addVariableFontSetting",
            "Add Variable Font Setting",
            [],
            None,
            "{name?: string = \"Regular\"} add a variable font setting at the end of the export list; each setting exports one variable font with its own properties and custom parameters, so settings need different names → {index, name, warnings: [string]}",
            has_doc,
            add_variable_font_setting
        ),
        cmd!(
            "font.master.addFromOtherFont",
            "Add Other Font",
            [],
            None,
            "{sources: [{font: index|title|path, master: id|name|index}]} copy masters of open documents (font: the document's position in the session, its title or the path it was opened from) into the active document, each added at the end of the master list as one undo step. A copy keeps its name, metrics (matched by kind and name; a metric the active font lacks is left out, one the other font lacks takes the active font's first master's value), stems and numbers (matched by name), custom parameters, the master layer of every glyph both fonts have (its images name the same files, or a copy of the file in the active font's UFO) and its kerning; the kerning of a group whose glyphs the active font groups differently becomes pairs of glyphs with the same values. Glyphs only the other font has are not added; glyphs it lacks get an empty layer. Coordinates are matched by axis tag, 0 for an axis the other font lacks: the master stands where the active font's axis map gives it the value it has by the map of its own font, and an Axis Mappings parameter that ends before it is taken as far. An intermediate layer a glyph has where a new master stands is left out of interpolation, as glyph.setSourceActive does it, with a warning → {masters: [{index, id, name, from: {document, master}}], warnings: [string]}",
            has_doc,
            add_from_other_font
        ),
        cmd!(
            "file.generateInstances",
            "Generate Instances",
            ["File"],
            None,
            "{instances?: [id|name|index], open?: bool = true, destination?: folder} interpolate static instances of the active document (default: every active one) and make a document of each: one master, named after the instance, with the instance's outlines, metrics, kerning and features and no special layers, and the instance itself as the only export. open: open the documents in the session (the last one becomes active). destination: also save each document into this folder (created when missing), named Family-Style with the extension of the active document's format (.glyphcraft for a document that has none; a UFO for a designspace), replacing a file of that name, but refused when that would replace a file an open document was opened from or the active one reads (a designspace's UFOs). Images keep naming the same files; a UFO holds a copy of its glyphs' image files. Every instance is interpolated before anything is opened or written. At most 256 instances per run. Without `instances`, an instance beyond the masters is left out, with a warning, while the font's Ignore out of bounds instances parameter is on → {documents: [{instance, title?, index?, path?, warnings}], warnings}",
            has_doc,
            generate_instances
        )
        .files(const { &[FileParam::write("destination")] })
        .writes_files(),
    ]
}

// ── Shared ──────────────────────────────────────────────────────────────────────────────────────

fn interp_error(p: &Params, e: glyphcraft_interp::InterpError) -> EngineError {
    match e {
        glyphcraft_interp::InterpError::Cancelled => EngineError::Cancelled,
        other => p.bad(other.to_string()),
    }
}

fn is_variable_setting(inst: &Instance) -> bool {
    inst.kind.as_deref() == Some(VARIABLE)
}

fn same_location(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= SAME_LOCATION)
}

/// Every id a new master or layer must avoid: the masters' ids and every layer id of every glyph.
fn taken_ids(font: &Font) -> HashSet<String> {
    let mut out: HashSet<String> = font.masters.iter().map(|m| m.id.clone()).collect();
    for g in font.glyphs.iter() {
        out.extend(g.layers.iter().map(|l| l.id.clone()));
    }
    out
}

/// The first free id of the form `m01`, `m02`…, the form a new master id takes.
fn new_master_id(p: &Params, taken: &HashSet<String>) -> Result<String> {
    (1..=10_000u32).map(|n| format!("m{n:02}")).find(|id| !taken.contains(id)).ok_or_else(|| p.bad("could not find a free master id"))
}

/// Copies the kerning `from` has under master `from_master` into `to` under `to_master`, in every
/// direction; a context `to` also has gets the value too.
fn copy_kerning(from: &Kerning, from_master: &str, to: &mut Kerning, to_master: &str) {
    for (src, dst) in [(&from.ltr, &mut to.ltr), (&from.rtl, &mut to.rtl), (&from.vertical, &mut to.vertical)] {
        if let Some(entry) = src.0.iter().find(|m| m.master == from_master) {
            let mut e = entry.clone();
            e.master = to_master.to_string();
            dst.0.retain(|m| m.master != to_master);
            dst.0.push(e);
        }
    }
    for c in &mut to.context {
        let value =
            from.context.iter().find(|o| o.context == c.context).and_then(|o| o.values.iter().find(|(m, _)| m == from_master)).map(|(_, v)| *v);
        if let Some(v) = value {
            c.values.retain(|(m, _)| m != to_master);
            c.values.push((to_master.to_string(), v));
        }
    }
}

/// `font` with every alternate layer removed and the ranges on master layers cleared, so an
/// instance of it holds each glyph's main design wherever it lies; and the glyphs that had any.
fn main_design_only(font: &Font) -> (Font, Vec<String>) {
    // A master layer with a range gives its place to the `[]` layer with the main design.
    let mut out = glyphcraft_model::alternates::in_plain_form(font).unwrap_or_else(|| font.clone());
    let mut touched = Vec::new();
    for gi in 0..out.glyphs.len() {
        let has = out.glyphs.as_arcs().get(gi).is_some_and(|g| g.layers.iter().any(|l| !l.info.attrs.axis_rules.is_empty()));
        if !has {
            continue;
        }
        let Some(mut g) = out.glyphs.get_mut_at(gi) else { continue };
        touched.push(g.name.clone());
        g.layers.retain(|l| l.is_master_layer() || l.info.attrs.axis_rules.is_empty());
        for l in g.layers.iter_mut() {
            l.info.attrs.axis_rules.clear();
        }
    }
    (out, touched)
}

// ── Add Instance for Each Master ────────────────────────────────────────────────────────────────

fn add_for_each_master(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.addForEachMaster", v)?;
    let font = s.font()?;
    let indices: Vec<usize> = match p.get("masters") {
        None => (0..font.masters.len()).collect(),
        Some(raw) => {
            if let Value::Array(a) = raw
                && a.len() > MAX_MASTERS
            {
                return Err(p.bad(format!("`masters` holds {} targets; a font has at most {MAX_MASTERS} masters", a.len())));
            }
            let refs = target::parse_list(raw).map_err(|e| p.bad(e.to_string()))?;
            target::masters(font, &refs).map_err(|e| p.bad(e.to_string()))?
        }
    };
    if font.instances.len().saturating_add(indices.len()) > MAX_INSTANCES {
        return Err(p.bad(format!("a font holds at most {MAX_INSTANCES} export entries")));
    }
    let axis_count = font.axes.len();
    let mut made = Vec::with_capacity(indices.len());
    let mut added = Vec::with_capacity(indices.len());
    let mut warnings = Vec::new();
    for &i in &indices {
        let m = font.masters.get(i).ok_or_else(|| p.bad(format!("there is no master #{i}")))?;
        let name = if m.name.trim().is_empty() { m.id.clone() } else { m.name.clone() };
        let location: Vec<f64> = (0..axis_count).map(|a| design_value(&m.location, a)).collect();
        if font.instances.iter().any(|inst| !is_variable_setting(inst) && target::instance_name(inst) == name) {
            warnings.push(format!("another instance is already called `{name}`"));
        }
        made.push((name.clone(), m.id.clone()));
        added.push(Instance { name, location, ..Instance::default() });
    }
    let places = s.edit("Add Instance for Each Master", |font| {
        let mut places: Vec<usize> = Vec::with_capacity(added.len());
        for inst in added {
            let at = super::instances::insert_in_order(font, inst);
            // One that goes before others moves them on.
            places.iter_mut().filter(|place| **place >= at).for_each(|place| *place = place.saturating_add(1));
            places.push(at);
        }
        Ok(places)
    })?;
    let made: Vec<Value> = made.iter().zip(places).map(|((name, id), at)| json!({"index": at, "name": name, "master": id})).collect();
    Ok(json!({"instances": made, "warnings": warnings}))
}

// ── Instance as Master ──────────────────────────────────────────────────────────────────────────

fn instance_to_master(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.toMaster", v)?;
    let font = s.font()?;
    let raw = p.get("instance").ok_or_else(|| p.bad("`instance` is required"))?;
    let r = target::parse(raw).map_err(|e| p.bad(e.to_string()))?;
    let index = target::instance(font, &r).map_err(|e| p.bad(e.to_string()))?;
    let inst = font.instances.get(index).ok_or_else(|| p.bad(format!("there is no instance #{index}")))?;
    if is_variable_setting(inst) {
        return Err(p.bad("a variable font setting has no outlines of its own: name a static instance"));
    }
    if font.masters.len() >= MAX_MASTERS {
        return Err(p.bad(format!("a font has at most {MAX_MASTERS} masters")));
    }
    let name = target::instance_name(inst).to_string();
    // The new master takes every axis's value; what it replaces is looked for in its own
    // sub-space of the discrete axes.
    let whole = Designspace::new(font).map_err(|e| interp_error(&p, e))?;
    let full = whole.instance_location(font, index).map_err(|e| interp_error(&p, e))?;
    let (designspace, _) = Designspace::for_static(font, &inst.location).map_err(|e| interp_error(&p, e))?;
    let location = designspace.instance_location(font, index).map_err(|e| interp_error(&p, e))?;
    if let Some(m) = designspace.masters().iter().find(|m| same_location(&m.location.0, &location.0)) {
        return Err(p.bad(format!("master `{}` already sits at the location of instance `{name}`", m.label)));
    }

    // Intermediate layers at the instance's location would stand where the new master stands.
    let mut replaced: Vec<(String, String)> = Vec::new();
    for g in font.glyphs.iter() {
        let Ok(sources) = GlyphSources::of(font, &designspace, &g.name) else { continue };
        for src in sources.main.iter().filter(|src| !src.is_master && same_location(&src.location.0, &location.0)) {
            replaced.push((g.name.clone(), src.layer_id.clone()));
        }
    }

    let (main, alternates) = main_design_only(font);
    let main = crate::image_carry::keyed(&main).unwrap_or(main);
    let options = options_for(&main, index).map_err(|e| interp_error(&p, e))?;
    let (instance_font, notes) = hinted_instance_font(&main, index, &options).map_err(|e| interp_error(&p, e))?;
    let interpolated = instance_font.masters.first().ok_or_else(|| p.bad("the instance has no master"))?;
    let id = new_master_id(&p, &taken_ids(font))?;
    let mut master = interpolated.clone();
    master.id = id.clone();
    master.name = name.clone();
    master.location = full.0.clone();
    master.icon = None;
    crate::linked::unmark(&mut master.user_data);
    let origin_id = interpolated.id.clone();

    // Beyond the masters, the one each drawing is carried on from.
    let weights = master_weights(&designspace, &location, &options).unwrap_or_default();
    let near = carried_on::nearest(&weights).map(str::to_string);
    let (step, em) = (super::common::grid(font), f64::from(font.units_per_em));
    let mut limited: Vec<Value> = Vec::new();

    let mut warnings = notes;
    warnings.extend(alternates.iter().map(|g| format!("glyph `{g}` has alternate layers; the new master has none of its own")));
    let first_id = font.default_master()?.id.clone();
    let master_index = font.masters.len();
    let removed: Vec<Value> = replaced.iter().map(|(g, l)| json!({"glyph": g, "layer": l})).collect();
    let draw = |font: &mut Font| -> Result<()> {
        let mut copies = Copies::new(font, font);
        Arc::make_mut(&mut font.masters).push(master);
        for gi in 0..font.glyphs.len() {
            let Some(mut g) = font.glyphs.get_mut_at(gi) else { continue };
            let layer = match instance_font.glyph(&g.name).and_then(|ig| ig.layers.iter().find(|l| l.master == origin_id && l.is_master_layer())) {
                Some(l) => {
                    let mut l = l.clone();
                    if let Some(near) = near.as_deref().and_then(|near| g.layer(near)) {
                        let share = carried_on::settle(near, &mut l, step, em);
                        limited.extend(carried_on::limited(&g.name, &id, share));
                    }
                    copies.place(&g.name, g.layers.iter().filter(|l| l.is_master_layer() || !l.info.attrs.coordinates.is_empty()), &mut l);
                    l.id = id.clone();
                    l.master = id.clone();
                    l
                }
                None => {
                    let width = g.layers.iter().find(|l| l.id == first_id).map_or(0.0, |l| l.width);
                    Layer::new(id.as_str(), width)
                }
            };
            let name = g.name.clone();
            g.layers.retain(|l| !replaced.iter().any(|(rg, rl)| *rg == name && *rl == l.id));
            g.layers.push(layer);
        }
        copy_kerning(&instance_font.kerning, &origin_id, Arc::make_mut(&mut font.kerning), &id);
        let files = Arc::clone(&font.files);
        crate::image_carry::settle(font, &files);
        Ok(())
    };
    let unsettled = s.one_step("Instance as Master", |s| {
        s.edit("Instance as Master", draw)?;
        super::metrics_keys::settle_new(s, &id)
    })?;
    warnings.extend(unsettled);
    let mut reply = json!({"master": {"index": master_index, "id": id, "name": name}, "removedLayers": removed, "warnings": warnings});
    carried_on::report(&mut reply, limited);
    Ok(reply)
}

// ── Add Variable Font Setting ───────────────────────────────────────────────────────────────────

fn add_variable_font_setting(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.addVariableFontSetting", v)?;
    let name = match p.opt_str("name")? {
        None => DEFAULT_SETTING_NAME.to_string(),
        Some(n) if n.trim().is_empty() => return Err(p.bad("`name` cannot be empty")),
        Some(n) if n.len() > MAX_FIELD_BYTES => return Err(p.bad(format!("`name` is longer than {MAX_FIELD_BYTES} bytes"))),
        Some(n) => n.to_string(),
    };
    let font = s.font()?;
    if font.instances.len() >= MAX_INSTANCES {
        return Err(p.bad(format!("a font holds at most {MAX_INSTANCES} export entries")));
    }
    let mut warnings = Vec::new();
    if font.instances.iter().any(|inst| is_variable_setting(inst) && target::instance_name(inst) == name) {
        warnings.push(format!(
            "another variable font setting is called `{name}`: give each a different name so their exports do not overwrite each other"
        ));
    }
    let index = font.instances.len();
    let setting = Instance { name: name.clone(), kind: Some(VARIABLE.to_string()), ..Instance::default() };
    s.edit("Add Variable Font Setting", |font| {
        Arc::make_mut(&mut font.instances).push(setting);
        Ok(())
    })?;
    Ok(json!({"index": index, "name": name, "warnings": warnings}))
}

// ── Add Other Font ──────────────────────────────────────────────────────────────────────────────

/// An open document named by its position, its title or the path it was opened from.
fn document_index(s: &Session, p: &Params, what: &str, v: &Value) -> Result<usize> {
    let docs = s.documents();
    match v {
        Value::Number(n) => n
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .filter(|i| *i < docs.len())
            .ok_or_else(|| p.bad(format!("`{what}`: there is no open document {n}"))),
        Value::String(name) => docs
            .iter()
            .position(|d| d.title == *name || d.path.as_deref().is_some_and(|path| path == std::path::Path::new(name)))
            .or_else(|| super::shared::find_open(s, std::path::Path::new(name)))
            .ok_or_else(|| p.bad(format!("`{what}`: no open document is called or saved as `{name}`"))),
        _ => Err(p.bad(format!("`{what}` must be an open document's position, title or path"))),
    }
}

/// The user value of `m`, a master of `font`, on every axis, by the axis's tag.
fn user_values(font: &Font, m: &Master) -> Vec<(String, f64)> {
    font.axes.iter().enumerate().map(|(i, axis)| (axis.tag.clone(), mapping(font, i).to_user(design_value(&m.location, i)))).collect()
}

/// Takes the `Axis Mappings` of `font` as far as `master`, which lies where the maps go on beyond their ends: a variable font
/// ends where its map does. Returns what could not be done.
fn map_reaches(font: &mut Font, master: &Master, users: &[(String, f64)]) -> Vec<String> {
    let mut left = Vec::new();
    for (tag, user) in users {
        let Some(i) = font.axes.iter().position(|a| a.tag == *tag) else { continue };
        let Some(mut points) = mapping_parameter(font, tag).filter(|points| !points.is_empty()) else { continue };
        if points.iter().any(|p| p.0 <= *user) && points.iter().any(|p| p.0 >= *user) {
            continue;
        }
        points.push((*user, design_value(&master.location, i)));
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        match set_axis_mappings(&font.info.params, tag, &points) {
            Ok(params) => Arc::make_mut(&mut font.info).params = params,
            Err(e) => left.push(format!("the axis mapping of `{tag}` does not reach master `{}`: {e}", master.name)),
        }
    }
    left
}

/// A master of `other` made into a master of `font` with id `id`. It stands where it has the same user values there as in its
/// own font: both may map their axes in ways of their own.
fn imported_master(font: &Font, other: &Font, m: &Master, id: &str) -> Result<Master> {
    let first = font.default_master()?;
    let metric_values: Vec<MetricValue> = font
        .metrics
        .iter()
        .enumerate()
        .map(|(i, def)| {
            let theirs = other.metrics.iter().position(|o| o.kind == def.kind && o.name == def.name && o.filter == def.filter);
            match theirs {
                Some(j) => m.metric_values.get(j).copied().unwrap_or_default(),
                None => first.metric_values.get(i).copied().unwrap_or_default(),
            }
        })
        .collect();
    let stem_values: Vec<f64> = font
        .stems
        .iter()
        .enumerate()
        .map(|(i, def)| {
            let theirs = (!def.name.is_empty()).then(|| other.stems.iter().position(|o| o.name == def.name)).flatten();
            match theirs {
                Some(j) => m.stem_values.get(j).copied().unwrap_or(0.0),
                None => first.stem_values.get(i).copied().unwrap_or(0.0),
            }
        })
        .collect();
    let number_values: Vec<f64> = font
        .numbers
        .iter()
        .enumerate()
        .map(|(i, def)| match other.numbers.iter().position(|o| o.name == def.name) {
            Some(j) => m.number_values.get(j).copied().unwrap_or(0.0),
            None => first.number_values.get(i).copied().unwrap_or(0.0),
        })
        .collect();
    let location: Vec<f64> = font
        .axes
        .iter()
        .map(|a| match other.axes.iter().position(|o| o.tag == a.tag) {
            Some(j) => design_value(&m.location, j),
            None => 0.0,
        })
        .collect();
    let mut out = m.clone();
    out.id = id.to_string();
    out.location = location;
    out.metric_values = metric_values;
    out.stem_values = stem_values;
    out.number_values = number_values;
    for (tag, user) in user_values(other, m) {
        let Some(i) = font.axes.iter().position(|a| a.tag == tag) else { continue };
        let at = design_for_user(font, i, &out, user);
        if let Some(slot) = out.location.get_mut(i) {
            *slot = at;
        }
    }
    crate::linked::unmark(&mut out.user_data);
    // Its place among the files of the other font's designspace.
    out.extra.remove(Family::Designspace, "filename");
    out.extra.remove(Family::Designspace, "layer");
    out.extra.remove(Family::Designspace, glyphcraft_model::OWN_LAYER);
    // The glyphs hold the kerning groups its kerning is made to fit.
    out.extra.remove(Family::Ufo, "groups.plist");
    Ok(out)
}

fn add_from_other_font(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.master.addFromOtherFont", v)?;
    let list = p.array("sources")?;
    if list.is_empty() {
        return Err(p.bad("`sources` is empty"));
    }
    let font = s.font()?;
    if font.masters.len().saturating_add(list.len()) > MAX_MASTERS {
        return Err(p.bad(format!("a font has at most {MAX_MASTERS} masters")));
    }
    let mut taken = taken_ids(font);
    // (other font, master id there, document index, new master, its kerning under the id there)
    let mut plan: Vec<(Arc<Font>, String, usize, Master, Kerning)> = Vec::with_capacity(list.len());
    let mut warnings = Vec::new();
    for (n, entry) in list.iter().enumerate() {
        let obj = entry.as_object().ok_or_else(|| p.bad(format!("`sources[{n}]` must be an object {{font, master}}")))?;
        let doc_ref = obj.get("font").ok_or_else(|| p.bad(format!("`sources[{n}].font` is required")))?;
        let doc = document_index(s, &p, &format!("sources[{n}].font"), doc_ref)?;
        let from = s.documents().get(doc).ok_or(EngineError::NoDocument)?;
        let into = s.doc()?;
        let mut copy = crate::image_carry::keyed(&from.font).unwrap_or_else(|| Font::clone(&from.font));
        let unfiled = if glyphcraft_model::is_ufo_family(into.font.source.format) {
            0
        } else {
            crate::image_carry::settle_on_disk(&mut copy, from.path.as_deref())
        };
        crate::assets::carry_image_paths(&mut copy, ImageBase::of(from), ImageBase::of(into));
        let mut other = Arc::new(copy);
        if super::paste_scale::mask_version(&other) != super::paste_scale::mask_version(&into.font) {
            super::paste_scale::keep_masks(Arc::make_mut(&mut other), &into.font);
        }
        let master_ref = obj.get("master").ok_or_else(|| p.bad(format!("`sources[{n}].master` is required")))?;
        let r = target::parse(master_ref).map_err(|e| p.bad(format!("`sources[{n}].master`: {e}")))?;
        let mi = target::master(&other, &r).map_err(|e| p.bad(format!("`sources[{n}].master`: {e}")))?;
        let m = other.masters.get(mi).ok_or_else(|| p.bad(format!("`sources[{n}].master`: there is no master #{mi}")))?;
        let label = other.master_label(m);
        if unfiled > 0 {
            warnings.push(format!(
                "master `{}`: {unfiled} image files of its font are in a compressed or unsaved UFO, so its images of them name no file here; save that font as a .ufo folder or a .designspace first",
                label
            ));
        }
        let font = s.font()?;
        let id = new_master_id(&p, &taken)?;
        taken.insert(id.clone());
        let master = imported_master(font, &other, m, &id)?;
        if other.units_per_em != font.units_per_em {
            warnings.push(format!(
                "master `{}` comes from a font with {} units per em; this font has {}, and nothing was scaled",
                label, other.units_per_em, font.units_per_em
            ));
        }
        let missing = font.glyphs.iter().filter(|g| other.glyph(&g.name).is_none()).count();
        if missing > 0 {
            warnings.push(format!("master `{label}`: {missing} glyphs are missing in its font and got an empty layer"));
        }
        let extra = other.glyphs.iter().filter(|g| font.glyph(&g.name).is_none()).count();
        if extra > 0 {
            warnings.push(format!("master `{label}`: {extra} glyphs only its font has were not added"));
        }
        let kerning = match super::kern_carry::kerning_for(&other, &m.id, &font.glyphs) {
            Some((kerning, flattened)) => {
                if flattened {
                    warnings.push(format!(
                        "master `{}`: its font has other kerning groups; the kerning of the groups that differ is in pairs of their glyphs now",
                        label
                    ));
                }
                kerning
            }
            None => {
                warnings.push(format!(
                    "master `{}`: its font has other kerning groups, with too many glyphs to make pairs of: check the group kerning of the new master",
                    label
                ));
                Kerning::clone(&other.kerning)
            }
        };
        let other_id = m.id.clone();
        plan.push((other, other_id, doc, master, kerning));
    }
    let first_id = s.font()?.default_master()?.id.clone();
    let start = s.font()?.masters.len();
    let made: Vec<Value> = plan
        .iter()
        .enumerate()
        .map(|(n, (_, from, doc, m, _))| json!({"index": start + n, "id": m.id, "name": m.name, "from": {"document": doc, "master": from}}))
        .collect();
    let left_out = s.edit("Add Other Font", |font| {
        let mut left_out = Vec::new();
        for (other, from, _, master, kerning) in plan {
            let id = master.id.clone();
            let mut copies = Copies::new(&other, font);
            let users = other.master(&from).map_or_else(|_| Vec::new(), |m| user_values(&other, m));
            left_out.extend(map_reaches(font, &master, &users));
            Arc::make_mut(&mut font.masters).push(master);
            for gi in 0..font.glyphs.len() {
                let Some(mut g) = font.glyphs.get_mut_at(gi) else { continue };
                let layer = match other.glyph(&g.name).and_then(|og| og.layers.iter().find(|l| l.master == from && l.is_master_layer())) {
                    Some(of) => {
                        let mut l = of.clone();
                        copies.place(&g.name, [of], &mut l);
                        l.id = id.clone();
                        l.master = id.clone();
                        l
                    }
                    None => {
                        let width = g.layers.iter().find(|l| l.id == first_id).map_or(0.0, |l| l.width);
                        Layer::new(id.as_str(), width)
                    }
                };
                g.layers.push(layer);
            }
            copy_kerning(&kerning, &from, Arc::make_mut(&mut font.kerning), &id);
            crate::image_carry::settle(font, &other.files);
            left_out.extend(super::masters::make_room(font, &id));
        }
        Ok(left_out)
    })?;
    warnings.extend(left_out);
    Ok(json!({"masters": made, "warnings": warnings}))
}

// ── Generate Instances ──────────────────────────────────────────────────────────────────────────

/// The family name an instance exports with: its own familyNames field, else the font's.
fn family_of<'a>(font: &'a Font, inst: &'a Instance) -> &'a str {
    inst.properties.value("familyNames").or_else(|| inst.properties.value("familyName")).unwrap_or(font.family_name.as_str())
}

/// The document made from instance `index` of `font`: its interpolation, with one master named
/// after the instance and the instance as its only export. `round_kerning`: its kerning in whole
/// units.
pub(super) fn generated_font(p: &Params, font: &Font, index: usize, round_kerning: bool) -> Result<(Font, Vec<String>)> {
    let inst = font.instances.get(index).ok_or_else(|| p.bad(format!("there is no instance #{index}")))?;
    let options = InterpOptions { round_kerning, ..options_for(font, index).map_err(|e| interp_error(p, e))? };
    // A glyph's image is that of its heaviest master, whose UFO may not be the one the instance keeps.
    let keyed = crate::image_carry::keyed(font);
    let (mut out, mut notes) = hinted_instance_font(keyed.as_ref().unwrap_or(font), index, &options).map_err(|e| interp_error(p, e))?;
    if keyed.is_some() {
        crate::image_carry::settle(&mut out, &font.files);
    }
    let name = target::instance_name(inst).to_string();
    let location = out.masters.first().map(|m| m.location.clone()).unwrap_or_default();
    for m in Arc::make_mut(&mut out.masters).iter_mut() {
        if !name.is_empty() {
            m.name = name.clone();
        }
        crate::linked::unmark(&mut m.user_data);
    }
    let family = family_of(font, inst).to_string();
    if !family.is_empty() {
        out.family_name = family;
    }
    glyphcraft_io_ufo::public_info::apply(font, index, &mut out, None, &mut notes);
    let mut kept = inst.clone();
    kept.location = location;
    kept.manual_interpolation = false;
    kept.interpolation.clear();
    kept.params.0.retain(|prm| !INTERPOLATION_PARAMS.contains(&prm.name.as_str()));
    out.instances = Arc::new(vec![kept]);
    if inst.style_map_stated.is_some() {
        Arc::make_mut(&mut out.info).style_map_stated = inst.style_map_stated;
    }
    if font.info.params.0.iter().any(|prm| MASTER_NAMING_FONT_PARAMS.contains(&prm.name.as_str())) {
        Arc::make_mut(&mut out.info).params.0.retain(|prm| !MASTER_NAMING_FONT_PARAMS.contains(&prm.name.as_str()));
    }
    out.check()?;
    Ok((out, notes))
}

/// A file name for a generated document: `Family-Style`, letters, digits, `-` and `_` only, made
/// unique among `taken` with `-2`, `-3`….
#[cfg(not(target_arch = "wasm32"))]
fn file_stem(font: &Font, style: &str, taken: &mut HashSet<String>) -> String {
    let clean = |s: &str| s.chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect::<String>();
    let family = match clean(&font.family_name) {
        f if f.is_empty() => "Font".to_string(),
        f => f,
    };
    let style = match clean(style) {
        st if st.is_empty() => "Instance".to_string(),
        st => st,
    };
    let base = format!("{family}-{style}");
    let mut name = base.clone();
    let mut n = 2u32;
    while taken.contains(&name.to_lowercase()) {
        name = format!("{base}-{n}");
        n = n.saturating_add(1);
    }
    taken.insert(name.to_lowercase());
    name
}

fn generate_instances(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.generateInstances", v)?;
    let open = p.bool_or("open", true)?;
    let destination = p.opt_str("destination")?.map(std::path::PathBuf::from);
    if !open && destination.is_none() {
        return Err(p.bad("with `open: false`, give a `destination` folder: otherwise nothing is made"));
    }
    let font = Arc::clone(&s.doc()?.font);
    let mut warnings = Vec::new();
    let indices: Vec<usize> = match p.get("instances") {
        None => {
            let active: Vec<usize> =
                (0..font.instances.len()).filter(|&i| font.instances.get(i).is_some_and(|inst| inst.exports && !is_variable_setting(inst))).collect();
            let (kept, notes) = glyphcraft_interp::instance::without_out_of_bounds(&font, active);
            warnings = notes;
            kept
        }
        Some(raw) => {
            let refs = target::parse_list(raw).map_err(|e| p.bad(e.to_string()))?;
            let found = target::instances(&font, &refs).map_err(|e| p.bad(e.to_string()))?;
            if let Some(inst) = found.iter().filter_map(|&i| font.instances.get(i)).find(|inst| is_variable_setting(inst)) {
                return Err(p.bad(format!("`{}` is a variable font setting: name static instances", target::instance_name(inst))));
            }
            found
        }
    };
    if indices.is_empty() && !warnings.is_empty() {
        return Err(p.bad(format!(
            "every active static instance lies beyond the masters, and Ignore out of bounds instances leaves it out: {}",
            warnings.join("; ")
        )));
    }
    if indices.is_empty() {
        return Err(p.bad("the font has no active static instance to generate"));
    }
    if indices.len() > MAX_GENERATED_INSTANCES {
        return Err(p.bad(format!("{} instances asked for; at most {MAX_GENERATED_INSTANCES} per run", indices.len())));
    }

    // Interpolate everything first, so a failing instance opens and writes nothing.
    let mut made: Vec<(String, Font, Vec<String>)> = Vec::with_capacity(indices.len());
    for &i in &indices {
        let name = font.instances.get(i).map(|inst| target::instance_name(inst).to_string()).unwrap_or_default();
        let (f, notes) = generated_font(&p, &font, i, true).map_err(|e| match e {
            EngineError::BadParams { message, .. } => p.bad(format!("instance `{name}`: {message}")),
            other => other,
        })?;
        made.push((name, f, notes));
    }

    #[cfg(not(target_arch = "wasm32"))]
    let format = destination.as_ref().map(|_| generated_format(s.doc().map(|d| d.file_format()).unwrap_or(SourceFormat::Native)));
    let paths = match &destination {
        Some(dir) => target_paths(s, &p, dir, &made)?,
        None => vec![None; made.len()],
    };
    let from = ImageBase::of(s.doc()?);
    #[cfg(target_arch = "wasm32")]
    let as_ufo = false;
    #[cfg(not(target_arch = "wasm32"))]
    let as_ufo = format.is_some_and(crate::io::SaveFormat::is_ufo);
    #[cfg(not(target_arch = "wasm32"))]
    if as_ufo {
        let assets = s.assets();
        for ((_, f, _), path) in made.iter_mut().zip(&paths) {
            let files = if f.source.format == SourceFormat::Designspace { FilesFrom::Designspace } else { FilesFrom::Single };
            let folder = |_: &str| path.clone();
            let to = crate::image_carry::IntoUfo { files, only: None, folder: &folder, decode: true, in_ufo: from.in_ufo };
            let images = crate::image_carry::into_ufo(f, &to, assets.as_ref());
            if !images.is_empty() {
                Arc::make_mut(&mut f.files).0.extend(images);
            }
        }
    }
    for ((_, f, _), path) in made.iter_mut().zip(&paths) {
        crate::assets::carry_image_paths(f, from, ImageBase { path: path.as_deref(), in_ufo: from.in_ufo || as_ufo });
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let (Some(dir), Some(format)) = (&destination, format) {
        save_all(format, dir, &made, &paths)?;
    }

    let mut documents = Vec::with_capacity(made.len());
    for ((name, f, notes), path) in made.into_iter().zip(paths) {
        let mut entry = json!({"instance": name, "warnings": notes});
        if let (Some(path), Some(o)) = (&path, entry.as_object_mut()) {
            o.insert("path".into(), json!(path.to_string_lossy()));
        }
        if open {
            s.push_document(f, path);
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(format) = format {
                s.doc_mut()?.set_file_format(format.source());
            }
            let doc = s.doc()?;
            let index = s.documents().len().saturating_sub(1);
            if let Some(o) = entry.as_object_mut() {
                o.insert("title".into(), json!(doc.title));
                o.insert("index".into(), json!(index));
            }
        }
        documents.push(entry);
    }
    Ok(json!({"documents": documents, "warnings": warnings}))
}

/// The format generated documents are written in, for a document whose file has the format `document`.
#[cfg(not(target_arch = "wasm32"))]
fn generated_format(document: SourceFormat) -> crate::io::SaveFormat {
    use crate::io::SaveFormat;
    match SaveFormat::of_source(document) {
        Some(SaveFormat::Designspace) => SaveFormat::Ufo,
        Some(f) => f,
        None => SaveFormat::Native,
    }
}

/// The file each generated document is written to in `dir` ([`generated_format`]). A file an open document was opened from,
/// or that the active document reads, is never replaced.
#[cfg(not(target_arch = "wasm32"))]
fn target_paths(s: &Session, p: &Params, dir: &std::path::Path, made: &[(String, Font, Vec<String>)]) -> Result<Vec<Option<std::path::PathBuf>>> {
    use super::file_io::resolved;
    if glyphcraft_format::output::exists(dir) && !crate::io::is_folder(dir) {
        return Err(p.bad(format!("{} is a file: give a folder", dir.display())));
    }
    let mut held: Vec<std::path::PathBuf> = s.documents().iter().filter_map(|d| d.path.as_deref()).map(resolved).collect();
    if let Some(path) = s.doc()?.path.as_deref() {
        crate::io::check_references(path, &mut |file| {
            held.push(resolved(file));
            Ok(())
        })
        .map_err(EngineError::Io)?;
    }
    let format = generated_format(s.doc()?.file_format());
    let mut taken = HashSet::new();
    let mut out = Vec::with_capacity(made.len());
    for (name, f, _) in made {
        let stem = file_stem(f, name, &mut taken);
        let path = dir.join(format!("{stem}.{}", format.name()));
        let at = resolved(&path);
        if let Some(file) = held.iter().find(|h| at.starts_with(h) || h.starts_with(&at)) {
            return Err(p.bad(format!(
                "instance `{name}` would be written to {}, which would replace {}, a file an open document uses: give another folder",
                path.display(),
                file.display()
            )));
        }
        out.push(Some(path));
    }
    Ok(out)
}

/// Writes every generated document into `dir` at its place in `paths` ([`target_paths`]), or none of them when one
/// cannot be written.
#[cfg(not(target_arch = "wasm32"))]
fn save_all(
    format: crate::io::SaveFormat,
    dir: &std::path::Path,
    made: &[(String, Font, Vec<String>)],
    paths: &[Option<std::path::PathBuf>],
) -> Result<()> {
    super::file_io::undone(glyphcraft_format::rollback::atomic(|| {
        glyphcraft_format::output::create_dir_all(dir).map_err(|e| EngineError::Io(format!("cannot create {}: {e}", dir.display())))?;
        for ((_, f, _), path) in made.iter().zip(paths) {
            if let Some(path) = path {
                crate::io::save(f, path, format)?;
            }
        }
        Ok(())
    }))
}

#[cfg(target_arch = "wasm32")]
fn target_paths(_: &Session, _: &Params, _: &std::path::Path, _: &[(String, Font, Vec<String>)]) -> Result<Vec<Option<std::path::PathBuf>>> {
    Err(EngineError::Unsupported("saving generated documents to a folder in the browser".into()))
}
