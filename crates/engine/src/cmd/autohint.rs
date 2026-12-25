//! PostScript autohinting of glyphs in the font (`glyphcraft-autohint`): the autohinter's stems
//! stored on the layers as PostScript hints, which from then on count as manual hints.
//!
//! Rows: `autohint.ps.run`, `hint.ps.autohintGlyph`.
//!
//! Each glyph is hinted as a CFF export of the master would hint it
//! (`glyphcraft_compile::cff_hints`): the master's outline with components decomposed, drawn as
//! a charstring draws it, against the zones and stems of the Private dict that export writes.
//! A glyph of an opened compiled font that is drawn clockwise around its ink is turned to the direction
//! the autohinter reads; the outline in the font stays as it is.
//! Only stems are stored: a layer holds stem and ghost hints, and an export builds the hint
//! masks from them again; counter masks and flex are the export's alone. Each edge is linked to
//! the layer's first on-curve node at that position, else stored as a number, so the hints
//! follow the outline into the other masters.
//!
//! Override sets from fontinfo text (`autohint.ps.fontinfoOverrides`) are read against each
//! master's set, so a glyph a set takes is hinted with that set's zones and stems in every
//! master. Overlap handling (`autohint.ps.overlapCorrection`) needs the overlap-free outline,
//! which the autohinter cannot make: it is made here (`cff_hints::overlap_free`) for each layer
//! whose glyph the options select, and passed only when removing overlaps changes the outline.
//!
//! `hint.ps.autohintGlyph` also hints a layer that is not a master layer (a brace, bracket or
//! backup layer, named by its id): a brace layer is hinted against the zones and stems of the
//! masters interpolated at its location, any other layer against its master's, and the stems land
//! on that layer.
//!
//! In a document read from a UFO the hints are also kept as otfautohint stores them, hint sets and
//! flex by point ([`super::autohint_marks`]), so that the file written is hinted for AFDKO's tools.
//!
//! Every run is one undo step; a refusal (an unknown glyph or master, fontinfo text that cannot be
//! read) changes nothing. A locked glyph, and one the autohinter cannot hint, is listed under
//! `skipped` and left as it was.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use glyphcraft_autohint::fontinfo::{self, FontInfo};
use glyphcraft_autohint::{FdDict, GlyphHints, HintInput, MAX_SEGMENTS, Options, Stem, hint_glyph, hint_masters};
use glyphcraft_compile::cff::path_ops;
use glyphcraft_compile::cff_hints::{self, PathOp, contours, master_autohint_dict};
use glyphcraft_geom::{BezPath, Shape as _};
use glyphcraft_hinting::PsHint;
use glyphcraft_hinting::ps::{has_ps_hints, set_ps_hints, stem_hint};
use glyphcraft_interp::instance::{InterpOptions, master_at};
use glyphcraft_io_ufo::pskeys::{self, HintMark};
use glyphcraft_model::pinned::{intermediate_location, is_outline_layer};
use glyphcraft_model::{Font, Layer, SourceFormat};
use serde_json::{Value, json};

use super::autohint_marks::{hinted_on_layer, marks, unmarked_warning};
use super::*;
use crate::params::{Params, TargetKind};

