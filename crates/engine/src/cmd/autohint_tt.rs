//! TrueType autohinting of glyphs in the font (`glyphcraft_hinting::autohint_glyph`): the
//! autohinter's Snap and Stem instructions stored on the layers as TrueType instructions, which
//! from then on count as manual ones.
//!
//! Rows: `autohint.tt.run`, `hint.tt.autohintGlyph`.
//!
//! Each glyph is hinted on the layer its instructions live on, with the TT zones and stems that
//! apply to it there: every hint master (the main master and, with a discrete axis, one for each
//! other value), unless a layer or an instance is named. `hint.tt.autohintGlyph` also takes a
//! layer that is not a master layer (a brace, bracket or backup layer, named by its id): a brace
//! layer is hinted with the TT zones and stems of the masters interpolated at its location, any
//! other layer with its master's, and the instructions land on that layer. Control instructions
//! address points by their exported numbers (`hint.tt.getPointIndexes`). Every run is one undo step; a
//! refusal (an unknown glyph, master or instance, options or control instructions that cannot be
//! read) changes nothing. A locked glyph, and one the autohinter cannot hint, is listed under
//! `skipped` and left as it was.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_compile::Options;
use glyphcraft_compile::export_params::exported_order;
use glyphcraft_compile::points::outline_point_indexes;
use glyphcraft_hinting::control::{self, ControlInstructions};
use glyphcraft_hinting::settings::{hint_master_at, hint_masters, stated_tt_counts_differ};
use glyphcraft_hinting::tt::delta_column_key;
use glyphcraft_hinting::{
    AutoGlyph, HintSettings, MeasuredZones, PointMap, TtAutohintOptions, TtInstruction, autohint_glyph, prepare_settings_with, set_tt_instructions,
    tt_instructions,
};
use glyphcraft_interp::Designspace;
use glyphcraft_interp::instance::{InterpOptions, master_weights};
use glyphcraft_model::pinned::{intermediate_location, is_outline_layer};
use glyphcraft_model::{Font, Layer, Master, Target};
use serde_json::{Value, json};

use super::*;
use crate::params::{Params, TargetKind};

/// Most glyphs one run hints. The autohinter bounds the work per glyph by its node limit
/// (`glyphcraft_hinting::tt_auto::MAX_AUTOHINT_NODES`).
const MAX_GLYPHS_PER_RUN: usize = 1 << 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "autohint.tt.run",
            "Autohint Whole Font",
            ["Glyph", "TrueType Hinting"],
            None,
            "{glyphs?: [names] (default: every exporting glyph; locked glyphs are skipped), excludeGlyphs?: [names], instance?: name (read its TTFAutohint options and control instructions; at another value of a discrete axis the glyphs are hinted on the hint master of that value), options?: string (TTFAutohint options as long command-line options; replaces the instance's), controlInstructions?: string (replaces the instance's), hintAll?: bool (also glyphs whose layer already has TrueType instructions; default true, false skips them)} run the TrueType autohinter on each glyph's main-master layer and, with a discrete axis, the layer of each other value's hint master (with an instance, only on the layer of its hint master) and store its Snap and Stem instructions there, replacing the layer's instructions; one undo step → {hinted: [{glyph, layer?, instructions}], skipped: [{glyph, layer?, reason}], ignoredOptions: [names], warnings}",
            has_doc,
            run
        ),
        cmd!(
            "hint.tt.autohintGlyph",
            "Autohint",
            ["Glyph", "TrueType Hinting"],
            Some("Cmd+Ctrl+Alt+Shift+I"),
            "{glyphs: [names], layer?: master id or a layer id of the glyphs (a brace, bracket or backup layer; default: the main master and, with a discrete axis, the hint master of each other value)} generate Snap and Stem instructions for each glyph's layer as a starting point, replacing the instructions it has; a brace layer is hinted with the TT zones and stems of the masters interpolated at its location, any other special layer with those of its master; a locked glyph is skipped; one undo step → {hinted: [{glyph, layer?, instructions}], skipped: [{glyph, layer?, reason}], ignoredOptions: [names], warnings}",
            has_doc,
            autohint_glyph_cmd
        )
        .targets(&[TargetKind::Glyphs]),
    ]
}

/// One glyph layer hinted, ready to store.
struct Hinted {
    glyph: String,
    /// The id of the layer when it is not the master's own layer.
    layer: Option<String>,
    instructions: Vec<TtInstruction>,
}

