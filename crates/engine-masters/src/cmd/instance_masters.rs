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

pub use glyphcraft_engine_base::cmd::instance_masters::*;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_compile::hinted_instance_font;
use glyphcraft_fontinfo::{MAX_FIELD_BYTES, MAX_INSTANCES, MAX_MASTERS, target};
use glyphcraft_interp::instance::{master_weights, options_for};
use glyphcraft_interp::params::set_axis_mappings;
use glyphcraft_interp::{Designspace, GlyphSources, MAX_GENERATED_INSTANCES};
#[cfg(not(target_arch = "wasm32"))]
use glyphcraft_io_ufo::ufo::FilesFrom;
use glyphcraft_model::axes::{
    SAME_VALUE, design_for_user, instance_class_value, mapping, mapping_parameter, master_stated_value, origin, uses_axis_locations,
    width_class_value,
};
use glyphcraft_model::{Family, Font, Instance, Kerning, Layer, MAX_NAME_LEN, Master, PerAxis, Shape, SourceFormat, StyleClass};
use serde_json::json;

use super::*;
use crate::EngineError;
use crate::assets::ImageBase;
use crate::carried_on;
use crate::params::Params;
use crate::stated_placement::Copies;

/// The kind a variable font setting has in `Instance::kind`.
const VARIABLE: &str = "variable";
/// The most glyphs without a drawing that the warning of Add Other Font names; the answer has them all.
const NAMED_IN_WARNING: usize = 20;
/// The name a new variable font setting gets.
const DEFAULT_SETTING_NAME: &str = "Regular";