/// Most glyph layers one run hints (glyphs times masters). The autohinter bounds the work per
/// glyph by its own limits (`glyphcraft_autohint::MAX_ELEMENTS`, `MAX_SEGMENTS`).
const MAX_LAYERS_PER_RUN: usize = 1 << 20;
/// Most near-miss reports one run returns (`verbose`); the autohinter keeps at most
/// `glyphcraft_autohint::MAX_INFO` per glyph.
pub(super) const MAX_NEAR_MISSES: usize = 10_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "autohint.ps.run",
            "Autohint Whole Font",
            ["Glyph", "PostScript Hinting"],
            None,
            "{glyphs?: [names] (default: every exporting glyph), excludeGlyphs?: [names], masters?: [id] (default: every master), flex?: bool (default true), hintSubstitution?: bool (default true), maxSegments?: number (a direction with more segments is left unhinted; a value under 100 does not apply to named glyphs; default and at most 100), hintAll?: bool (also glyphs whose layer already has PostScript hints, which are replaced; default false), writeLayer?: string (the UFO layer the document will be saved on, a layer name or processed: without hintAll, a glyph that layer already holds hints for, made for the outline it has now, is skipped), fontinfo?: text (override sets: FDDict and GlyphSet blocks; once a set is defined, glyphs no set takes are hinted without alignment zones), overlap?: \"auto\"|\"all\"|\"none\" (hint on the outline with overlaps removed: auto for the glyphs in overlapGlyphs and glyphs hinted in several masters; default auto), overlapGlyphs?: [names], looseOverlapMapping?: bool (match the overlap-free outline to the original loosely), allowChanges?: bool (let the autohinter read nearly straight curves as lines, and a line that is a curve in another master as a curve, while it works; the outlines stored are not changed), keepConflicts?: bool (keep a stem whose order against another changes between masters), decimal?: bool (keep fractional coordinates instead of rounding them before hinting), verbose?: bool (also return the near misses: stems a unit or two off a standard stem width, edges just outside an alignment zone, counters almost equal, curve pairs that almost take flex; default false)} run the PostScript autohinter on the glyphs in each master and store its stems as PostScript hints on the master layers, the masters of one glyph hinted together so their hints match; one undo step → {hinted: [{glyph, master, horizontal, vertical}], skipped: [{glyph, master, reason}], warnings, nearMisses?: [{glyph, master, message}] (with verbose)}",
            has_doc,
            run
        ),
        cmd!(
            "hint.ps.autohintGlyph",
            "Autohint",
            ["Glyph", "PostScript Hinting"],
            None,
            "{glyphs: [names], layer?: master id or a layer id of the glyphs (a brace, bracket or backup layer; default: the first master)} run the PostScript autohinter on each glyph's layer and store its stems as the layer's PostScript hints, replacing those it has; a brace layer is hinted with the zones and stems of the masters interpolated at its location, any other special layer with those of its master; the glyph then counts as manually hinted; a locked glyph is skipped; one undo step → {hinted: [{glyph, master, layer?, horizontal, vertical}], skipped: [{glyph, master?, layer?, reason}], warnings}",
            has_doc,
            autohint_glyph
        )
        .targets(&[TargetKind::Glyphs]),
    ]
}

/// One glyph layer hinted, ready to store.
pub(super) struct Hinted {
    pub(super) glyph: String,
    pub(super) master: String,
    /// The id of the layer when it is not the master's own layer.
    pub(super) layer: Option<String>,
    pub(super) hints: Vec<PsHint>,
    /// In a UFO document, the hints by point; [`store`] then takes the stems from them.
    pub(super) marks: Option<Vec<HintMark>>,
    pub(super) counts: (usize, usize),
}

/// What a run found, before anything is stored.
#[derive(Default)]
pub(super) struct Outcome {
    pub(super) hinted: Vec<Hinted>,
    pub(super) skipped: Vec<Value>,
    pub(super) warnings: Vec<String>,
    /// The glyphs of a UFO document whose [`Hinted::marks`] could not be made.
    pub(super) unmarked: Vec<String>,
    /// The autohinter's near-miss reports, `{glyph, master?, message}`, at most
    /// [`MAX_NEAR_MISSES`].
    pub(super) near_misses: Vec<Value>,
    /// Report [`Outcome::near_misses`] (`verbose`).
    pub(super) verbose: bool,
}

/// Adds `glyph`'s near-miss reports to `out`, up to [`MAX_NEAR_MISSES`]. `master` is left out
/// where each font has one.
pub(super) fn note_near_misses(out: &mut Vec<Value>, glyph: &str, master: Option<&str>, info: &[String]) {
    for message in info {
        if out.len() >= MAX_NEAR_MISSES {
            return;
        }
        out.push(match master {
            Some(m) => json!({"glyph": glyph, "master": m, "message": message}),
            None => json!({"glyph": glyph, "message": message}),
        });
    }
}