#[derive(Default)]
struct Outcome {
    hinted: Vec<Hinted>,
    skipped: Vec<Value>,
    ignored: Vec<String>,
    warnings: Vec<String>,
}

fn run(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("autohint.tt.run", v)?;
    let font = s.font()?;
    let named = p.opt_glyphs("glyphs", font)?;
    let excluded: HashSet<String> = p.opt_strings("excludeGlyphs")?.unwrap_or_default().into_iter().map(str::to_string).collect();
    let glyphs: Vec<String> = named
        .unwrap_or_else(|| font.glyphs.iter().filter(|g| g.export).map(|g| g.name.clone()).collect())
        .into_iter()
        .filter(|g| !excluded.contains(g))
        .collect();
    let instance = match p.opt_str("instance")? {
        Some(name) => {
            Some(font.instances.iter().position(|i| i.name == name).ok_or_else(|| p.bad(format!("the font has no instance named `{name}`")))?)
        }
        None => None,
    };
    // An instance's run is on the hint master its export reads; a run without one is on every
    // hint master.
    let at = instance.and_then(|i| font.instances.get(i)).map(|i| hint_master_at(font, &i.location.in_order(&font.axes)));
    let masters = at.map_or_else(|| hint_masters(font), |m| vec![m]);
    let mut runs = Vec::new();
    for master in masters {
        let mut settings = match instance {
            Some(i) => HintSettings::for_instance(font, i, &master),
            None => HintSettings::for_master(font, &master),
        }
        .map_err(|e| p.bad(format!("the hinting parameters cannot be read: {e}")))?;
        if let Some(text) = p.opt_str("options")? {
            settings.tt_autohint_options = Some(text.to_string());
        }
        if let Some(text) = p.opt_str("controlInstructions")? {
            settings.tt_autohint_control = Some(text.to_string());
        }
        runs.push((master, settings));
    }
    let outcome = hint_masters_layers(&p, font, &glyphs, &runs, instance, p.bool_or("hintAll", true)?)?;
    store(s, "Autohint TrueType", runs.first().map(|(m, _)| m.as_str()), outcome)
}

fn autohint_glyph_cmd(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.autohintGlyph", v)?;
    let font = s.font()?;
    let glyphs = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if let Some(id) = p.opt_str("layer")?
        && font.master(id).is_err()
    {
        if !glyphs.iter().filter_map(|g| font.glyph(g)).any(|g| g.layers.iter().any(|l| l.id == id)) {
            return Err(p.bad(format!("`layer`: there is no master or layer `{id}`")));
        }
        let outcome = hint_special_layers(&p, font, &glyphs, id)?;
        return store(s, "Autohint", None, outcome);
    }
    let masters = match p.opt_str("layer")? {
        Some(id) => vec![font.master(id).map_err(|_| p.bad(format!("`layer`: there is no master `{id}`")))?.id.clone()],
        None => hint_masters(font),
    };
    let mut runs = Vec::new();
    for master in masters {
        let settings = HintSettings::for_master(font, &master).map_err(|e| p.bad(format!("the hinting parameters cannot be read: {e}")))?;
        runs.push((master, settings));
    }
    let outcome = hint_masters_layers(&p, font, &glyphs, &runs, None, true)?;
    store(s, "Autohint", runs.first().map(|(m, _)| m.as_str()), outcome)
}

/// Hints `glyphs` on the layer of each master of `runs`, with that master's settings, without
/// changing the font. With `hint_all` false a layer that has instructions is left. The rows of
/// every master but the first name their layer.
/// Control instructions name the glyphs of the export of the instance at `instance`, or of each master without one.
fn hint_masters_layers(
    p: &Params,
    font: &Font,
    glyphs: &[String],
    runs: &[(String, HintSettings)],
    instance: Option<usize>,
    hint_all: bool,
) -> Result<Outcome> {
    let mut all = Outcome::default();
    for (i, (master, settings)) in runs.iter().enumerate() {
        let has_hints = |name: &String| {
            // Instructions that cannot be read are not replaced either.
            !hint_all && font.glyph(name).and_then(|g| g.layer(master)).is_some_and(|l| tt_instructions(l).map_or(true, |list| !list.is_empty()))
        };
        let (kept, todo): (Vec<String>, Vec<String>) = glyphs.iter().cloned().partition(has_hints);
        let target = instance.map_or_else(|| Target::Master(master.clone()), Target::Instance);
        let mut out = hint_layers(p, font, &todo, master, settings, &target)?;
        out.skipped.extend(kept.iter().map(|name| json!({"glyph": name, "reason": "the layer already has TrueType instructions"})));
        if i > 0 {
            // A locked glyph is listed once.
            out.skipped.retain(|row| row.get("glyph").and_then(Value::as_str).and_then(|n| font.glyph(n)).is_none_or(|g| !g.info.locked));
            for h in &mut out.hinted {
                h.layer = Some(master.clone());
            }
            for row in out.skipped.iter_mut().filter_map(Value::as_object_mut) {
                row.insert("layer".into(), json!(master));
            }
        }
        all.hinted.append(&mut out.hinted);
        all.skipped.append(&mut out.skipped);
        for (to, from) in [(&mut all.ignored, out.ignored), (&mut all.warnings, out.warnings)] {
            for line in from {
                if !to.contains(&line) {
                    to.push(line);
                }
            }
        }
    }
    Ok(all)
}

