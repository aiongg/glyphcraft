//! Part of `cmd::variation_tools`: what more than one area uses of it.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_fontinfo::{MAX_MASTERS, MAX_METRIC_DEFS, MAX_STEM_DEFS};
use glyphcraft_interp::designspace::Location;
use glyphcraft_interp::params::{self as iparams, AXIS_MAPPINGS, AxisLocationEntry, VIRTUAL_MASTER};
use glyphcraft_model::axes::{self, Mapping};
use glyphcraft_model::plist::{Num, Value as PValue};
use glyphcraft_model::{
    Axes, Axis, Defs, Font, Glyph, GlyphTable, KernContext, KernTable, Kerning, MAX_GLYPHS, MAX_NAME_LEN, Master, MasterKerning, MetricDef,
    NumberDef, Params as ModelParams, Shape, Source, StemDef, StyleClass, fc_keys, guide_data,
};

use super::*;
use crate::params::kind;

/// The parameter that places the glyphs it names elsewhere than their export: design coordinates
/// in axis order, then `include:` and the glyphs.
pub const LOCAL_INTERPOLATION: &str = "Local Interpolation";
/// The parameter of an export that interpolates y at another design coordinate on the weight axis.
pub const INTERPOLATION_WEIGHT_Y: &str = "InterpolationWeightY";

/// The external coordinate at the design coordinate `design` of an axis with the map `map`: beyond
/// its ends, along the segment there, so that the coordinates keep their order whether they rise or
/// fall. A map without such a segment is shifted.
pub fn external_at(map: &Mapping, design: f64) -> f64 {
    let mut points: Vec<(f64, f64)> = map.pairs().iter().map(|(user, design)| (*design, *user)).collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points.dedup_by(|a, b| a.0 == b.0);
    let (low, high) = match points.as_slice() {
        [low0, low1, ..] if design < low0.0 => (*low0, *low1),
        [.., high0, high1] if design > high1.0 => (*high0, *high1),
        _ => return map.to_user(design),
    };
    if low.1 == high.1 {
        return map.to_user(design);
    }
    low.1 + (design - low.0) * (high.1 - low.1) / (high.0 - low.0)
}

/// Gives `master`, which `font` is about to get, an `Axis Location` for its place where those of the masters make the axis map:
/// one master without it takes the map from all of them. On each axis it is the value in `users`, by the axis's tag, else the one of
/// a master at the same place there, else what the map comes to.
pub fn state_place(font: &Font, master: &mut Master, users: &[(String, f64)]) -> std::result::Result<(), glyphcraft_interp::InterpError> {
    if !axes::uses_axis_locations(font) {
        return Ok(());
    }
    let mut entries = Vec::with_capacity(font.axes.len());
    for (i, axis) in font.axes.iter().enumerate() {
        let design = master.location.design(&font.axes, i);
        let there = font.masters.iter().find(|m| m.location.design(&font.axes, i) == design).map(|m| axes::master_user_value(font, i, m));
        let given = users.iter().find(|(tag, _)| *tag == axis.tag).map(|(_, user)| *user);
        let location = match (given, there) {
            (Some(user), Some(there)) if (user - there).abs() < axes::SAME_VALUE => there,
            (Some(user), _) => user,
            (None, Some(there)) => there,
            (None, None) => {
                let map = axes::location_map(font, i).unwrap_or_else(|| axes::mapping(font, i));
                (external_at(&map, design) * 1e6).round() / 1e6
            }
        };
        entries.push(AxisLocationEntry { axis: axis.name.clone(), location });
    }
    master.params = iparams::set_axis_location(&master.params, &entries)?;
    Ok(())
}

/// A number from a parameter value that may be written as text (`"600"`).
pub fn param_number(v: &PValue) -> Option<f64> {
    let n = match v {
        PValue::String(s) => s.as_str().trim().parse::<f64>().ok()?,
        other => other.as_num().map(Num::as_f64)?,
    };
    n.is_finite().then_some(n)
}