/// Two coordinates this close are one location.
const SAME_LOCATION: f64 = 1e-9;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.instance.addForEachMaster",
            "Add Instance for Each Master",
            [],
            None,
            "{masters?: [id|name|index]} add one active static instance per master (default: every master, in master order), named after the master, at the master's axis coordinates and with the weight and width class of that place, each placed in the list as font.instance.add places one; a master whose place already has a static instance gets no other: `present` names that instance → {instances: [{index, name, master}], present: [{name, master}], warnings: [string]}",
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
            "{name?: string = \"Regular\"} add a variable font setting at the end of the list of instances; each setting exports one variable font with its own properties and custom parameters, so settings need different names → {index, name, warnings: [string]}",
            has_doc,
            add_variable_font_setting
        ),
        cmd!(
            "font.master.addFromOtherFont",
            "Add Other Font",
            [],
            None,
            "{sources: [{font: index|title|path|reference, master: id|name|index}], addGlyphs?: [name] (glyphs only the other fonts have, to add as well)} copy masters of open documents (font: the document's position in the session, its title, the path it was opened from or its reference) into the active document, each added at the end of the master list as one undo step. A copy keeps its name (a name the active font has already becomes `name copy`), metrics (matched by kind and name; a metric the active font lacks is left out, one the other font lacks takes the active font's first master's value), stems and numbers (matched by name), custom parameters, the master layer of every glyph both fonts have (its images name the same files, or a copy of the file in the active font's UFO) and its kerning; the kerning of a group whose glyphs the active font groups differently becomes pairs of glyphs with the same values. Glyphs only the other font has are not added, except those in `addGlyphs` and the ones their components name: such a glyph gets the drawing of the new master, its kerning groups and its other settings, the code points that are free here, and an empty layer in every other master. Glyphs the other font lacks get an empty layer. Coordinates are matched by axis tag: the master stands where the active font's axis map gives it the value it has by the map of its own font, and an Axis Mappings parameter that ends before it is taken as far. On an axis the other font lacks that value is the one it states all the same: an Axis Location, or its weight or width class; where it states none, the master takes the place of the active font's default master, with a warning. A master that stands where another one does has a warning too, and so has one that its class puts far from the others on an axis without a map. Where every master has an Axis Location, the new one gets it too. An intermediate layer a glyph has where a new master stands is left out of interpolation, as glyph.setSourceActive does it, with a warning → {masters: [{index, id, name, from: {document, master}, empty: [name]}], warnings: [string]}, `empty` being the glyphs the other font lacks",
            has_doc,
            add_from_other_font
        ),
        cmd!(
            "file.generateInstances",
            "Generate Instances",
            ["File"],
            None,
            "{instances?: [id|name|index], open?: bool = true, destination?: folder, emptyMismatched?: bool = false} interpolate static instances of the active document (default: every active one) and make a document of each: one master, named after the instance, with the instance's outlines, metrics, kerning and features and no special layers, and the instance itself as the only export. open: open the documents in the session (the last one becomes active). destination: also save each document into this folder (created when missing), named Family-Style with the extension of the active document's format (.glyphcraft for a document that has none; a UFO for a designspace), replacing a file of that name, but refused when that would replace a file an open document was opened from or the active one reads (a designspace's UFOs). Images keep naming the same files; a UFO holds a copy of its glyphs' image files. Every instance is interpolated before anything is opened or written. A glyph whose layers don't match between the masters refuses the run; with emptyMismatched it has no shapes in the new documents but a red color label and a line in its note, and `empty` names it. At most 256 instances per run. Without `instances`, an instance beyond the masters is left out, with a warning, while the font's Ignore out of bounds instances parameter is on → {documents: [{instance, title?, index?, path?, warnings, empty?: [name]}], warnings}",
            has_doc,
            generate_instances
        )
        .files(const { &[FileParam::write("destination")] })
        .writes_files(),
    ]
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
        return Err(p.bad(format!("a font holds at most {MAX_INSTANCES} instances and variable font settings")));
    }
    let axis_count = font.axes.len();
    let mut made = Vec::with_capacity(indices.len());
    let mut added = Vec::with_capacity(indices.len());
    let mut warnings = Vec::new();
    let mut present: Vec<Value> = Vec::new();
    let mut places: Vec<Vec<f64>> = Vec::new();
    for &i in &indices {
        let m = font.masters.get(i).ok_or_else(|| p.bad(format!("there is no master #{i}")))?;
        let name = if m.name.trim().is_empty() { m.id.clone() } else { m.name.clone() };
        let location: Vec<f64> = (0..axis_count).map(|a| m.location.design(&font.axes, a)).collect();
        let stands = |inst: &Instance| {
            let own: Vec<f64> = (0..axis_count).map(|a| inst.location.design(&font.axes, a)).collect();
            !is_variable_setting(inst) && same_location(&own, &location)
        };
        if let Some(inst) = font.instances.iter().find(|inst| stands(inst)) {
            present.push(json!({"name": target::instance_name(inst), "master": m.id}));
            continue;
        }
        // Two masters at one place get one instance.
        if places.iter().any(|place| same_location(place, &location)) {
            continue;
        }
        places.push(location.clone());
        if font.instances.iter().any(|inst| !is_variable_setting(inst) && target::instance_name(inst) == name) {
            warnings.push(format!("another instance is already called `{name}`"));
        }
        made.push((name.clone(), m.id.clone()));
        let (weight_class, width_class) = classes_at(font, &location);
        added.push(Instance { name, location: font.axes.at(location), weight_class, width_class, ..Instance::default() });
    }
    if added.is_empty() {
        return Ok(json!({"instances": [], "present": present, "warnings": warnings}));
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
    Ok(json!({"instances": made, "present": present, "warnings": warnings}))
}