/// What a run needs to hint glyphs with one set of hint settings.
struct Prepared {
    /// The settings with the zones of each script, as an autohinted export measures them.
    settings: HintSettings,
    options: TtAutohintOptions,
    /// The control instructions of each glyph named in `control`.
    by_glyph: HashMap<String, ControlInstructions>,
    measured: MeasuredZones,
}

/// Reads the TTFAutohint options and control instructions of `settings` and measures the zones of
/// each script. Options the autohinter does not apply go to `out.ignored`, the measure's warnings
/// to `out.warnings`. Control instructions name the glyphs of the font exported at `target`.
fn prepare(p: &Params, font: &Font, settings: &HintSettings, target: &Target, out: &mut Outcome) -> Result<Prepared> {
    let options = match settings.tt_autohint_options.as_deref() {
        Some(text) => {
            let (o, ignored) = TtAutohintOptions::parse(text).map_err(|e| p.bad(format!("the TTFAutohint options cannot be read: {e}")))?;
            out.ignored.extend(ignored);
            out.ignored.extend(o.export_only());
            o
        }
        None => TtAutohintOptions::default(),
    };
    let mut control: ControlInstructions = match settings.tt_autohint_control.as_deref() {
        Some(text) => control::parse(text).map_err(|e| p.bad(format!("the TTFAutohint control instructions cannot be read: {e}")))?,
        None => ControlInstructions::default(),
    };
    if !control.lines.is_empty() || !control.styles.is_empty() {
        let order = exported_order(font, target, &Options::default())
            .map_err(|e| p.bad(format!("the TTFAutohint control instructions name glyphs of a font that cannot be exported: {e}")))?;
        let resolved = control.resolve_exported(&order).map_err(|e| p.bad(format!("the TTFAutohint control instructions cannot be read: {e}")))?;
        out.warnings.extend(resolved);
    }
    let mut prepared = settings.clone();
    let measured = prepare_settings_with(font, &mut prepared, &options, &control);
    out.warnings.extend(measured.warnings.iter().cloned());
    let by_glyph = control.by_glyph(font, &mut out.warnings);
    Ok(Prepared { settings: prepared, options, by_glyph, measured })
}

/// Hints `glyphs`, but the locked ones, on their `master` layers without changing the font, for its export at `target`.
fn hint_layers(p: &Params, font: &Font, glyphs: &[String], master: &str, settings: &HintSettings, target: &Target) -> Result<Outcome> {
    if glyphs.len() > MAX_GLYPHS_PER_RUN {
        return Err(p.bad(format!("{} glyphs: one run hints at most {MAX_GLYPHS_PER_RUN}", glyphs.len())));
    }
    let mut out = Outcome::default();
    let prep = prepare(p, font, settings, target, &mut out)?;
    let column = font.master(master).ok().map(|m| delta_column_key(&m.location.in_order(&font.axes)));
    crate::work::plan(glyphs.len());
    for name in glyphs {
        crate::work::check()?;
        crate::work::advance(1, name);
        let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
        if glyph.info.locked {
            out.skipped.push(super::common::locked_entry(name));
            continue;
        }
        let Some(layer) = glyph.layer(master) else {
            out.skipped.push(json!({"glyph": name, "reason": "the glyph has no layer for this master"}));
            continue;
        };
        if let Some(instructions) = hint_layer(font, &prep, name, layer, master, column.as_deref(), &mut out) {
            out.hinted.push(Hinted { glyph: name.clone(), layer: None, instructions });
        }
    }
    Ok(out)
}