/// The user value on a weight (`wght`) or width (any other `tag`) axis that the class in the parameter `param` stands for.
pub fn class_param(params: &ModelParams, param: &str, tag: &str) -> Option<f64> {
    let class = params.get(param).and_then(param_number)?.trunc();
    if tag == "wght" { (1.0..=1000.0).contains(&class).then_some(class) } else { axes::width_class_value(class) }
}

/// Where a single-master font sits on a weight (`wght`: the weight class) or width (`wdth`: the
/// percentage its width class stands for) axis: the `weightClass` or `widthClass` parameter of
/// its master, else of the font, else its first static instance's class; 400 and 100 when it
/// states none.
fn style_position(font: &Font, master: &Master, tag: &str) -> f64 {
    let wght = tag == "wght";
    let param = if wght { "weightClass" } else { "widthClass" };
    if let Some(v) = class_param(&master.params, param, tag).or_else(|| class_param(&font.info.params, param, tag)) {
        return v;
    }
    match font.instances.iter().find(|i| i.kind.is_none()) {
        Some(inst) => glyphcraft_model::axes::instance_class_value(inst, tag),
        None if wght => 400.0,
        None => 100.0,
    }
}

/// The OS/2 width class (1 to 9) whose percentage is `percent`.
fn width_class_code(percent: f64) -> Option<f64> {
    (1..=9u8).map(f64::from).find(|c| glyphcraft_model::axes::width_class_value(*c) == Some(percent))
}

/// One font being merged.
pub struct MergeSource<'f> {
    pub label: &'f str,
    pub font: &'f Font,
    pub master: &'f Master,
    pub weight: f64,
    pub width: f64,
}

fn same_metric(a: &MetricDef, b: &MetricDef) -> bool {
    a.kind == b.kind && a.name == b.name && a.filter == b.filter
}

fn same_stem(a: &StemDef, b: &StemDef) -> bool {
    a.name == b.name && a.horizontal == b.horizontal && a.filter == b.filter
}

fn same_number(a: &NumberDef, b: &NumberDef) -> bool {
    a.name == b.name
}

/// The definitions of the first font with those of the later fonts it lacks appended.
fn merged_defs<T: Clone>(sources: &[MergeSource<'_>], defs: impl Fn(&Font) -> &[T], same: impl Fn(&T, &T) -> bool) -> Vec<T> {
    let mut out: Vec<T> = Vec::new();
    for src in sources {
        for d in defs(src.font) {
            if !out.iter().any(|x| same(x, d)) {
                out.push(d.clone());
            }
        }
    }
    out
}

/// A master's values in the order of the merged definitions, `value` giving the one for a definition of its own font: a definition its
/// font lacks has the default value.
fn values_for<T, V: Copy + Default>(merged: &[T], own: &[T], value: impl Fn(&T) -> Option<V>, same: impl Fn(&T, &T) -> bool) -> Vec<V> {
    merged.iter().map(|d| own.iter().find(|x| same(x, d)).and_then(&value).unwrap_or_default()).collect()
}

/// A layer id of the 8-4-4-4-12 hex form, new in `glyph`. It depends only on `seed`, so a replay
/// gives the same id.
fn new_layer_id(glyph: &Glyph, seed: &str) -> Option<String> {
    fn fnv(basis: u64, text: &str) -> u64 {
        text.bytes().fold(basis, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3))
    }
    (0u32..10_000).find_map(|n| {
        let text = format!("{seed}#{n}");
        let (a, b) = (fnv(0xCBF2_9CE4_8422_2325, &text), fnv(0x6C62_272E_07BB_0142, &text));
        let id = format!("{:08X}-{:04X}-{:04X}-{:04X}-{:012X}", a >> 32, (a >> 16) & 0xFFFF, a & 0xFFFF, b >> 48, b & 0xFFFF_FFFF_FFFF);
        (!glyph.layers.iter().any(|l| l.id == id)).then_some(id)
    })
}