/// The weight and width class nearest to a place on the axes, by its external coordinates; none for an axis the font lacks.
pub(super) fn classes_at(font: &Font, location: &[f64]) -> (Option<StyleClass>, Option<StyleClass>) {
    let external = |tag: &str| {
        let at = font.axes.iter().position(|axis| axis.tag == tag)?;
        Some(mapping(font, at).to_user(*location.get(at)?)).filter(|value| value.is_finite())
    };
    let weight = external("wght").map(|value| value.round().clamp(1.0, 1000.0));
    let width = external("wdth").and_then(|value| {
        let away = |class: &f64| width_class_value(*class).map_or(f64::INFINITY, |percent| (percent - value).abs());
        (1..=9u8).map(f64::from).min_by(|a, b| away(a).total_cmp(&away(b)))
    });
    (weight.map(StyleClass::Number), width.map(StyleClass::Number))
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
    let (designspace, _) = Designspace::for_static(font, &inst.location.in_order(&font.axes)).map_err(|e| interp_error(&p, e))?;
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
    let data = s.glyph_data()?;
    let (instance_font, notes) = hinted_instance_font(&main, Some(&data), index, &options).map_err(|e| interp_error(&p, e))?;
    let interpolated = instance_font.masters.first().ok_or_else(|| p.bad("the instance has no master"))?;
    let id = new_master_id(&p, &taken_ids(font))?;
    let mut master = interpolated.clone();
    master.id = id.clone();
    master.name = name.clone();
    master.location = font.axes.at(full.0.iter().copied());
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
    let data = s.glyph_data()?;
    let draw = |font: &mut Font| -> Result<()> {
        let mut copies = Copies::new(font, font, &data);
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
                    let from: Vec<&Layer> = g.layers.iter().filter(|l| l.is_master_layer() || !l.info.attrs.coordinates.is_empty()).collect();
                    glyphcraft_interp::marks::put_back(&mut l, &from);
                    copies.place(&g.name, from, &mut l);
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
        return Err(p.bad(format!("a font holds at most {MAX_INSTANCES} instances and variable font settings")));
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

/// The user value of `m`, a master of `font`, on every axis, by the axis's tag.
fn user_values(font: &Font, m: &Master) -> Vec<(String, f64)> {
    font.axes.iter().enumerate().map(|(i, axis)| (axis.tag.clone(), mapping(font, i).to_user(m.location.design(&font.axes, i)))).collect()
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
        points.push((*user, master.location.design(&font.axes, i)));
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        match set_axis_mappings(&font.info.params, tag, &points) {
            Ok(params) => Arc::make_mut(&mut font.info).params = params,
            Err(e) => left.push(format!("the axis mapping of `{tag}` does not reach master `{}`: {e}", master.name)),
        }
    }
    left
}

/// The user value `other` states for its master `m` on the axis `i` of `font`, an axis that `other` lacks: an `Axis Location`, or on
/// a weight or width axis the class of the master, of the font or of the style at the master. A style without a class is Regular
/// and normal, and a compiled font is opened without the parameter where its class is that.
fn stated_by_class(font: &Font, i: usize, other: &Font, m: &Master) -> Option<f64> {
    let tag = font.axes.get(i)?.tag.as_str();
    let valid = |v: &f64| v.is_finite() && (tag != "wght" || (1.0..=1000.0).contains(v));
    let own = master_stated_value(font, i, m).filter(valid);
    let (keys, normal) = match tag {
        "wght" => (["weightClass", "openTypeOS2WeightClass"], 400.0),
        "wdth" => (["widthClass", "openTypeOS2WidthClass"], 100.0),
        _ => return own,
    };
    let by_params = || {
        let class = |params| keys.iter().find_map(|key| super::variation_tools::class_param(params, key, tag));
        class(&m.params).or_else(|| class(&other.info.params))
    };
    let by_style = || {
        let place = |of: &PerAxis<f64>| (0..other.axes.len()).map(|k| of.design(&other.axes, k)).collect::<Vec<f64>>();
        let at = place(&m.location);
        let style = other.instances.iter().find(|inst| !is_variable_setting(inst) && same_location(&place(&inst.location), &at))?;
        Some(instance_class_value(style, tag)).filter(valid)
    };
    own.or_else(by_params).or_else(by_style).or_else(|| (other.source.format == SourceFormat::Binary).then_some(normal))
}

/// A master of another font, made into one of the active font.
struct Imported {
    master: Master,
    /// The user values its own font gives it, by the tag of the axis.
    users: Vec<(String, f64)>,
    /// The names of the axes on which its own font gives it no place.
    unstated: Vec<String>,
    /// Where it stands far from the other masters by its class, on an axis whose numbers may be no classes ([`far_away`]).
    far: Vec<String>,
}

/// What to tell of a master that its class puts at `at` on the weight or width axis `i` of `font`, an axis without a map: that it is
/// further from the masters than those are apart. Nothing where the masters themselves stand at classes. Weights that all lie
/// below 300 may be the widths of stems.
fn far_away(font: &Font, i: usize, at: f64) -> Option<String> {
    let axis = font.axes.get(i)?;
    let (usual, least_high) = match axis.tag.as_str() {
        "wght" => (100.0..=1000.0, 300.0),
        "wdth" => (50.0..=200.0, 50.0),
        _ => return None,
    };
    let mapped = mapping_parameter(font, &axis.tag).is_some_and(|pairs| !pairs.is_empty()) || uses_axis_locations(font);
    if mapped || !mapping(font, i).is_identity() {
        return None;
    }
    let places = || font.masters.iter().map(|m| m.location.design(&font.axes, i));
    let (low, high) = (places().fold(f64::INFINITY, f64::min), places().fold(f64::NEG_INFINITY, f64::max));
    let beyond = (low - at).max(at - high);
    let classes = usual.contains(&low) && usual.contains(&high) && high >= least_high;
    if classes || beyond <= high - low || beyond <= 0.0 {
        return None;
    }
    let others = if low == high { format!("master at {low}") } else { format!("masters at {low} to {high}") };
    Some(format!("stands at {at} on `{}`, far from the {others}, and the axis has no map: check its place in Masters", axis.name))
}

/// What to tell about the place of the master `id`, just added: that another master stands there, or that its own font gave it no
/// place on the axes `unstated`.
fn place_notice(font: &Font, id: &str, unstated: &[String]) -> Option<String> {
    let name = font.masters.iter().find(|m| m.id == id).map_or(id, |m| font.master_label(m));
    let there = super::masters::beside(font, id);
    if font.axes.is_empty() {
        return there.map(|there| format!("master `{name}` stands where master `{there}` does, since the font has no axes: add an axis in Masters"));
    }
    let axes = unstated.iter().map(|axis| format!("`{axis}`")).collect::<Vec<_>>().join(", ");
    match (there, unstated.is_empty()) {
        (None, true) => None,
        (Some(there), true) => Some(format!("master `{name}` stands where master `{there}` does: move one of them in Masters")),
        (Some(there), false) => {
            Some(format!("master `{name}` stands where master `{there}` does, since its font gives no place on {axes}: set its place in Masters"))
        }
        (None, false) => {
            Some(format!("master `{name}` has the default master's place on {axes}, since its font gives none: set its place in Masters"))
        }
    }
}

/// A master of `other` made into a master of `font` with id `id`. It stands where it has the same user values there as in its
/// own font: both may map their axes in ways of their own. Where its font gives none, it has the place of the default master.
fn imported_master(p: &Params, font: &Font, other: &Font, m: &Master, id: &str) -> Result<Imported> {
    let first = font.default_master()?;
    let metric_values = font.metrics.at(font.metrics.iter().map(|def| {
        let theirs = other.metrics.iter().find(|o| o.kind == def.kind && o.name == def.name && o.filter == def.filter);
        let value = match theirs {
            Some(o) => m.metric_values.on(o.id),
            None => first.metric_values.on(def.id),
        };
        value.copied().unwrap_or_default()
    }));
    let stem_values = font.stems.at(font.stems.iter().map(|def| {
        let theirs = (!def.name.is_empty()).then(|| other.stems.iter().find(|o| o.name == def.name)).flatten();
        let value = match theirs {
            Some(o) => m.stem_values.on(o.id),
            None => first.stem_values.on(def.id),
        };
        value.copied().unwrap_or(0.0)
    }));
    let number_values = font.numbers.at(font.numbers.iter().map(|def| {
        let value = match other.numbers.iter().find(|o| o.name == def.name) {
            Some(o) => m.number_values.on(o.id),
            None => first.number_values.on(def.id),
        };
        value.copied().unwrap_or(0.0)
    }));
    let default = origin(font).unwrap_or(first);
    let mut users = user_values(other, m);
    let (mut by_class, mut unstated) = (Vec::new(), Vec::new());
    let mut location: Vec<f64> = Vec::with_capacity(font.axes.len());
    for (i, axis) in font.axes.iter().enumerate() {
        if let Some(j) = other.axes.iter().position(|o| o.tag == axis.tag) {
            location.push(m.location.design(&other.axes, j));
            continue;
        }
        match stated_by_class(font, i, other, m) {
            Some(user) => {
                users.push((axis.tag.clone(), user));
                by_class.push((i, user));
            }
            None => unstated.push(if axis.name.is_empty() { axis.tag.clone() } else { axis.name.clone() }),
        }
        location.push(default.location.design(&font.axes, i));
    }
    let mut out = m.clone();
    out.id = id.to_string();
    out.location = font.axes.at(location);
    out.metric_values = metric_values;
    out.stem_values = stem_values;
    out.number_values = number_values;
    for (tag, user) in &users {
        let Some(i) = font.axes.iter().position(|a| a.tag == *tag) else { continue };
        let at = design_for_user(font, i, &out, *user);
        if let Some(axis) = font.axes.get(i) {
            out.location.set(axis.id, at);
        }
    }
    super::variation_tools::state_place(font, &mut out, &users).map_err(|e| interp_error(p, e))?;
    // Elsewhere than at its class it stands by the styles of the font.
    let as_is = by_class.iter().filter(|(i, user)| (out.location.design(&font.axes, *i) - user).abs() < SAME_VALUE);
    let far = as_is.filter_map(|(i, user)| far_away(font, *i, *user)).collect();
    crate::linked::unmark(&mut out.user_data);
    // Its place among the files of the other font's designspace.
    out.extra.remove(Family::Designspace, "filename");
    out.extra.remove(Family::Designspace, "layer");
    out.extra.remove(Family::Designspace, glyphcraft_model::OWN_LAYER);
    // The glyphs hold the kerning groups its kerning is made to fit.
    out.extra.remove(Family::Ufo, "groups.plist");
    state_font_wide(font, &mut out);
    Ok(Imported { master: out, users, unstated, far })
}

/// Puts what `font` has one value of in place of what the font information of `master`, a master read from another font's
/// UFO, states of it: a save would keep the other font's name, version and units per em as the UFO's own.
fn state_font_wide(font: &Font, master: &mut Master) {
    use glyphcraft_model::plist::{Number, Value};
    const FONTINFO: &str = "fontinfo.plist";
    let Some(Value::Dict(mut info)) = master.extra.get(Family::Ufo, FONTINFO).cloned() else { return };
    let number = |v: u16| Value::Number(Number::int(i64::from(v)));
    let text = |v: &str| (!v.is_empty()).then(|| Value::String(v.into()));
    let values = [
        ("familyName", text(&font.family_name)),
        ("unitsPerEm", Some(number(font.units_per_em))),
        ("versionMajor", Some(number(font.version_major))),
        ("versionMinor", Some(number(font.version_minor))),
        ("note", text(&font.note)),
    ];
    for (key, value) in values {
        match value {
            Some(value) => {
                info.insert(key, value);
            }
            None => info.entries.retain(|(k, _)| k.as_str() != key),
        }
    }
    master.extra.insert(Family::Ufo, FONTINFO, Value::Dict(info));
}

/// Those of the glyphs `wanted` that `other` has and `font` lacks, with the lacking ones their components need in `master`.
fn with_components(other: &Font, font: &Font, master: &str, wanted: &[&str]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut open: Vec<&str> = wanted.iter().rev().copied().collect();
    let mut found = Vec::new();
    while let Some(name) = open.pop() {
        let Some(glyph) = other.glyph(name).filter(|_| font.glyph(name).is_none()) else { continue };
        if !seen.insert(name) {
            continue;
        }
        found.push(name.to_string());
        let layer = glyph.layers.iter().find(|l| l.id == master);
        open.extend(layer.into_iter().flat_map(|l| &l.shapes).filter_map(|shape| match shape {
            Shape::Component(c) => Some(c.glyph.as_str()),
            _ => None,
        }));
    }
    found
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
    let wanted: Vec<&str> = p.opt_strings("addGlyphs")?.unwrap_or_default();
    let mut taken = taken_ids(font);
    let mut names: HashSet<String> = font.masters.iter().map(|m| font.master_name(m).to_string()).collect();
    let mut copies_of: HashMap<String, usize> = HashMap::new();
    let mut far = Vec::new();
    // (other font, master id there, document index, new master, its kerning under the id there, glyphs to add)
    let mut plan: Vec<(Arc<Font>, String, usize, Imported, Kerning, Vec<String>)> = Vec::with_capacity(list.len());
    let mut warnings = Vec::new();
    // For each new master the glyphs its font lacks.
    let mut empties: Vec<Vec<String>> = Vec::with_capacity(list.len());
    for (n, entry) in list.iter().enumerate() {
        let obj = entry.as_object().ok_or_else(|| p.bad(format!("`sources[{n}]` must be an object {{font, master}}")))?;
        let doc_ref = obj.get("font").ok_or_else(|| p.bad(format!("`sources[{n}].font` is required")))?;
        let doc = super::shared::document_index(s, &p, &format!("sources[{n}].font"), doc_ref)?;
        let from = s.documents().get(doc).ok_or(EngineError::NoDocument)?;
        let into = s.doc()?;
        let mut copy = crate::image_carry::keyed(&from.font).unwrap_or_else(|| Font::clone(&from.font));
        let unfiled = if glyphcraft_model::is_ufo_family(into.font.source.format) {
            0
        } else {
            crate::image_carry::settle_on_disk(&mut copy, from.path.as_deref())
        };
        crate::assets::carry_image_paths(&mut copy, &ImageBase::of(from), &ImageBase::of(into));
        let (their_upm, upm) = (copy.units_per_em, into.font.units_per_em);
        if their_upm != upm {
            copy = glyphcraft_fontinfo::scale::scale_font(&copy, upm).map_err(|e| p.bad(format!("`sources[{n}]`: {e}")))?;
        }
        let mut other = Arc::new(copy);
        if super::paste_scale::mask_version(&other) != super::paste_scale::mask_version(&into.font) {
            super::paste_scale::keep_masks(Arc::make_mut(&mut other), &into.font);
        }
        let master_ref = obj.get("master").ok_or_else(|| p.bad(format!("`sources[{n}].master` is required")))?;
        let r = target::parse(master_ref).map_err(|e| p.bad(format!("`sources[{n}].master`: {e}")))?;
        let mi = target::master(&other, &r).map_err(|e| p.bad(format!("`sources[{n}].master`: {e}")))?;
        let m = other.masters.get(mi).ok_or_else(|| p.bad(format!("`sources[{n}].master`: there is no master #{mi}")))?;
        let font = s.font()?;
        let id = new_master_id(&p, &taken)?;
        taken.insert(id.clone());
        let mut imported = imported_master(&p, font, &other, m, &id)?;
        let name = font.master_name(&imported.master).to_string();
        if !name.is_empty() && !names.insert(name.clone()) {
            imported.master.name = super::instances::copy_name(&name, MAX_NAME_LEN, &mut names, &mut copies_of);
        }
        let label = font.master_label(&imported.master).to_string();
        far.extend(imported.far.iter().map(|far| format!("master `{label}` {far}")));
        if unfiled > 0 {
            warnings.push(format!(
                "master `{}`: {unfiled} {files} no file here; save that font as a .ufo folder or a .designspace first",
                label,
                files = glyphcraft_model::noun(
                    unfiled,
                    "image file of its font is in a compressed or unsaved UFO, so its images of it name",
                    "image files of its font are in a compressed or unsaved UFO, so its images of them name"
                )
            ));
        }
        if their_upm != upm {
            warnings.push(format!("master `{label}` comes from a font with {their_upm} units per em and was scaled to the {upm} of this font"));
        }
        let empty: Vec<String> = font.glyphs.iter().filter(|g| other.glyph(&g.name).is_none()).map(|g| g.name.to_string()).collect();
        if !empty.is_empty() {
            let shown: Vec<&str> = empty.iter().take(NAMED_IN_WARNING).map(String::as_str).collect();
            let more = empty.len().saturating_sub(shown.len());
            let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
            warnings.push(format!(
                "master `{label}`: {} {glyphs} missing in its font and got an empty layer: {}{rest}",
                empty.len(),
                shown.join(", "),
                glyphs = glyphcraft_model::noun(empty.len(), "glyph is", "glyphs are")
            ));
        }
        empties.push(empty);
        let added = with_components(&other, font, &m.id, &wanted);
        let extra = other.glyphs.iter().filter(|g| font.glyph(&g.name).is_none()).count().saturating_sub(added.len());
        if extra > 0 {
            warnings.push(format!(
                "master `{label}`: {extra} {glyphs} not added",
                glyphs = glyphcraft_model::noun(extra, "glyph only its font has was", "glyphs only its font has were")
            ));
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
        plan.push((other, other_id, doc, imported, kerning, added));
    }
    let font = s.font()?;
    if let Some(unknown) = wanted.iter().find(|name| font.glyph(name).is_none() && !plan.iter().any(|(.., added)| added.iter().any(|a| a == *name))) {
        return Err(p.bad(format!("`addGlyphs`: none of the other fonts has the glyph `{}`", glyphcraft_engine_base::events::clip(unknown))));
    }
    let first_id = font.default_master()?.id.clone();
    let start = font.masters.len();
    let made: Vec<Value> = plan
        .iter()
        .zip(&empties)
        .enumerate()
        .map(|(n, ((_, from, doc, Imported { master: m, .. }, ..), empty))| {
            json!({"index": start + n, "id": m.id, "name": m.name, "from": {"document": doc, "master": from}, "empty": empty})
        })
        .collect();
    let data = s.glyph_data()?;
    // Where a master stands comes first: the window shows one warning.
    let (told, left_out) = s.edit("Add Other Font", |font| {
        let (mut told, mut left_out) = (Vec::new(), Vec::new());
        for (other, from, _, Imported { master, users, unstated, .. }, kerning, added) in plan {
            let id = master.id.clone();
            left_out.extend(map_reaches(font, &master, &users));
            let other = other.with_ids_of(&[&*font]);
            let other = other.scans_apart(font, None).map_or(other, std::borrow::Cow::Owned);
            for like in added.iter().filter_map(|name| other.glyph(name)) {
                // An earlier source may have brought it.
                if font.glyph(&like.name).is_none() {
                    let width = like.layers.iter().find(|l| l.id == from).map_or(0.0, |l| l.width);
                    super::compare::add_glyph_like(font, like, width)?;
                    let mut glyph = font.glyph_mut(&like.name)?;
                    glyph.export = like.export;
                    glyph.kern_groups = like.kern_groups.clone();
                    glyph.info = like.info.clone();
                }
            }
            let mut copies = Copies::new(&other, font, &data);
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
            font.take_scans(&other.scans);
            left_out.extend(crate::image_carry::settle(font, &other.files));
            left_out.extend(super::masters::make_room(font, &id));
            told.extend(place_notice(font, &id, &unstated));
        }
        Ok((told, left_out))
    })?;
    let told: Vec<String> = far.into_iter().chain(told).chain(warnings).chain(left_out).collect();
    Ok(json!({"masters": made, "warnings": told}))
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
    let gaps = p.bool_or("emptyMismatched", false)?;
    let mut empty: Vec<Vec<String>> = Vec::new();
    let destination = p.opt_str("destination")?.map(std::path::PathBuf::from);
    if !open && destination.is_none() {
        return Err(p.bad("with `open: false`, give a `destination` folder: otherwise nothing is made"));
    }
    let font = Arc::clone(&s.doc()?.font);
    let data = s.glyph_data()?;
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
        let one = if gaps {
            generated_font_with_gaps(&p, &font, Some(&data), i)
        } else {
            generated_font(&p, &font, Some(&data), i, true).map(|(f, notes)| (f, notes, Vec::new()))
        };
        let (f, notes, without) = one.map_err(|e| match e {
            EngineError::BadParams { message, .. } => p.bad(format!("instance `{name}`: {message}")),
            other => other,
        })?;
        made.push((name, f, notes));
        empty.push(without);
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
        #[cfg(not(target_arch = "wasm32"))]
        let path = path.as_deref().zip(format).map(|(path, format)| format.image_base(path));
        #[cfg(target_arch = "wasm32")]
        let path = path.clone();
        crate::assets::carry_image_paths(f, &from, &ImageBase { path, in_ufo: from.in_ufo || as_ufo });
    }
    #[cfg(not(target_arch = "wasm32"))]
    let losses = match (&destination, format) {
        (Some(dir), Some(format)) => save_all(format, dir, &made, &paths)?,
        _ => Vec::new(),
    };
    #[cfg(target_arch = "wasm32")]
    let losses: Vec<Vec<Value>> = Vec::new();

    let mut documents = Vec::with_capacity(made.len());
    let losses = losses.into_iter().chain(std::iter::repeat_with(Vec::new));
    for ((((name, f, notes), path), empty), losses) in made.into_iter().zip(paths).zip(empty).zip(losses) {
        let mut entry = json!({"instance": name, "warnings": notes});
        crate::io::report_source(&mut entry, Vec::new(), losses);
        if let Some(o) = entry.as_object_mut().filter(|_| !empty.is_empty()) {
            o.insert("empty".into(), json!(empty));
        }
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
        let path = dir.join(format!("{stem}.{}", format.extension()));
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
/// cannot be written. Returns for each what its file cannot hold.
#[cfg(not(target_arch = "wasm32"))]
fn save_all(
    format: crate::io::SaveFormat,
    dir: &std::path::Path,
    made: &[(String, Font, Vec<String>)],
    paths: &[Option<std::path::PathBuf>],
) -> Result<Vec<Vec<Value>>> {
    super::file_io::write_together(|| {
        glyphcraft_format::output::create_dir_all(dir).map_err(|e| EngineError::Io(format!("cannot create {}: {e}", dir.display())))?;
        let save = |(made, path): (&(String, Font, Vec<String>), &Option<std::path::PathBuf>)| match path {
            Some(path) => Ok(crate::io::save(&made.1, path, format)?.losses),
            None => Ok(Vec::new()),
        };
        made.iter().zip(paths).map(save).collect()
    })
}

#[cfg(target_arch = "wasm32")]
fn target_paths(_: &Session, _: &Params, _: &std::path::Path, _: &[(String, Font, Vec<String>)]) -> Result<Vec<Option<std::path::PathBuf>>> {
    Err(EngineError::Unsupported("saving generated documents to a folder in the browser".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A master read from another font's UFO is saved with this font's name, version and units per em.
    #[test]
    fn a_master_from_another_ufo_states_this_font() {
        use glyphcraft_model::plist::{Dict, Number, Value};
        let number = |v: i64| Value::Number(Number::int(v));
        let mut info = Dict::new();
        info.insert("familyName", Value::String("Theirs".into()));
        info.insert("unitsPerEm", number(2048));
        info.insert("versionMajor", number(7));
        info.insert("note", Value::String("their note".into()));
        info.insert("openTypeOS2WeightClass", number(700));
        let mut master = Master::default();
        master.extra.insert(Family::Ufo, "fontinfo.plist", Value::Dict(info));
        let mut font = Font::new("Ours");
        (font.version_major, font.version_minor) = (1, 5);
        state_font_wide(&font, &mut master);
        let Some(Value::Dict(info)) = master.extra.get(Family::Ufo, "fontinfo.plist") else { panic!() };
        let seen = |key: &str| info.get(key).and_then(Value::as_num).map(|n| n.as_f64());
        assert_eq!(info.get("familyName").and_then(Value::as_str), Some("Ours"));
        assert_eq!((seen("unitsPerEm"), seen("versionMajor"), seen("versionMinor")), (Some(1000.0), Some(1.0), Some(5.0)));
        assert!(info.get("note").is_none());
        assert_eq!(seen("openTypeOS2WeightClass"), Some(700.0), "what is the master's own stays");
    }
}