/// Hints the layer `layer_id` of each of `glyphs`, a layer that is not a master layer, without
/// changing the font. A locked glyph, one without such a layer and a colour layer are skipped. A brace layer
/// is hinted with the TT zones and stems of the masters interpolated at its location, any other
/// layer with its master's; its Delta column is the layer's location for a brace layer, else its
/// master's, and control instructions address the points of its master's export.
fn hint_special_layers(p: &Params, font: &Font, glyphs: &[String], layer_id: &str) -> Result<Outcome> {
    if glyphs.len() > MAX_GLYPHS_PER_RUN {
        return Err(p.bad(format!("{} glyphs: one run hints at most {MAX_GLYPHS_PER_RUN}", glyphs.len())));
    }
    let mut out = Outcome::default();
    // The settings per master and location, each prepared once.
    let mut cache: BTreeMap<(String, Vec<u64>), Prepared> = BTreeMap::new();
    crate::work::plan(glyphs.len());
    for name in glyphs {
        crate::work::check()?;
        crate::work::advance(1, name);
        let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
        if glyph.info.locked {
            out.skipped.push(super::common::locked_entry(name));
            continue;
        }
        let Some(layer) = glyph.layers.iter().find(|l| l.id == layer_id) else {
            out.skipped.push(json!({"glyph": name, "layer": layer_id, "reason": "the glyph has no such layer"}));
            continue;
        };
        if !is_outline_layer(layer) {
            out.skipped.push(json!({"glyph": name, "layer": layer_id, "reason": "a color layer is not hinted"}));
            continue;
        }
        let at = intermediate_location(font, layer);
        let key = (layer.master.clone(), at.iter().flatten().map(|v| v.to_bits()).collect::<Vec<u64>>());
        if !cache.contains_key(&key) {
            let mut settings = HintSettings::for_master(font, &layer.master)
                .map_err(|e| p.bad(format!("the hinting parameters of master `{}` cannot be read: {e}", layer.master)))?;
            if let Some(at) = &at {
                interpolate_tt_values(font, &mut settings, at, &mut out.warnings);
            }
            let prep = prepare(p, font, &settings, &Target::Master(layer.master.clone()), &mut out)?;
            cache.insert(key.clone(), prep);
        }
        let Some(prep) = cache.get(&key) else { continue };
        let column = match &at {
            Some(at) => Some(delta_column_key(at)),
            None => font.master(&layer.master).ok().map(|m| delta_column_key(&m.location.in_order(&font.axes))),
        };
        if let Some(instructions) = hint_layer(font, prep, name, layer, &layer.master, column.as_deref(), &mut out) {
            out.hinted.push(Hinted { glyph: name.clone(), layer: Some(layer.id.clone()), instructions });
        }
    }
    out.ignored.sort();
    out.ignored.dedup();
    Ok(out)
}

/// Sets the positions and sizes of the TT zones of `settings`, and the sizes of its TT stems, to
/// those of the masters interpolated at the design location `at`. When the masters state a
/// different number of zones or stems the settings stay the layer's master's, with a warning.
fn interpolate_tt_values(font: &Font, settings: &mut HintSettings, at: &[f64], warnings: &mut Vec<String>) {
    let weights = Designspace::for_static(font, at)
        .and_then(|(ds, _)| ds.location_from_design(at).and_then(|location| master_weights(&ds, &location, &InterpOptions::default())));
    let weights = match weights {
        Ok(w) => w,
        Err(e) => {
            warnings.push(format!("the masters cannot be interpolated at the layer's location ({e}), so its master's TT zones and stems are used"));
            return;
        }
    };
    let mut lists: Vec<(HintSettings, f64)> = Vec::new();
    for (id, w) in weights.iter().filter(|(_, w)| *w != 0.0) {
        match HintSettings::for_master(font, id) {
            Ok(s) => lists.push((s, *w)),
            Err(e) => {
                warnings.push(format!("the TT zones and stems of master `{id}` cannot be read ({e}), so the layer's master's are used"));
                return;
            }
        }
    }
    let weighted: Vec<&Master> = weights.iter().filter(|(_, w)| *w != 0.0).filter_map(|(id, _)| font.masters.iter().find(|m| &m.id == id)).collect();
    if stated_tt_counts_differ(&weighted) {
        warnings.push("the masters' TTFZones and TTFStems differ in number, so the layer is hinted with its master's values".into());
        return;
    }
    let (zones, stems) = (settings.tt_zones.len(), settings.tt_stems.len());
    let sum = |value: &dyn Fn(&HintSettings) -> Option<f64>| -> Option<f64> {
        let mut total = 0.0;
        for (s, w) in &lists {
            total += w * value(s)?;
        }
        total.is_finite().then_some(total)
    };
    for i in 0..zones {
        if let (Some(position), Some(size)) = (sum(&|s| s.tt_zones.get(i).map(|z| z.position)), sum(&|s| s.tt_zones.get(i).map(|z| z.size)))
            && let Some(z) = settings.tt_zones.get_mut(i)
        {
            z.position = position;
            z.size = size;
        }
    }
    for i in 0..stems {
        if let Some(size) = sum(&|s| s.tt_stems.get(i).map(|t| t.size))
            && let Some(t) = settings.tt_stems.get_mut(i)
        {
            t.size = size;
        }
    }
}