fn kern_direction(k: &Kerning, i: usize) -> &KernTable {
    match i {
        0 => &k.ltr,
        1 => &k.rtl,
        _ => &k.vertical,
    }
}

/// [`merge_fonts`] for fonts that nothing but their order places: one axis, the masters at 1, 2,
/// 3…, each with the id and name `names` gives it. The layers and the kerning stay as each font has
/// them: the caller compares the outlines, or writes them back.
pub(super) fn merge_in_order(fonts: &[(String, Arc<Font>)], names: &[String]) -> std::result::Result<Font, String> {
    let (base, mut sources) = merge_sources(fonts)?;
    for (i, s) in sources.iter_mut().enumerate() {
        s.weight = (i + 1) as f64;
    }
    let axes = vec![Axis { name: "Order".into(), tag: "ORDR".into(), ..Default::default() }];
    assemble(base, &sources, axes, |s| vec![s.weight], Some(names)).map(|(font, _)| font)
}

/// The fonts as merge sources, placed by their style classes, and the first of them.
pub fn merge_sources(fonts: &[(String, Arc<Font>)]) -> std::result::Result<(&Font, Vec<MergeSource<'_>>), String> {
    let Some((_, base)) = fonts.first() else { return Err("there are no fonts to merge".into()) };
    if fonts.len() > MAX_MASTERS {
        return Err(format!("a font has at most {MAX_MASTERS} masters"));
    }
    let mut sources: Vec<MergeSource> = Vec::with_capacity(fonts.len());
    for (label, font) in fonts {
        let master = match font.masters.as_slice() {
            [m] => m,
            list => {
                return Err(format!(
                    "`{label}` has {} {masters}: each font to merge needs exactly one",
                    list.len(),
                    masters = glyphcraft_model::noun(list.len(), "master", "masters")
                ));
            }
        };
        if font.units_per_em != base.units_per_em {
            return Err(format!("`{label}` has {} units per em and the first font {}", font.units_per_em, base.units_per_em));
        }
        let (weight, width) = (style_position(font, master, "wght"), style_position(font, master, "wdth"));
        sources.push(MergeSource { label, font, master, weight, width });
    }
    Ok((base.as_ref(), sources))
}

/// The kerning of each font for the merged font's `glyphs`, and what the caller should tell the user.
fn kerning_of<'f>(sources: &[MergeSource<'f>], glyphs: &GlyphTable) -> (Vec<Cow<'f, Kerning>>, Vec<String>) {
    let mut notes = Vec::new();
    let tables = sources
        .iter()
        .map(|src| {
            let label = src.label;
            match super::kern_carry::kerning_for(src.font, &src.master.id, glyphs) {
                Some((kerning, flattened)) => {
                    if flattened {
                        notes.push(format!(
                            "`{label}`: its kerning groups differ from those of the fonts before it; the kerning of the groups that differ is in pairs of their glyphs now"
                        ));
                    }
                    Cow::Owned(kerning)
                }
                None => {
                    notes.push(format!(
                        "`{label}`: its kerning groups differ from those of the fonts before it, and have too many glyphs to make pairs of: check the group kerning of its master"
                    ));
                    Cow::Borrowed(src.font.kerning.as_ref())
                }
            }
        })
        .collect();
    (tables, notes)
}