fn run(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("autohint.ps.run", v)?;
    let font = s.font()?;
    let excluded: HashSet<String> = p.opt_strings("excludeGlyphs")?.unwrap_or_default().into_iter().map(str::to_string).collect();
    let named = p.opt_glyphs("glyphs", font)?;
    let explicit = named.is_some();
    let glyphs: Vec<String> = named
        .unwrap_or_else(|| font.glyphs.iter().filter(|g| g.export).map(|g| g.name.clone()).collect())
        .into_iter()
        .filter(|g| !excluded.contains(g))
        .collect();
    let masters = master_list(&p, font)?;
    let max_segments = p.opt_int("maxSegments", 1, MAX_SEGMENTS as i64)?.map_or(MAX_SEGMENTS, |n| usize::try_from(n).unwrap_or(MAX_SEGMENTS));
    let overlap_forcing = match p.opt_str("overlap")? {
        None | Some("auto") => None,
        Some("all") => Some(true),
        Some("none") => Some(false),
        Some(other) => return Err(p.bad(format!("`overlap` is \"auto\", \"all\" or \"none\", not `{other}`"))),
    };
    let overlap_list: BTreeSet<String> = p.opt_strings("overlapGlyphs")?.unwrap_or_default().into_iter().map(str::to_string).collect();
    let options = Options {
        no_flex: !p.bool_or("flex", true)?,
        no_hint_sub: !p.bool_or("hintSubstitution", true)?,
        max_segments,
        explicit_glyphs: explicit,
        allow_changes: p.bool_or("allowChanges", false)?,
        remove_conflicts: !p.bool_or("keepConflicts", false)?,
        round_coords: !p.bool_or("decimal", false)?,
        overlap_forcing,
        overlap_list,
        loose_overlap_mapping: p.bool_or("looseOverlapMapping", false)?,
        ..Options::default()
    };
    let write_layer = p.opt_str("writeLayer")?.map(super::file::ufo_layer_name).filter(|n| *n != "default");
    let keep = (!p.bool_or("hintAll", false)?).then_some(Keep { write_layer });
    let fontinfo = p.opt_str("fontinfo")?;
    let verbose = p.bool_or("verbose", false)?;
    let outcome = hint_layers(&p, font, &glyphs, &masters, &options, keep, fontinfo)?;
    store(s, "Autohint PostScript", Outcome { verbose, ..outcome })
}

fn autohint_glyph(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.ps.autohintGlyph", v)?;
    let font = s.font()?;
    let glyphs = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    let options = Options { explicit_glyphs: true, ..Options::default() };
    let outcome = match p.opt_str("layer")? {
        Some(id) if font.master(id).is_err() => {
            if !glyphs.iter().filter_map(|g| font.glyph(g)).any(|g| g.layers.iter().any(|l| l.id == id)) {
                return Err(p.bad(format!("`layer`: there is no master or layer `{id}`")));
            }
            hint_special_layers(&p, font, &glyphs, id, &options)?
        }
        Some(id) => {
            let master = font.master(id).map_err(|_| p.bad(format!("`layer`: there is no master `{id}`")))?.id.clone();
            hint_layers(&p, font, &glyphs, &[master], &options, None, None)?
        }
        None => hint_layers(&p, font, &glyphs, &[font.default_master()?.id.clone()], &options, None, None)?,
    };
    store(s, "Autohint", outcome)
}

/// The masters `masters` names (each checked), else every master.
fn master_list(p: &Params, font: &Font) -> Result<Vec<String>> {
    match p.opt_strings("masters")? {
        Some(ids) => {
            let mut out: Vec<String> = Vec::with_capacity(ids.len());
            for id in ids {
                let m = font.master(id).map_err(|_| p.bad(format!("`masters`: there is no master `{id}`")))?;
                if !out.contains(&m.id) {
                    out.push(m.id.clone());
                }
            }
            Ok(out)
        }
        None => Ok(font.masters.iter().map(|m| m.id.clone()).collect()),
    }
}