/// Hints `layer` of glyph `name`, a layer of master `master`, and returns its instructions, else
/// records why it cannot be hinted. `column` is the Delta column of the corrections the control
/// instructions make.
fn hint_layer(
    font: &Font,
    prep: &Prepared,
    name: &str,
    layer: &Layer,
    master: &str,
    column: Option<&str>,
    out: &mut Outcome,
) -> Option<Vec<TtInstruction>> {
    let skip = |out: &mut Outcome, reason: String| {
        let mut row = json!({"glyph": name, "reason": reason});
        if let (false, Some(map)) = (layer.is_master_layer(), row.as_object_mut()) {
            map.insert("layer".into(), json!(layer.id));
        }
        out.skipped.push(row);
    };
    let (settings, options) = (&prep.settings, &prep.options);
    let style = prep.measured.styles.of(font, name, options);
    let Some(group) = style.group() else {
        skip(out, "the glyph is left as drawn by the Fallback Scaling option".into());
        return None;
    };
    let zones = prep.measured.styles.zones_of(style, &settings.tt_zones_for(font, name));
    let stems = prep.measured.styles.stems_of(group, settings, settings.tt_stems_for(font, name));
    // Exported point numbers, needed only when control instructions name the glyph.
    let no_control = ControlInstructions::default();
    let control = prep.by_glyph.get(name).unwrap_or(&no_control);
    let map = if !control.lines.is_empty() {
        outline_point_indexes(font, &Target::Master(master.to_string()), name, &Options::default()).ok().flatten()
    } else {
        None
    };
    let input = AutoGlyph {
        glyph: name,
        layer,
        settings,
        zones: Some(&zones),
        stems: Some(&stems),
        options,
        control,
        points: map.as_ref().map(|m| m as &dyn PointMap),
        delta_column: column,
    };
    match autohint_glyph(&input) {
        Ok(mut h) => {
            out.warnings.extend(h.warnings);
            h.instructions.extend(glyphcraft_hinting::shifts_as_deltas(&h.shifts, column, &mut out.warnings));
            // Checked on a copy, so a layer that cannot take them is skipped, not the run refused.
            if let Err(e) = set_tt_instructions(&mut layer.clone(), &h.instructions) {
                skip(out, e.to_string());
                return None;
            }
            Some(h.instructions)
        }
        Err(e) => {
            skip(out, e.to_string());
            None
        }
    }
}

/// Stores what `outcome` hinted as one undo step and reports it. `master`: the master whose layers
/// the instructions go to, except where a hinted layer names its own id.
fn store(s: &mut Session, label: &str, master: Option<&str>, outcome: Outcome) -> Result<Value> {
    let Outcome { hinted, skipped, ignored, warnings } = outcome;
    s.edit(label, |font| {
        for h in &hinted {
            let mut glyph = font.glyph_mut(&h.glyph)?;
            let id = h.layer.as_deref().or(master).unwrap_or_default();
            let layer = glyph
                .layers
                .iter_mut()
                .find(|l| l.id == id)
                .ok_or_else(|| crate::EngineError::Internal(format!("glyph `{}` has no layer `{id}`", h.glyph)))?;
            set_tt_instructions(layer, &h.instructions).map_err(|e| crate::EngineError::Internal(format!("glyph `{}`: {e}", h.glyph)))?;
        }
        Ok(())
    })?;
    let list: Vec<Value> = hinted
        .iter()
        .map(|h| {
            let mut row = json!({"glyph": h.glyph, "instructions": h.instructions.len()});
            if let (Some(id), Some(map)) = (&h.layer, row.as_object_mut()) {
                map.insert("layer".into(), json!(id));
            }
            row
        })
        .collect();
    Ok(json!({"hinted": list, "skipped": skipped, "ignoredOptions": ignored, "warnings": warnings}))
}