/// The sources as the masters of one font with these axes, each at `location`, and what the caller
/// should tell the user. `names` renames the masters, and leaves the kerning as each font has it.
pub fn assemble(
    base: &Font,
    sources: &[MergeSource<'_>],
    axes: Vec<Axis>,
    location: impl Fn(&MergeSource<'_>) -> Vec<f64>,
    names: Option<&[String]>,
) -> std::result::Result<(Font, Vec<String>), String> {
    let axes = Axes::from(axes);
    let metrics = Defs::from(merged_defs(sources, |f| &*f.metrics, same_metric));
    let stems = Defs::from(merged_defs(sources, |f| &*f.stems, same_stem));
    let numbers = Defs::from(merged_defs(sources, |f| &*f.numbers, same_number));
    if metrics.len() > MAX_METRIC_DEFS {
        return Err(format!("the fonts define {} metrics together; a font has at most {MAX_METRIC_DEFS}", metrics.len()));
    }
    if stems.len() > MAX_STEM_DEFS {
        return Err(format!("the fonts define {} stems together; a font has at most {MAX_STEM_DEFS}", stems.len()));
    }

    // Master ids: a font keeps its own unless an earlier font took it or a special layer uses it.
    let layer_ids: HashSet<&str> = sources
        .iter()
        .flat_map(|s| s.font.glyphs.iter().flat_map(|g| g.layers.iter().filter(|l| !l.is_master_layer()).map(|l| l.id.as_str())))
        .collect();
    let mut ids: Vec<String> = Vec::with_capacity(sources.len());
    for (i, src) in sources.iter().enumerate() {
        let free = |id: &str| !ids.iter().any(|x| x == id) && !layer_ids.contains(id);
        let wanted = names.and_then(|n| n.get(i)).unwrap_or(&src.master.id);
        let id = if free(wanted) {
            wanted.clone()
        } else {
            (1..=10_000u32).map(|n| format!("m{n:02}")).find(|id| free(id)).ok_or("could not find a free master id")?
        };
        ids.push(id);
    }

    let mut masters = Vec::with_capacity(sources.len());
    let (mut taken, mut numbers_of_copies) = (HashSet::new(), HashMap::new());
    for (src, id) in sources.iter().zip(&ids) {
        let mut m = src.master.clone();
        m.id = id.clone();
        let own_name = src.font.master_name(src.master);
        if names.is_some() {
            m.name = id.clone();
        } else if !own_name.is_empty() && !taken.insert(own_name.to_string()) {
            m.name = super::instances::copy_name(own_name, MAX_NAME_LEN, &mut taken, &mut numbers_of_copies);
        }
        m.location = axes.at(location(src));
        m.metric_values = metrics.at(values_for(&metrics, &src.font.metrics, |d| src.master.metric_values.on(d.id).copied(), same_metric));
        guide_data::renumber_lines(&mut m, |i| src.font.metrics.get(i).and_then(|d| metrics.iter().position(|o| same_metric(o, d))));
        m.stem_values = stems.at(values_for(&stems, &src.font.stems, |d| src.master.stem_values.on(d.id).copied(), same_stem));
        m.number_values = numbers.at(values_for(&numbers, &src.font.numbers, |d| src.master.number_values.on(d.id).copied(), same_number));
        // The master belongs to the new document, not to the file it came from.
        crate::linked::unmark(&mut m.user_data);
        masters.push(m);
    }

    let mut order: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for src in sources {
        for g in src.font.glyphs.iter() {
            if seen.insert(g.name.as_str()) {
                order.push(g.name.as_str());
            }
        }
        if order.len() > MAX_GLYPHS {
            return Err(format!("the fonts have more than {MAX_GLYPHS} glyphs together"));
        }
    }
    let mut glyphs: Vec<Arc<Glyph>> = Vec::with_capacity(order.len());
    for name in order {
        let mut merged: Option<Glyph> = None;
        for (src, id) in sources.iter().zip(&ids) {
            let Some(g) = src.font.glyph(name) else { continue };
            let out = merged.get_or_insert_with(|| Glyph { layers: Vec::new(), ..Glyph::clone(g) });
            for layer in g.layers.iter().filter(|l| l.master == src.master.id) {
                let mut layer = layer.clone();
                if layer.is_master_layer() {
                    layer.id = id.clone();
                } else if out.layers.iter().any(|l| l.id == layer.id) || ids.contains(&layer.id) {
                    let seed = format!("{name}|{}|{id}", layer.id);
                    layer.id = new_layer_id(out, &seed).ok_or_else(|| format!("could not find a free layer id in glyph `{name}`"))?;
                }
                layer.master = id.clone();
                out.layers.push(layer);
            }
        }
        if let Some(g) = merged {
            glyphs.push(Arc::new(g));
        }
    }

    let glyphs = GlyphTable::from_glyphs(glyphs);
    let (tables, notes): (Vec<Cow<'_, Kerning>>, Vec<String>) = match names {
        Some(_) => (sources.iter().map(|src| Cow::Borrowed(src.font.kerning.as_ref())).collect(), Vec::new()),
        None => kerning_of(sources, &glyphs),
    };
    let mut kerning = Kerning::default();
    for (i, slot) in [&mut kerning.ltr, &mut kerning.rtl, &mut kerning.vertical].into_iter().enumerate() {
        let entries: Vec<MasterKerning> = sources
            .iter()
            .zip(&ids)
            .zip(&tables)
            .flat_map(|((src, id), table)| {
                kern_direction(table, i)
                    .0
                    .iter()
                    .filter(move |m| m.master == src.master.id)
                    .map(move |m| MasterKerning { master: id.clone(), firsts: m.firsts.clone() })
            })
            .collect();
        *slot = KernTable::new(entries);
    }
    for (src, id) in sources.iter().zip(&ids) {
        for c in &src.font.kerning.context {
            let values: Vec<(String, f64)> = c.values.iter().filter(|(m, _)| *m == src.master.id).map(|(_, v)| (id.clone(), *v)).collect();
            if values.is_empty() {
                continue;
            }
            match kerning.context.iter_mut().find(|x| x.context == c.context) {
                Some(x) => x.values.extend(values),
                None => kerning.context.push(KernContext { context: c.context.clone(), values }),
            }
        }
    }

    let mut instance_ids: HashSet<String> = HashSet::new();
    let mut instances = Vec::with_capacity(sources.len());
    for (src, m) in sources.iter().zip(&masters) {
        let mut inst = src.font.instances.iter().find(|i| i.kind.is_none()).cloned().unwrap_or_default();
        if inst.name.is_empty() {
            inst.name = m.name.clone();
        }
        inst.location = m.location.clone();
        inst.interpolation.clear();
        inst.manual_interpolation = false;
        // Both read as coordinates on the font's axes, which a font with one master does not use.
        inst.params.remove(LOCAL_INTERPOLATION);
        inst.params.remove(INTERPOLATION_WEIGHT_Y);
        if glyphcraft_model::axes::instance_class_value(&inst, "wght") != src.weight {
            inst.params.remove("weightClass");
            inst.weight_class = Some(StyleClass::Number(src.weight));
        }
        if glyphcraft_model::axes::instance_class_value(&inst, "wdth") != src.width {
            inst.params.remove("widthClass");
            inst.width_class = width_class_code(src.width).map(StyleClass::Number);
        }
        if let Some(id) = &inst.id
            && !instance_ids.insert(id.clone())
        {
            inst.id = None;
        }
        instances.push(inst);
    }

    let mut out = Font::clone(base);
    // A font with several masters that no single input file describes.
    out.source = Source::default();
    out.axes = axes;
    out.metrics = metrics;
    out.stems = stems;
    out.numbers = numbers;
    out.masters = Arc::new(masters);
    out.instances = Arc::new(instances);
    // Each instance carries its own class; a font-wide one would give every instance the first font's.
    let info = Arc::make_mut(&mut out.info);
    info.params.remove("weightClass");
    info.params.remove("widthClass");
    // What the first font says of its own axes does not hold on the new ones.
    for name in [AXIS_MAPPINGS, VIRTUAL_MASTER, LOCAL_INTERPOLATION] {
        info.params.remove(name);
    }
    let data = &mut info.user_data.0;
    if let Some(i) = data.entries.iter().position(|(k, _)| k.as_str() == fc_keys::CROSS_AXIS_MAPPINGS) {
        data.remove_at(i);
    }
    out.glyphs = glyphs;
    out.kerning = Arc::new(kerning);
    Ok((out, notes))
}