/// A master's zone-and-stem set and the override sets read against it.
pub(super) type MasterDicts = (FdDict, Option<FontInfo>);

/// The set `glyph` is hinted with in a master: its override set, else the master's.
pub(super) fn glyph_dict<'a>(dicts: &'a MasterDicts, glyph: &str) -> &'a FdDict {
    dicts.1.as_ref().and_then(|info| info.dict_for(glyph)).unwrap_or(&dicts.0)
}

/// The layers a run leaves as they are: those with PostScript hints, and those whose hints on the
/// UFO layer `write_layer` were made for the outline they have.
#[derive(Clone, Copy)]
struct Keep<'a> {
    write_layer: Option<&'a str>,
}

/// Hints `glyphs` in `masters`, but the locked glyphs and the layers `keep` names (`None`: every layer), without
/// changing the font. `fontinfo`: override sets, read against each master's set.
fn hint_layers(
    p: &Params,
    font: &Font,
    glyphs: &[String],
    masters: &[String],
    options: &Options,
    keep: Option<Keep<'_>>,
    fontinfo: Option<&str>,
) -> Result<Outcome> {
    if glyphs.len().saturating_mul(masters.len()) > MAX_LAYERS_PER_RUN {
        return Err(p.bad(format!(
            "{} {glyphs} in {} {masters}: one run hints at most {MAX_LAYERS_PER_RUN} layers",
            glyphs.len(),
            masters.len(),
            glyphs = glyphcraft_model::noun(glyphs.len(), "glyph", "glyphs"),
            masters = glyphcraft_model::noun(masters.len(), "master", "masters")
        )));
    }
    let mut out = Outcome::default();
    let names: Vec<String> = if fontinfo.is_some() { font.glyphs.iter().map(|g| g.name.clone()).collect() } else { Vec::new() };
    let upm = f64::from(font.units_per_em);
    let mut dicts: Vec<Option<MasterDicts>> = Vec::with_capacity(masters.len());
    for m in masters {
        let dict = master_autohint_dict(font, m, &mut out.warnings).map_err(|e| p.bad(format!("master `{m}`: {e}")))?;
        let entry = match (dict, fontinfo) {
            (Some(base), Some(text)) => {
                // The extremes otfautohint takes for a source font, as autohint.ps.listFdDicts.
                let info = fontinfo::parse(text, &base, &names, 2.0 * upm, -upm).map_err(|e| p.bad(format!("`fontinfo`: {e}")))?;
                Some((base, Some(info)))
            }
            (Some(base), None) => Some((base, None)),
            (None, _) => None,
        };
        dicts.push(entry);
    }
    let mut with_counters = options.clone();
    for info in dicts.iter().flatten().filter_map(|(_, info)| info.as_ref()) {
        info.add_counter_glyphs(&mut with_counters);
    }
    let options = &with_counters;
    crate::work::plan(glyphs.len());
    for name in glyphs {
        crate::work::check()?;
        crate::work::advance(1, name);
        let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
        if glyph.info.locked {
            out.skipped.push(super::common::locked_entry(name));
            continue;
        }
        // The layers to hint, with their charstring paths and drawing steps.
        let mut layers: Vec<(&str, &FdDict, Vec<BezPath>, Vec<PathOp>)> = Vec::new();
        let mut turn = None;
        for (m, dict) in masters.iter().zip(&dicts) {
            let skip = |out: &mut Outcome, reason: String| out.skipped.push(json!({"glyph": name, "master": m, "reason": reason}));
            let Some(dict) = dict else {
                skip(&mut out, "the master's alignment zones and standard stems cannot be used".into());
                continue;
            };
            let Some(layer) = glyph.layer(m) else {
                skip(&mut out, "the glyph has no layer for this master".into());
                continue;
            };
            if keep.is_some() && has_ps_hints(layer) {
                skip(&mut out, "the layer already has PostScript hints".into());
                continue;
            }
            if let Some(on) = keep.and_then(|k| k.write_layer).filter(|on| hinted_on_layer(glyph, layer, on)) {
                skip(&mut out, format!("the layer `{on}` already has PostScript hints for this outline"));
                continue;
            }
            let outline = match font.outline_of(glyph, m) {
                Ok(o) => o,
                Err(e) => {
                    skip(&mut out, e.to_string());
                    continue;
                }
            };
            let (drawn, path) = hinted_outline(font, &outline, &mut turn);
            layers.push((m.as_str(), glyph_dict(dict, name), drawn, path));
        }
        // As the autohinter decides (`overlapForcing`): the overlap-free outline is only made
        // for the glyphs it would use it for.
        let wanted = options.overlap_forcing.unwrap_or_else(|| options.overlap_list.contains(name.as_str()) || layers.len() > 1);
        let free: Vec<Option<Vec<BezPath>>> =
            layers.iter().map(|(m, _, contours, _)| if wanted { overlap_free(name, m, contours, &mut out.warnings) } else { None }).collect();
        let inputs: Vec<HintInput> = layers
            .iter()
            .zip(&free)
            .map(|((_, dict, contours, _), free)| HintInput { name, contours, without_overlap: free.as_deref(), dict, options })
            .collect();
        // Masters of one glyph are hinted together; outlines that do not match are hinted one by one.
        let together = if inputs.len() > 1 { hint_masters(&inputs).ok() } else { None };
        // Masters hinted together share one report list: it goes with the first.
        let joint = together.is_some();
        let results: Vec<std::result::Result<GlyphHints, String>> = match together {
            Some(list) => list.into_iter().map(Ok).collect(),
            None => inputs.iter().map(|i| hint_glyph(i).map_err(|e| e.to_string())).collect(),
        };
        for (k, ((m, _, _, path), result)) in layers.iter().zip(results).enumerate() {
            let Some(layer) = glyph.layer(m) else { continue };
            if let (Ok(h), true) = (&result, k == 0 || !joint) {
                note_near_misses(&mut out.near_misses, name, Some(*m), &h.info);
            }
            match result {
                Ok(h) if !h.is_empty() => {
                    out.warnings.extend(h.warnings.iter().map(|w| format!("glyph `{name}`, master `{m}`: {w}")));
                    let hints = layer_hints(layer, &h);
                    // Checked on a copy, so a layer that cannot take them is skipped, not the run refused.
                    if let Err(e) = set_ps_hints(&mut layer.clone(), &hints) {
                        out.skipped.push(json!({"glyph": name, "master": m, "reason": e.to_string()}));
                        continue;
                    }
                    let marks = marks(font, name, layer, path, &h, options, &mut out.unmarked);
                    let counts = (h.h.len(), h.v.len());
                    out.hinted.push(Hinted { glyph: name.clone(), master: m.to_string(), layer: None, hints, marks, counts });
                }
                Ok(_) => out.skipped.push(json!({"glyph": name, "master": m, "reason": "the autohinter found no stems"})),
                Err(e) => out.skipped.push(json!({"glyph": name, "master": m, "reason": e})),
            }
        }
    }
    Ok(out)
}

/// Hints the layer `layer_id` of each of `glyphs`, a layer that is not a master layer, without
/// changing the font. A locked glyph, one without such a layer, and a colour layer, is skipped. The layer is
/// hinted alone: a brace layer against the zones and stems of the masters interpolated at its
/// location, any other layer against those of its master.
fn hint_special_layers(p: &Params, font: &Font, glyphs: &[String], layer_id: &str, options: &Options) -> Result<Outcome> {
    if glyphs.len() > MAX_LAYERS_PER_RUN {
        return Err(p.bad(format!("{} glyphs: one run hints at most {MAX_LAYERS_PER_RUN} layers", glyphs.len())));
    }
    let mut out = Outcome::default();
    // The zones and stems per master and location, each worked out once.
    let mut dicts: BTreeMap<(String, Vec<u64>), std::result::Result<Option<FdDict>, String>> = BTreeMap::new();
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
        let skip =
            |out: &mut Outcome, reason: String| out.skipped.push(json!({"glyph": name, "master": layer.master, "layer": layer_id, "reason": reason}));
        if !is_outline_layer(layer) {
            skip(&mut out, "a color layer is not hinted".into());
            continue;
        }
        let at = intermediate_location(font, layer);
        let key = (layer.master.clone(), at.iter().flatten().map(|v| v.to_bits()).collect::<Vec<u64>>());
        if !dicts.contains_key(&key) {
            let made = layer_dict(font, layer, at.as_deref(), &mut out.warnings);
            dicts.insert(key.clone(), made);
        }
        let dict = match dicts.get(&key) {
            Some(Ok(Some(dict))) => dict,
            Some(Err(e)) => {
                skip(&mut out, e.clone());
                continue;
            }
            _ => {
                skip(&mut out, "the master's alignment zones and standard stems cannot be used".into());
                continue;
            }
        };
        let outline = match font.layer_outline_of(glyph, layer) {
            Ok(o) => o,
            Err(e) => {
                skip(&mut out, e.to_string());
                continue;
            }
        };
        let (contours, path) = hinted_outline(font, &outline, &mut None);
        let input = HintInput { name, contours: &contours, without_overlap: None, dict, options };
        match hint_glyph(&input) {
            Ok(h) if !h.is_empty() => {
                out.warnings.extend(h.warnings.iter().map(|w| format!("glyph `{name}`, layer `{layer_id}`: {w}")));
                let hints = layer_hints(layer, &h);
                if let Err(e) = set_ps_hints(&mut layer.clone(), &hints) {
                    skip(&mut out, e.to_string());
                    continue;
                }
                let marks = marks(font, name, layer, &path, &h, options, &mut out.unmarked);
                out.hinted.push(Hinted {
                    glyph: name.clone(),
                    master: layer.master.clone(),
                    layer: Some(layer.id.clone()),
                    hints,
                    marks,
                    counts: (h.h.len(), h.v.len()),
                });
            }
            Ok(_) => skip(&mut out, "the autohinter found no stems".into()),
            Err(e) => skip(&mut out, e.to_string()),
        }
    }
    Ok(out)
}

/// The zones and stems `layer` is hinted with: its master's, or, for a layer at the design
/// location `at` (a brace layer), those of the masters interpolated there.
fn layer_dict(font: &Font, layer: &Layer, at: Option<&[f64]>, warnings: &mut Vec<String>) -> std::result::Result<Option<FdDict>, String> {
    let Some(at) = at else {
        return master_autohint_dict(font, &layer.master, warnings).map_err(|e| format!("master `{}`: {e}", layer.master));
    };
    let (interpolated, notes) =
        master_at(font, at, &InterpOptions::default()).map_err(|e| format!("the masters cannot be interpolated at the layer's location: {e}"))?;
    warnings.extend(notes.into_iter().map(|n| format!("layer at {at:?}: {n}")));
    // The layer's master, with the values interpolated at the layer's location.
    let mut shifted = font.clone();
    let slot = Arc::make_mut(&mut shifted.masters)
        .iter_mut()
        .find(|m| m.id == layer.master)
        .ok_or_else(|| format!("the layer's master `{}` is missing", layer.master))?;
    let (id, name) = (slot.id.clone(), slot.name.clone());
    *slot = interpolated;
    slot.id = id;
    slot.name = name;
    master_autohint_dict(&shifted, &layer.master, warnings).map_err(|e| format!("the masters interpolated at the layer's location: {e}"))
}

/// The contours of `outline` as the autohinter reads them, and the drawing steps they come from.
///
/// The autohinter takes the inside of counter-clockwise contours for ink. A glyph of an opened
/// compiled font may run clockwise around its ink, where the font itself has it the wrong way
/// round, and the space between two such edges is a counter to the autohinter, not a stem: such an
/// outline is turned. `turn` holds
/// that decision for the masters of one glyph, made on the first that draws anything, so that
/// their contours keep matching.
pub(super) fn hinted_outline(font: &Font, outline: &BezPath, turn: &mut Option<bool>) -> (Vec<BezPath>, Vec<PathOp>) {
    let path = path_ops(outline, true);
    let (drawn, _) = contours(&path);
    if font.source.format != SourceFormat::Binary {
        return (drawn, path);
    }
    let area: f64 = drawn.iter().map(|c| c.area()).sum();
    if turn.is_none() && area != 0.0 {
        *turn = Some(area < 0.0);
    }
    if *turn != Some(true) {
        return (drawn, path);
    }
    let path = path_ops(&outline.reverse_subpaths(), true);
    (contours(&path).0, path)
}

/// `contours` with their overlaps removed, when that changes the outline
/// ([`cff_hints::overlap_free`]); `None`, with a warning when removal fails, otherwise.
pub(super) fn overlap_free(glyph: &str, master: &str, contours: &[BezPath], warnings: &mut Vec<String>) -> Option<Vec<BezPath>> {
    cff_hints::overlap_free(contours).unwrap_or_else(|why| {
        warnings.push(format!("glyph `{glyph}`, master `{master}`: hinted with its overlaps, which could not be removed: {why}"));
        None
    })
}

/// The autohinter's stems as PostScript hints on `layer`.
pub(super) fn layer_hints(layer: &Layer, hints: &GlyphHints) -> Vec<PsHint> {
    let stems = |horizontal: bool, list: &[Stem]| list.iter().map(|s| stem_hint(layer, horizontal, s.lb, s.rt)).collect::<Vec<_>>();
    let mut out = stems(true, &hints.h);
    out.extend(stems(false, &hints.v));
    out
}

/// Stores what `outcome` hinted as one undo step and reports it.
pub(super) fn store(s: &mut Session, label: &str, outcome: Outcome) -> Result<Value> {
    let Outcome { hinted, skipped, mut warnings, unmarked, near_misses, verbose } = outcome;
    warnings.extend(unmarked_warning(&unmarked));
    s.edit(label, |font| {
        for h in &hinted {
            let mut glyph = font.glyph_mut(&h.glyph)?;
            let id = h.layer.as_deref().unwrap_or(&h.master);
            let layer = glyph
                .layers
                .iter_mut()
                .find(|l| l.id == id)
                .ok_or_else(|| crate::EngineError::Internal(format!("glyph `{}` has no layer `{id}`", h.glyph)))?;
            let failed = |e: String| crate::EngineError::Internal(format!("glyph `{}`: {e}", h.glyph));
            match &h.marks {
                Some(marks) => pskeys::set_autohint(layer, marks).map_err(failed)?,
                None => {
                    pskeys::clear(layer);
                    set_ps_hints(layer, &h.hints).map_err(|e| failed(e.to_string()))?;
                }
            }
        }
        Ok(())
    })?;
    let list: Vec<Value> = hinted
        .iter()
        .map(|h| {
            let mut row = json!({"glyph": h.glyph, "master": h.master, "horizontal": h.counts.0, "vertical": h.counts.1});
            if let (Some(id), Some(map)) = (&h.layer, row.as_object_mut()) {
                map.insert("layer".into(), json!(id));
            }
            row
        })
        .collect();
    let mut out = json!({"hinted": list, "skipped": skipped, "warnings": warnings});
    if let (true, Some(o)) = (verbose, out.as_object_mut()) {
        o.insert("nearMisses".into(), Value::Array(near_misses));
    }
    Ok(out)
}
